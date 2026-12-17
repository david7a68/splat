//! The Sessions page: notes, templates and recordings, one campaign at a time. The
//! recorder and the processing job live here, and keep going while the DM uses other pages.
use super::{
    Apply, DEFAULT_FOLDER, Draft, DraftState, Dropped, NewNote, Note, Recording, Template, body_of,
    create_note, create_template, folder_setting, insert_in_note, insert_in_plan, list_recordings,
    list_templates, new_recording_path, parts_of, plain_links, recording_title, rename_links,
    rename_links_in_file, save_folder, update_details, without_own_heading,
};
use crate::design::Color;
use crate::design::save_row::SaveWord;
use crate::processing::settings::{RecordingDestination, SettingsLink};
use crate::state_context::StateContext;
use crate::{
    design::{
        self, CreateReasons, Status, Tone, colors, icons,
        outcome::{
            Choice, Fault, FaultMessage, KeptOutcome, Lost, MessageChoice, Messages, Notice,
            PaneFrame, Press, Said, Sentence, Severity, UndoStep, Verb,
        },
        results::ByTicket,
    },
    encounters::PlanFight,
    lookup::{Written, WrittenIn},
    persistence::Campaign,
    processing::{self, Job, Request, settings::ProcessingSettings},
    recording::{Health, Recorder},
    timeline::{self, Book, EventDisplay, page::SessionLink},
};
use splat::content::links::same_name;
use splat_campaign::file_batch::owned::{self, Owned};
#[cfg(test)]
use splat_content::recovery::key as draft_key;
use splat_content::recovery::{Checkpoint, Kind as DraftKind};
use splat_content_ui::file_act::{FileUndoLock, UNDO_WAITS_FOR_DRAFT};
use splat_content_ui::note_draft::{BackupRevision, ReadError};
use splat_session_records::encounters::PlannedGroups;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

/// The file and the read that supplied a template's Delete command.
pub struct TemplateDelete {
    path: PathBuf,
    read: TemplateRead,
    pub word: &'static str,
}

enum TemplateRead {
    Draft(u64),
    Listed(String),
}

impl TemplateDelete {
    fn new(name: &str, path: &Path, read: TemplateRead) -> Self {
        let built_in = super::BUILT_IN_TEMPLATES
            .iter()
            .any(|(other, _)| *other == name);
        Self {
            path: path.to_owned(),
            read,
            word: if built_in {
                "Go back to built-in"
            } else {
                "Delete"
            },
        }
    }
}

/// One look at the disk (`CHECK_DISK_EVERY`): its time on the frame clock and its count. A reader
/// that kept what a look read knows a later look by its count, also at the same time (a test
/// holds the clock still), so two looks are equal only when they are one look.
#[derive(Clone, Copy, Debug)]
struct DiskLook {
    at: f64,
    count: u64,
}

impl DiskLook {
    /// The look after `last`, at `now` (frame clock seconds).
    fn after(last: Option<Self>, now: f64) -> Self {
        Self {
            at: now,
            count: last.map_or(1, |last| last.count + 1),
        }
    }

    /// This look, with the next one due at the next frame.
    fn due(self) -> Self {
        Self {
            at: f64::NEG_INFINITY,
            ..self
        }
    }
}

impl PartialEq for DiskLook {
    fn eq(&self, other: &Self) -> bool {
        self.count == other.count
    }
}

impl Eq for DiskLook {}

#[path = "carry.rs"]
mod carry;
#[path = "folder_view.rs"]
mod folder_view;
/// What the GPUI view reads and does (`src/gui/pages/sessions/`).
#[path = "gpui_facade.rs"]
pub mod gpui_facade;
#[path = "kept.rs"]
mod kept;
#[path = "plan.rs"]
mod plan;
#[path = "plan_order.rs"]
mod plan_order;
#[path = "play.rs"]
pub mod play;
#[path = "threads.rs"]
pub mod threads;
pub use plan::{FIGHT_SEARCH_FROM, RewardOffer, RewardRow, RewardStatus, RoadFight, RunRewards};
pub use plan_order::{Mover, PlanMove, RowId, RowOrder};

const MOVE_FILES: &str = "Move files and save";
const SAVED_WORD_FOR: Duration = Duration::from_secs(8);
const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);
const SCAN_EVERY: Duration = Duration::from_secs(5);
const MISSING_INPUT_ERROR: &str = "no such device";
const PROCESSING_CANCELLED: &str = "Processing cancelled";

crate::create_reasons! {
    /// Why Create or Save waits.
    enum FormReason {
        Number => "Enter the session number as a whole number.",
        Date => "Enter a valid date as YYYY-MM-DD.",
        Unreadable => "Try again or choose another template.",
        TemplateGone => "The chosen template is gone from the folder. Choose another.",
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Notes,
    Templates,
}

/// What one listing of the current session folder found, or why it could not list it. `None`:
/// no folder.
type FolderFiles = Result<Option<super::StorageCounts>, String>;

/// The session folder's listing, kept for the folder it lists. Its owner is that folder; it
/// ends at each disk scan (`end_folder_listing`, also while the New session form is open), a
/// campaign switch and a folder save, so the Link and folder page lists the folder once per
/// scan, not once a frame. It decides only what is drawn: an act on the disk lists the folder
/// at the act (`move_storage`, and the check before Save session folder).
struct FolderScan {
    folder: PathBuf,
    listed: FolderFiles,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The session folder listing's end events (`refresh`) on this thread.
    static FOLDER_SCAN_ENDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub use splat_content_ui::session_notes::FolderFault;

/// The Session folder's acts: `Save session folder` in its save row, and the warning's two choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderAct {
    Save,
    Move,
    WithoutMoving,
}

/// Why the Session folder cannot be saved now, by its own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderWait {
    Recording,
    Processing,
    Form,
    Unsaved,
    CannotRead,
    NoChanges,
}

impl FolderWait {
    fn words(self) -> &'static str {
        match self {
            Self::Recording => "Stop the recording first.",
            Self::Processing => "Wait for processing to finish.",
            Self::Form => "Finish or cancel the form on the Session page first.",
            Self::Unsaved => "Choose what to do with the unsaved file first.",
            Self::CannotRead => "Could not read the session files. Check the current folder first.",
            Self::NoChanges => "No changes to save.",
        }
    }

    fn sentence(self) -> Sentence {
        match self {
            Self::Recording => crate::sentence!("Stop the recording first."),
            Self::Processing => crate::sentence!("Wait for processing to finish."),
            Self::Form => crate::sentence!("Finish or cancel the form on the Session page first."),
            Self::Unsaved => crate::sentence!("Choose what to do with the unsaved file first."),
            Self::CannotRead => crate::sentence!(
                "Could not read the session files. Check the current folder first."
            ),
            Self::NoChanges => crate::sentence!("No changes to save."),
        }
    }
}

/// `The current folder keeps <counts>. …`: what Save without moving would hide.
fn folder_keeps(counts: &str) -> Sentence {
    crate::sentence!(
        "The current folder keeps {}. If you save without moving, Splat no longer shows these files.",
        counts
    )
}

/// The counts of one listing in words (`1 note, 4 events and 2 templates`), with the Timeline's
/// events; `None` when it lists no file.
fn storage_words(counts: super::StorageCounts, events: usize) -> Option<String> {
    if counts.files == 0 {
        return None;
    }
    let words = [
        design::count(counts.notes, "note", "notes"),
        design::count(events, "event", "events"),
        design::count(counts.templates, "template", "templates"),
        design::count(counts.recordings, "recording", "recordings"),
    ]
    .into_iter()
    .filter(|count| !count.is_empty())
    .collect::<Vec<_>>();
    let words = splat_campaign::and_list(&words);
    Some(if words.is_empty() {
        "Timeline.md".to_owned()
    } else {
        words
    })
}

/// `Moved <counts> to <folder>.`, from the store's own value.
fn folder_moved<A>(moved: &kept::FolderMoved) -> design::outcome::Done<A> {
    design::outcome::Done::new(Verb::Move, format!("{} to {}", moved.counts, moved.typed))
}

/// Round 30 `recording-result-owner` (FG1, SG3): `Recording saved: <title>.`, kept by the
/// session whose recording it names. It shows in that session's footer only, and only while its
/// file stands: every listing of the recordings and the disk check once a second
/// (`CHECK_DISK_EVERY`, also while nothing records) ask the disk, and a look that no longer finds
/// the file ends it, whichever session is open. Changing tools (`clear_success`),
/// its `Dismiss`, a recording that starts in the same session (`start_recording`) and a campaign
/// change (`open_campaign`) end it too.
struct RecordingSaved {
    owner: kept::OfSession,
    path: PathBuf,
}

impl design::results::Kept for RecordingSaved {
    type Owner = kept::OfSession;
    const ENDS: design::results::Ends = design::results::Ends {
        // Changing tools ends it, as every success of the page (`clear_success`).
        owner_changed: design::results::OwnerChanged::Ends,
        // It holds while its file stands (`refresh_recordings`).
        disk_changed: design::results::DiskChanged::Checked,
        // `Dismiss` uses it up.
        press: design::results::Press::Use,
    };
    fn owner(&self) -> kept::OfSession {
        self.owner.clone()
    }
}

/// What the DM chose in the session page's message footer, done after the footer is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionAct {
    MoveRunHere {
        run: Uuid,
        session: Uuid,
    },
    UndoMove,
    Dismiss,
    UndoIdentity,
    Open(Option<Uuid>),
    UndoCarry(Uuid),
    UndoMarker,
    /// `Dismiss` of `Recording saved: …` (`RecordingSaved`).
    DismissSaved,
    ShowSaved,
    ShowDeletedFiles(design::memo::Revision),
    /// Undo the choice that dropped either the draft or the file's words.
    UndoDrop,
    /// `Undo delete` of a deleted template.
    UndoDeleteTemplate,
    /// `Undo delete` of a deleted session.
    UndoDeleteSession,
    UndoDiscardForm(Option<Uuid>),
    /// The notes panel's `Play it tonight` and `New session`.
    PlayTonight,
    NewSession,
    /// A press in the plan's part of the footer: the plan acts on it.
    Plan(plan::FooterAct),
    /// A press of a line another owner put in the plan's footer (the party's rests, by that
    /// owner's code): the app gives it back to that owner, and the plan does nothing with it.
    Outside(u8),
}

/// The tools that can stand beside the open note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    Compare,
    Editor,
    Outline,
    Canvas,
    Recordings,
    List,
}

/// Choose the default once when there is a second note. A closed panel keeps its view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum PanelState {
    #[default]
    Auto,
    Open(Panel),
    Closed(Panel),
}

/// The DM's explicit choices for one campaign. An automatic layout depends on
/// the window at launch, so it does not become a saved preference.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Notebook {
    panel: PanelState,
    template: Option<String>,
}

impl Notebook {
    pub fn with_list() -> Self {
        Self {
            panel: PanelState::Open(Panel::List),
            template: None,
        }
    }
}

/// The draft's scenes and events can expand independently of the reference.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Agenda {
    #[default]
    Closed,
    FocusAdd,
    Open,
}

/// The Encounters store's line of a plan group's discard, for one frame's footer.
pub type GroupDiscardLine<'a> = dyn for<'f> Fn(&'f design::outcome::PaneFrame) -> Option<design::outcome::KeptLine<'f, ()>>
    + 'a;

/// What the rest of the app tells this page about fights.
pub struct Plan<'a> {
    pub targets: std::sync::Arc<plan::Targets>,
    pub fights: &'a [PlanFight],
    /// Each fight of `fights` by its saved run's id, as its position (the first fight with it):
    /// made once for each change of the fights (`Encounters::plan_kept`, issue #1041).
    pub fight_of_run: &'a std::collections::HashMap<uuid::Uuid, usize>,
    /// The saved runs as they stand, with their index: looked up, never searched (issue #1041).
    pub saved_runs: &'a crate::saved_runs::SavedRuns,
    /// The revision of the saved runs' facts (`Encounters::saved_runs_revision`): the plan's Add
    /// result names the fights that keep their HP by them.
    pub saved_runs_revision: design::memo::Revision,
    /// The revision of the campaign's fights as `fights` lists them
    /// (`Encounters::plan_fights_revision`): a fight read again, renamed, added or removed is a
    /// new one, so what the plan keeps by its fights (the planned fights' days) is worked out again.
    pub fights_revision: design::memo::Revision,
    pub groups: &'a [std::sync::Arc<crate::encounter_run::RunGroup>],
    /// Why no group can be assembled now.
    pub group_blocked: Option<&'a str>,
    /// A group being assembled takes the plan's place, beside the note.
    pub group_open: bool,
    /// A new group started in the plan was discarded there: the Encounters store's own line
    /// of that discard for this frame's footer (`Encounters::group_discard_line`), with the
    /// store's words, order and ticket.
    pub group_discard: &'a GroupDiscardLine<'a>,
    /// A fight is open that something can still join.
    pub arrivals_open: bool,
    /// The run's own source, even when its name also matches another encounter.
    pub arrivals_source: Option<Uuid>,
    /// Why no fight can start now.
    pub blocked: Option<&'a str>,
    pub run_directory: Option<PathBuf>,
    pub open_run: Option<Uuid>,
    pub open_state: String,
    pub open_encounter: Option<Uuid>,
    /// The party's identities in the party bar's order.
    pub party: &'a [Uuid],
    /// The campaign's marked tables, for a journey's encounter checks.
    pub tables: &'a [crate::roll_table::Table],
}

#[cfg(test)]
impl Plan<'_> {
    /// A plan with no fight or party, at the revisions the test controls.
    fn empty(revision: design::memo::Revision) -> Self {
        static NO_FIGHTS: std::sync::LazyLock<std::collections::HashMap<Uuid, usize>> =
            std::sync::LazyLock::new(std::collections::HashMap::new);
        Self {
            targets: Default::default(),
            fights: &[],
            fight_of_run: &NO_FIGHTS,
            saved_runs: crate::saved_runs::SavedRuns::none(),
            saved_runs_revision: revision,
            fights_revision: revision,
            groups: &[],
            group_blocked: None,
            group_open: false,
            group_discard: &|_| None,
            arrivals_open: false,
            arrivals_source: None,
            blocked: None,
            run_directory: None,
            open_run: None,
            open_state: String::new(),
            open_encounter: None,
            party: &[],
            tables: &[],
        }
    }
}

/// What the previous session left, for the top of this one.
struct LastTime {
    body: std::sync::Arc<str>,
    print: splat_campaign::file_batch::Print,
    id: Uuid,
    label: String,
    what_happened: Option<String>,
    /// What the session that carry-over reads left, or why its note cannot be read. `None`
    /// when this note carried from a session that is gone.
    source: Option<Result<carry::Source, String>>,
    /// What `Carry over` would add, for the draft's revision it was read from.
    offer: Option<(u64, Option<carry::Offer>)>,
}

/// Work the close prompt can take the DM back to. Only an existing note, template or
/// session's details has a Save. Closing never creates a session, template or scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseWork {
    Form(Option<Uuid>),
    NewTemplate,
    Note,
    Template,
    Scene,
}

/// The forms that need a decision even after the note editors flush.
pub enum CampaignForm {
    Session(Option<Uuid>),
    Template,
    Scene,
}

/// A switch can flush the note editors, but these fields need the DM to act.
struct UnsentForms<'a> {
    session: Option<&'a Form>,
    template: Option<&'a str>,
    scene: bool,
}

/// The new-session form, or the same fields for a session that exists.
#[derive(serde::Serialize, serde::Deserialize)]
struct Form {
    /// The file and details the DM saw, even if the folder is read again before Save.
    editing: Option<Note>,
    #[serde(skip)]
    date_only: bool,
    number: String,
    title: String,
    date: String,
    template: String,
    #[serde(skip)]
    error: Option<String>,
    /// Its words as it opened (`words`): a close asks first when they changed.
    opened: [String; 4],
}

/// Preview and Save use the same checked fields, including the parsed session number.
struct CheckedForm<'a> {
    form: &'a Form,
    number: u32,
}

impl Form {
    fn check(&self, templates: &[Template]) -> Result<CheckedForm<'_>, FormReason> {
        let number = self.number.trim().parse().map_err(|_| FormReason::Number)?;
        if splat_content_ui::note_template::Date::parse(&self.date).is_none() {
            return Err(FormReason::Date);
        }
        if self.editing.is_none() && !templates.is_empty() {
            let template = templates
                .iter()
                .find(|template| template.name == self.template)
                .ok_or(FormReason::TemplateGone)?;
            template.body.as_ref().map_err(|_| FormReason::Unreadable)?;
        }
        Ok(CheckedForm { form: self, number })
    }

    fn creation(
        &self,
        templates: &[Template],
        folder: Option<&Path>,
    ) -> design::layout::Creation<String> {
        use design::layout::Creation;
        match self.check(templates) {
            Err(reason) => Creation::Blocked(reason.words()),
            Ok(checked) => {
                Creation::Ready(folder.filter(|_| self.editing.is_none()).map(|folder| {
                    let path = super::note_path(folder, checked.number, &self.title);
                    let shown = path.strip_prefix(folder).unwrap_or(&path);
                    shown.display().to_string()
                }))
            }
        }
    }

    /// What the DM types or chooses in it: number, title, date and template.
    fn words(&self) -> [&str; 4] {
        [&self.number, &self.title, &self.date, &self.template]
    }

    /// A form whose words are as it opened.
    fn opened(mut self) -> Self {
        self.opened = self.words().map(str::to_owned);
        self
    }

    fn changed(&self) -> bool {
        self.words() != self.opened.each_ref().map(String::as_str)
    }

    fn owner(&self) -> Option<Uuid> {
        self.editing.as_ref().map(|note| note.id)
    }

    fn label(&self) -> String {
        self.editing
            .as_ref()
            .map_or_else(|| "New session".to_owned(), Note::label)
    }

    fn close_line(&self, label: &str) -> String {
        match &self.editing {
            None if !self.title.trim().is_empty() => {
                format!("The new session “{}” is not made yet.", self.title.trim())
            }
            None => "A new session is not made yet.".to_owned(),
            Some(_) => format!("Changes to “{label}” are not saved."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Made {
    Transcript,
    First,
    Marked,
    Review,
    Summary,
}

impl Made {
    fn word(self) -> &'static str {
        match self {
            Self::Transcript => "Raw transcript",
            Self::Marked => "Final transcript",
            Self::First => "First pass (unchecked)",
            Self::Review => "What the check changed",
            Self::Summary => "Summary",
        }
    }

    fn path(self, recording: &Path) -> PathBuf {
        match self {
            Self::Transcript => processing::transcript_path(recording),
            Self::First => processing::cleaned_path(recording),
            Self::Marked => processing::marked_path(recording),
            Self::Review => processing::review_path(recording),
            Self::Summary => processing::summary_path(recording),
        }
    }
}

/// A suggestion as it appeared when the recording was read. The key belongs to
/// the Timeline. Only the source and its exact revision identify a line in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    made: Made,
    revision: [u8; 32],
    nth: usize,
    index: usize,
    source: timeline::RecordedMarker,
    title: String,
    facts: String,
}

impl Suggestion {
    fn revision(text: &str) -> [u8; 32] {
        use sha2::Digest as _;
        sha2::Sha256::digest(text.as_bytes()).into()
    }

    pub(super) fn list(path: &Path, session: Uuid) -> Vec<std::sync::Arc<Self>> {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut list = Vec::new();
        for made in [Made::Marked, Made::Summary] {
            let Ok(text) = fs::read_to_string(made.path(path)) else {
                continue;
            };
            let revision = Self::revision(&text);
            for (nth, marker) in timeline::parse_markers(body_of(&text))
                .into_iter()
                .enumerate()
            {
                let title = if marker.title.is_empty() {
                    marker.kind.word().to_owned()
                } else {
                    marker.title.clone()
                };
                let facts = [marker.kind.word(), &marker.duration, &marker.place]
                    .into_iter()
                    .filter(|fact| !fact.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                list.push(std::sync::Arc::new(Self {
                    made,
                    revision,
                    nth,
                    index: list.len(),
                    source: timeline::RecordedMarker::new(session, &name, marker),
                    title,
                    facts,
                }));
            }
        }
        list
    }

    fn listed(&self, recording: &Recording) -> bool {
        recording
            .markers
            .get(self.index)
            .is_some_and(|now| now.as_ref() == self)
    }

    /// The list may have refreshed since the press was drawn. The file itself
    /// may have changed since that refresh. Only take the suggestion it showed.
    fn current_text(&self, recording: &Recording) -> Option<String> {
        if !self.listed(recording) {
            return None;
        }
        fs::read_to_string(self.made.path(&recording.path))
            .ok()
            .filter(|text| Self::revision(text) == self.revision)
    }
}

fn part_at(parts: &[(String, String)], mut byte: usize) -> Option<(usize, usize)> {
    for (part, (_, words)) in parts.iter().enumerate() {
        if byte < words.len() {
            return Some((part, byte));
        }
        byte -= words.len();
    }
    None
}

struct ReadingMarker {
    suggestion: std::sync::Arc<Suggestion>,
    part: usize,
    offset: usize,
}

/// A direct press opens the popover. A retry or a paused fight can request it too.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Consent {
    #[default]
    Closed,
    Requested,
    Shown,
}

/// A place belongs to one revision of one view. Reopening the panel starts fresh.
struct ReadingPlace {
    revision: [u8; 32],
    part: usize,
    marker: Option<ReadingMarker>,
}

fn part_seconds(time: &str) -> Option<u32> {
    let mut fields = time.split(':');
    let hours: u32 = fields.next()?.parse().ok()?;
    let minutes: u32 = fields.next()?.parse().ok()?;
    let seconds: u32 = fields.next()?.parse().ok()?;
    (hours < 100 && minutes < 60 && seconds < 60).then_some(hours * 3600 + minutes * 60 + seconds)
}

/// A text from a recording, read once, one part at a time.
struct Reading {
    revision: [u8; 32],
    places: [Option<ReadingPlace>; 5],
    resumed: bool,
    error: Option<String>,
    summary: Option<String>,
    marker: Option<ReadingMarker>,
    recording: PathBuf,
    name: String,
    made: Made,
    parts: Vec<(String, String)>,
    full_text: std::sync::Arc<str>,
    marker_ranges: Vec<std::ops::Range<usize>>,
    part: usize,
    /// A raw transcript that stops early: parts done, and parts in all.
    short_of: Option<(u64, u64)>,
    /// The shown part as the reader draws it, made once per part (`ShownPart`).
    shown: Option<ShownPart>,
}

/// The shown part's words as the reader draws them (the draft's warning line out; with several
/// parts, the part's own heading out) (review of PR 862, P3): made once per part, so a quiet frame copies and scans nothing. The parts are read
/// once when the text opens, so the part is the words' revision.
struct ShownPart {
    part: usize,
    /// All the words, or those before the chosen line.
    body: std::sync::Arc<str>,
    line: Option<ShownMarker>,
}

struct ShownMarker {
    suggestion: std::sync::Arc<Suggestion>,
    words: std::sync::Arc<str>,
    after: std::sync::Arc<str>,
}

#[cfg(test)]
thread_local! {
    /// How many times a shown part was made (tests).
    static SHOWN_PARTS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ShownPart {
    const WARNING: &str = "> This is a draft from an LLM. Check it against your own memory.\n";

    /// Convert a position in Find’s full text to the part without its heading or draft warning.
    fn offset(text: &str, body_len: usize, offset: usize) -> usize {
        let rest = &text[offset..];
        let visible = rest.len() - rest.matches(Self::WARNING).count() * Self::WARNING.len();
        body_len.saturating_sub(visible)
    }

    fn of(reading: &Reading) -> Self {
        #[cfg(test)]
        SHOWN_PARTS_MADE.with(|made| made.set(made.get() + 1));
        let (time, text) = &reading.parts[reading.part];
        let cleaned = text.replace(Self::WARNING, "");
        let heading = format!("## {time}");
        let body = if reading.parts.len() > 1 {
            cleaned
                .trim_start()
                .strip_prefix(&heading)
                .filter(|rest| rest.starts_with('\n'))
                .map_or_else(|| cleaned.clone(), |rest| rest.trim_start().to_owned())
        } else {
            cleaned
        };
        let mut before = body.as_str();
        let line = reading
            .marker
            .as_ref()
            .filter(|marker| marker.part == reading.part)
            .and_then(|marker| {
                let start = Self::offset(text, body.len(), marker.offset);
                let words = marker.suggestion.source.marker().reading_words();
                let after = body.get(start..)?.strip_prefix(&words)?;
                before = &body[..start];
                Some(ShownMarker {
                    suggestion: marker.suggestion.clone(),
                    words: words.strip_prefix("**")?.strip_suffix("**")?.into(),
                    after: after.into(),
                })
            });
        Self {
            part: reading.part,
            body: before.into(),
            line,
        }
    }
}

/// An event just added, with its one step of undo. It goes at the next thing the DM does.
/// The timed recording words (`Recording saved`, `Hearing sound`) as of the last owner update,
/// with a revision that changes only when one comes or goes.
struct TimedWords(design::memo::Revised<(bool, bool)>);

impl Default for TimedWords {
    fn default() -> Self {
        Self(design::memo::Revised::new((false, false)))
    }
}

/// A settings repair belongs to the failure that blocked processing.
/// Neither a row nor a retry banner has to infer it from the message.
enum ProcessBlock {
    Recording(&'static str),
    Settings(SettingsLink),
}

impl ProcessBlock {
    fn words(&self) -> String {
        match self {
            Self::Recording(words) => (*words).to_owned(),
            Self::Settings(link) => link.words().to_owned(),
        }
    }

    fn settings_link(self) -> Option<SettingsLink> {
        match self {
            Self::Recording(_) => None,
            Self::Settings(link) => Some(link),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AlertKind {
    Stopped,
    Unverified,
    Failed,
    Cancelled,
}

impl AlertKind {
    fn word(self) -> &'static str {
        match self {
            Self::Stopped => "Recording stopped",
            Self::Unverified => "Check recording",
            Self::Failed => "Processing failed",
            Self::Cancelled => PROCESSING_CANCELLED,
        }
    }

    fn recording(self) -> bool {
        matches!(self, Self::Stopped | Self::Unverified)
    }
}

/// Something failed where the DM may not be looking. It stays until they dismiss it.
struct Alert {
    kind: AlertKind,
    words: String,
    session: Uuid,
    /// The file of an automatic stop, while this alert still owns its retry.
    stopped: Option<PathBuf>,
    retry: Option<Retry>,
    /// The recorder's own words, for hover, when `words` puts them plainly.
    said: Option<String>,
}

/// The banner may be on another page. Read its transcript on the disk check,
/// never on each frame, and recheck the disclosure when the DM presses Continue.
struct Retry {
    path: PathBuf,
    audio: processing::AudioPlan,
    summary: bool,
    label: String,
    note_problem: Option<String>,
}

impl Retry {
    fn new(path: PathBuf, session: Option<String>) -> Self {
        Self {
            audio: processing::AudioPlan::read(&path),
            summary: processing::summary_path(&path).exists(),
            note_problem: None,
            label: session.map_or_else(
                || "Retry earlier session".to_owned(),
                |session| format!("Retry {session}"),
            ),
            path,
        }
    }
}

impl Alert {
    fn path(&self) -> Option<&Path> {
        self.stopped
            .as_deref()
            .or_else(|| self.retry.as_ref().map(|retry| retry.path.as_path()))
    }

    /// The input is gone, so the DM must choose another before recording again.
    fn missing_input(&self) -> bool {
        self.said
            .as_deref()
            .unwrap_or(&self.words)
            .to_lowercase()
            .contains(MISSING_INPUT_ERROR)
    }
}

struct Live {
    session: Uuid,
    label: String,
    recorder: Recorder,
}

/// A missing or unreadable file is not evidence that no sound was recorded.
enum Recorded {
    Audio,
    Empty,
    Unverified,
}

impl Recorded {
    fn check(path: &Path) -> Self {
        // Remove an empty WAV only while it still holds the bytes we read.
        if crate::recording::Empty::check(path).is_some_and(crate::recording::Empty::remove) {
            return Self::Empty;
        }
        match crate::recording::Layout::read(path) {
            Ok(layout) if layout.data_length > 0 => Self::Audio,
            Ok(_) => Self::Empty,
            Err(_) => Self::Unverified,
        }
    }
}

/// Preparing the next session does not move a fight or a recording. Only a
/// choice the DM made is saved as the destination for a future launch.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum EventTarget {
    #[default]
    Latest,
    /// A restored fight keeps its own history. Resume must precede new work.
    Interrupted(Option<Uuid>),
    /// Combat started with no note to take new work.
    Unassigned,
    Chosen(Option<Uuid>),
    Playing(Uuid),
}

/// What `played_session` reads, besides today (fixed for the app's run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlayedInputs {
    notes: crate::design::memo::Revision,
    events_to: EventTarget,
    run_open: bool,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times this thread worked out the session being played (a frame with no change
    /// works it out none).
    pub static PLAYED_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times this thread went through the list of session notes to find one (a frame
    /// with no change goes through it none).
    pub static NOTE_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether a session is being played (W14), and which: the answer of `played_session`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    /// No session is being played.
    No,
    /// A fight is open or a recording is live, and no session note is current.
    NoNote,
    /// This session's note is being played.
    Session(Uuid),
}

/// One note a link update wrote: the draft before, the words after, and the whole file and
/// session id it held right after the write. Undo writes only into that same file.
#[derive(Clone)]
struct LinkWrite {
    before: Draft,
    /// The words the update took and left in this note (its Undo's record).
    act: super::note_body::ActUndo,
    /// The bytes before the update and the bytes it wrote (`Draft::write_act`): Undo puts back
    /// exactly the bytes from before.
    saved: super::WriteUndo,
    bytes: String,
    id: Option<Uuid>,
}

impl LinkWrite {
    /// The session the update wrote, by the note's own words (`Session 2: The Road`).
    fn within(&self) -> design::results::Name {
        use design::results::{Fallback, Name};
        super::parse_note(&self.before.path, &self.bytes)
            .and_then(|note| Name::new(note.label()))
            .unwrap_or(Name::fallback(Fallback::ThatSession))
    }
}

/// Why the Undo of a link update left one note as it was (M7, lane N0): the note's session, the
/// typed cause, which also gives the tone (R41), and the one next step. The result's line opens
/// with its refusal.
#[derive(Clone, Debug, PartialEq)]
struct LinkUndoRefused {
    within: design::results::Name,
    cause: design::results::Cause,
    recovery: design::results::Recovery,
}

impl LinkUndoRefused {
    /// The refusal of the Undo of the links that now say `title`. A blank title names no
    /// event, so the links are named by their session.
    fn refusal(self, title: &str) -> design::results::Refusal {
        use design::results::{FailedAct, Name, Refusal};
        let to = Name::new(title).unwrap_or_else(|| self.within.clone());
        Refusal::new(
            FailedAct::LinksNotPutBack {
                to,
                within: self.within,
            },
            self.cause,
            self.recovery,
        )
    }
}

/// Tests: what runs after a link update writes a note.
#[cfg(any(test, feature = "test-support"))]
type LinkWriteHook = Box<dyn FnMut(&Path)>;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: runs after a link update writes a note, to change the next one under it.
    static AFTER_LINK_WRITE: std::cell::RefCell<Option<LinkWriteHook>> =
        std::cell::RefCell::new(None);
    /// Tests: runs right before Undo reads a note it wrote, to replace it under the read.
    static BEFORE_UNDO_READ: std::cell::RefCell<Option<LinkWriteHook>> =
        std::cell::RefCell::new(None);
    /// How many session drafts were opened or reopened from disk.
    pub(super) static NOTE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// A rename's offer to update the links in the notes: what it says, its action, and what it
/// would write.
pub struct LinkOffer<T = Vec<(Draft, String)>> {
    event: String,
    changes: T,
    title: String,
    /// The old names the links say, and how many links would change.
    old: Vec<String>,
    count: usize,
}

impl<T> LinkOffer<T> {
    /// The old names the offer changes the links from.
    #[cfg(any(test, feature = "test-support"))]
    pub fn old(&self) -> &[String] {
        &self.old
    }

    /// The offer in a pane's typed footer: what changes, and the action that does it.
    pub fn notice<A>(&self, update: A) -> Notice<A> {
        Notice::new(crate::sentence!(
            "Change links from “{}” to “{}”.",
            self.old.join("” or “"),
            self.title
        ))
        .choice(Choice::named(
            crate::choice!("Update {}", design::count(self.count, "link", "links")),
            update,
        ))
    }
}

/// The notes that mention each event, in session order, and how often each
/// editable label appears. The open draft takes its file's place.
#[derive(Default)]
struct Mentioned {
    notes: Vec<(Uuid, String)>,
    counts: std::collections::HashMap<String, usize>,
}

struct TimelineLinks {
    draft: Option<(Uuid, splat_content_ui::note_editor::history::BodyRevision)>,
    events: std::collections::HashMap<String, Mentioned>,
}

/// Words typed elsewhere (the run's Amount) that wait for one draft: made only while that draft
/// is shown, with its session and load, and taken only by it (`take_waiting_words`).
struct WaitingWords {
    owner: (Uuid, splat_content_ui::note_editor::history::LoadId),
    words: String,
}

/// Ctrl+J follows the current note. Create places the caret only in the
/// draft just created. A load or an edit ends that request.
enum NoteLine {
    Play,
    Created(splat_content_ui::note_editor::history::BodyRevision),
}

/// A session note's link as a Log line names it, `[[Session 1]]`, from its link text.
fn log_link(link: &str) -> String {
    format!("[[{link}]]")
}

/// A done scene's `Add to Log`: the entry to open in Lookup, its name, the scene's words outside
/// its link, and the scene's own session. The Log line names that session, not the one being
/// played when the DM presses the button.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLog {
    pub entry: Uuid,
    pub name: String,
    pub words: String,
    pub session: Option<crate::world::SceneSession>,
}

/// A reversible deletion only needs a decision when a second file claims the same session.
pub enum DeleteReason {
    MultipleFiles,
    Permanent,
}

/// The session, its files and what stays, read once at the press.
pub struct SessionRemoval {
    pub id: Uuid,
    pub label: String,
    files: Vec<(PathBuf, Option<splat_campaign::file_batch::Print>)>,
    fights: usize,
    events: usize,
    recordings: usize,
    bin: splat_campaign::file_batch::trash::Bin,
}

fn session_file_warning(action: &str, path: &Path, error: &std::io::Error) -> String {
    format!(
        "{action} {}. The system did not confirm the change to its folder. {}",
        super::path_name(path),
        splat_content::file_fault::cause(error)
    )
}

impl SessionRemoval {
    /// A menu can see copies. Only a press can probe the disk for Trash support.
    fn reason(
        files: usize,
        bin: Option<&splat_campaign::file_batch::trash::Bin>,
    ) -> Option<DeleteReason> {
        if bin.is_some_and(|bin| !bin.is_trash()) {
            Some(DeleteReason::Permanent)
        } else {
            (files > 1).then_some(DeleteReason::MultipleFiles)
        }
    }

    pub fn paths(&self) -> impl ExactSizeIterator<Item = &PathBuf> {
        self.files.iter().map(|(path, _)| path)
    }

    /// What stays, in words: `Its 2 fights, 3 Timeline events and 1 recording stay.`
    pub fn stays(&self) -> String {
        let parts: Vec<String> = [
            (self.fights, "fight", "fights"),
            (self.events, "Timeline event", "Timeline events"),
            (self.recordings, "recording", "recordings"),
        ]
        .into_iter()
        .filter(|(count, _, _)| *count > 0)
        .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
        .collect();
        match parts.as_slice() {
            [] => String::new(),
            [one] if self.fights + self.events + self.recordings == 1 => {
                format!("Its {one} stays.")
            }
            [one] => format!("Its {one} stay."),
            [rest @ .., last] => format!("Its {} and {last} stay.", rest.join(", ")),
        }
    }
}

#[derive(PartialEq, Eq)]
enum TonightRead {
    Draft(Uuid, u64),
    Disk(u64),
}

struct TonightLinks {
    read: TonightRead,
    files: design::memo::Revision,
    groups: PlannedGroups,
}

fn relative_path(draft: &Draft, folder: &Path) -> PathBuf {
    draft
        .path
        .strip_prefix(folder)
        .unwrap_or(&draft.path)
        .to_owned()
}

#[derive(Default)]
pub struct Sessions {
    draft_editor: splat_content::recovery::Editor,
    note_copy: Checkpoint<(Uuid, PathBuf, BackupRevision)>,
    template_copy: Checkpoint<(String, PathBuf, BackupRevision)>,
    /// `<file> is now a separate session.` and its Undo.
    separation_names: splat_content_ui::file_act::SeparationIndex<PathBuf>,
    separate: design::Results<splat_content_ui::file_act::SeparationOwner<PathBuf>, kept::Separate>,
    /// The DM showed or hid the party bar. Otherwise it shows while a session is played.
    pub party_bar: Option<bool>,
    /// The party has members, and the bar does not show, so the header offers it.
    pub party_hidden: bool,
    /// Only running combat locks the session. Setup and History leave it alone.
    pub run_open: bool,
    campaign: Option<Campaign>,
    folder: Option<PathBuf>,
    /// Why the folder cannot be used, or why the last write to it failed.
    folder_error: Option<FolderFault>,
    /// The current folder's listing, for the Session folder form and its footer. See
    /// `FolderScan`.
    folder_scan: Option<FolderScan>,
    /// `Moved <counts> to <folder>.`, one per campaign (`kept::FolderMoved`).
    folder_moves: design::Results<kept::FolderLink, kept::FolderMoved>,
    /// Review of PR 274, item 1: the plan row the DM just added or acted on, until the row
    /// after it is in view above the footer (or a few draws pass), the draws it took, and the
    /// pass it was last drawn in.
    pub(super) row_reveal: Option<(String, u8, u64)>,
    /// One result per event, indexed once per change for the open event's footer.
    link_updates: design::Results<kept::LinkedEvent, kept::LinkUpdate>,
    link_positions: design::results::FooterIndex<
        PathBuf,
        std::collections::HashMap<String, design::results::Position>,
    >,
    pub deleted_run: crate::encounter_run::RunDeletions,
    folder_text: String,
    /// The words the field opened with, even when the saved folder could not open.
    saved_folder_text: String,
    view: View,
    initial_panel: PanelState,
    pub notebooks: BTreeMap<Uuid, Notebook>,
    /// The event open in place in the plan.
    open_event: Option<String>,
    reveal_event: bool,
    open_planned: std::collections::HashMap<Uuid, (usize, String)>,
    show_fight_log: bool,
    /// One plan or summary change per note. Drawing a plan reads only that session's result.
    note_changes: std::collections::HashMap<
        kept::OfSession,
        design::Results<kept::OfSession, kept::NoteChange>,
    >,
    /// A journey's encounter checks in the plan.
    travel: plan::Travel,
    deletion_folder: Option<kept::Page>,
    plan_removals: design::results::FooterIndex<(PathBuf, Option<Uuid>, design::memo::Revision)>,
    plan_rulings: design::results::FooterIndex<(PathBuf, Option<Uuid>)>,
    /// The plan's view and results last for one selection. Drafts follow their session.
    scenes: plan::Scenes,
    scene_drafts: plan::SceneDrafts,
    /// The rewards record (F7): each `Add rewards` result by its note and fight.
    rewards: plan::Rewards,
    /// The note's plan as rows, built when the note, the content or the encounters change.
    plan_model: plan::PlanModelCache,
    /// What the plan's closed rows read from their data, kept by its inputs' revisions.
    plan_projection: plan::ProjectionCache,
    /// The played session's plan from its note's file while another session is selected
    /// (`gv_coming`), with no change to the selection: the checked read and its caches in one
    /// owner (`plan::PlayedPlan`).
    played_plan: Option<plan::PlayedPlan>,
    /// The count of reads of the played note: each read's revision, which never repeats.
    played_reads: u64,
    /// The plan's fights and groups still to come, for what they were worked out from
    /// (`gv_coming`), with a new revision each time they are worked out.
    coming: Option<(
        gpui_facade::ComingKey,
        crate::design::memo::Revised<std::sync::Arc<gpui_facade::Coming>>,
    )>,
    /// The fight behind the open event, read once.
    /// The open played fight's summary, kept with the run's file as last found (or why not):
    /// a different answer from the folder reads it again (R41, round 30 review F2).
    fight: Option<plan::KeptFight>,
    /// What the session before the selected one left, read once for each selection.
    last_time: Option<(Uuid, Option<LastTime>)>,
    /// The results of carry-over acts, by the session each changed.
    carries: carry::Carries,
    threads: threads::State,
    /// The listed notes. Every change gives a new revision, so what is worked out from them
    /// (the session being played) is kept until they change.
    notes: crate::design::memo::Revised<Vec<Note>>,
    /// The words of the session list's search.
    pub(super) list_search: String,
    /// The session list as rows, kept for the notes, their words and the search it was made
    /// for (`gv_list`): a frame with no change makes nothing.
    pub(super) list_model: Option<(gpui_facade::ListKey, std::rc::Rc<gpui_facade::ListModel>)>,
    /// How many times the list was made (`ListModel::made`).
    pub(super) list_builds: u64,
    /// The notes that share their label and date with another note, by the notes' revision.
    pub(super) list_twins: crate::design::memo::Memo<
        crate::design::memo::Revision,
        std::sync::Arc<std::collections::HashSet<Uuid>>,
    >,
    /// Where each note's id is in `notes`, made once per change of them: a frame finds a note
    /// by its id without a scan of the list (`gv_note_of`).
    ids: crate::design::memo::Memo<
        crate::design::memo::Revision,
        std::sync::Arc<std::collections::HashMap<Uuid, usize>>,
    >,
    /// The session being played and the dated words, kept for the inputs they were worked out
    /// from (`played_session`, `current_dated`).
    played: Option<(PlayedInputs, Played, Option<String>)>,
    /// The notes' revision the Timeline's session links were made from.
    links_of: Option<crate::design::memo::Revision>,
    /// The folder as last read: the one source of `notes`, `unreadable` and the notes' links
    /// on disk (`mentions_of`).
    folder_read: super::folder_read::SessionFolder,
    /// Dropped whenever the folder's last read changes.
    timeline_links: Option<TimelineLinks>,
    unreadable: Vec<String>,
    selected: Option<Uuid>,
    today: Option<String>,
    templates_list_only: bool,
    /// Prefer today's session to a higher-numbered future plan. Computed on a folder change.
    today_note: Option<Uuid>,
    /// The destination of manual entries for this visit to Timeline.
    next_event: Option<Option<Uuid>>,
    /// The session in play, or a suggestion while preparing.
    events_to: EventTarget,
    /// This window's last choices, by campaign.
    pub places: BTreeMap<Uuid, play::SessionPlace>,
    /// The run that actually reopened and its saved owner, if this build knew it.
    reopened_run: Option<play::ReopenedRun>,
    /// The Add menus' lists, kept for the read of the fights they are (`plan::AddNames`).
    add_names: design::memo::Memo<design::memo::Revision, std::sync::Arc<plan::AddNames>>,
    draft: Option<Draft>,
    form: Option<Form>,
    /// Changed forms hidden by navigation, keyed by the session being edited
    /// (or None for New session). Only Cancel or a successful save ends one.
    other_forms: Vec<Form>,
    /// Rebuild the ID and path index only when a details form enters or leaves the parked list.
    parked_details: std::cell::OnceCell<Arc<FileUndoLock>>,
    /// Only the toolbar needs the set of sessions with an unfinished date.
    parked_dates: std::cell::OnceCell<std::collections::HashSet<Uuid>>,
    /// Each form's last Cancel. The footer looks up only the displayed
    /// session's details and this folder's New session.
    discarded_forms: std::collections::HashMap<
        kept::OfSession,
        design::Results<kept::OfSession, kept::DiscardedForm>,
    >,
    other_template: Option<String>,
    templates: Vec<Template>,
    template: Option<String>,
    template_draft: Option<Draft>,
    /// The kept answer of the open note's compare with a move result's words (layout PR 9b-C).
    same_moved: design::text_draft::KeptCompare,
    new_template: Option<String>,
    template_error: Option<String>,
    /// Each deleted template's result and Undo, by its file.
    template_rows: design::results::FooterIndex<PathBuf>,
    deleted_templates: design::Results<kept::Template, kept::DeletedTemplate>,
    /// Each deleted session's result and Undo, by the session (`kept::DeletedSession`).
    deleted_rows: design::results::FooterIndex<PathBuf>,
    deleted_sessions: design::Results<kept::OfSession, kept::DeletedSession>,
    /// Each note move's result and `Undo move`, by campaign and session, so a session's
    /// footer reads only its own (`kept::MovedRow`).
    moved_rows: std::collections::HashMap<
        kept::OfSession,
        design::Results<kept::OfSession, kept::MovedRow>,
    >,
    /// The plan row that takes the keyboard in the next frame: the row a move or its Undo moved.
    plan_row_focus: Option<plan_order::RowId>,
    /// The session the delete dialog asks about, with what stays, as read at the press.
    deletion: design::removal::Removal<SessionRemoval, DeleteReason>,
    /// The words a draft's warning dropped, as their result (`Undo reload`, `Undo discard`).
    dropped: design::Results<kept::DraftFile, kept::Dropped>,
    /// A saved overwrite stays with its file across switches to another note or template.
    overwrites:
        std::collections::HashMap<PathBuf, design::Results<kept::DraftFile, kept::Overwritten>>,
    recordings: Vec<Recording>,
    recordings_error: Option<String>,
    live: Option<Live>,
    consent: Consent,
    /// The page's one notice (#597): what the last act or a job said, in its tone, the session
    /// it is about and whether it arrived by itself (`kept::PageNotice`). The store issues its
    /// order; a new notice replaces it.
    notices: design::Results<kept::Page, kept::PageNotice>,
    /// Expanding a recording report changes only its presentation. A later notice starts closed.
    expanded_report: Option<design::memo::Revision>,
    /// A job ended while the DM may be elsewhere.
    job_done: bool,
    /// The latest result stays after its completion notice is acknowledged.
    processed_session: Option<Uuid>,
    /// The recording that result came from, so deleting it clears the result.
    processed_recording: Option<PathBuf>,
    /// The latest result has something the DM must look at.
    job_warned: bool,
    alerts: Vec<Alert>,
    /// The footer line of the book's newest Add result in the open session
    /// (`Book::results.acts`, owned by its event), kept as data across frames (ruling L9):
    /// made again only when the store, the book or the saved-run facts changed.
    added_view: design::results::Retained<crate::timeline::OfEvent, SessionAct, plan::AddedInputs>,
    /// The Recordings panel shows the Timeline's own Add result until the DM changes tools.
    marker_add: Option<design::results::Ticket>,
    /// `Recording saved: …`, by the session whose recording it names.
    saved: design::Results<kept::OfSession, RecordingSaved>,
    notice_context: Option<(Option<Uuid>, View)>,
    job: Option<(Job, Uuid)>,
    reading: Option<Reading>,
    reveal_recording: Option<PathBuf>,
    /// The recording the delete dialog asks about, with its files as they were at the ask.
    confirm_delete: Option<crate::sessions::RecordingShown>,
    /// The recording the Process again dialog asks about, with its results as the dialog showed
    /// them: the only source of what a job may replace.
    confirm_again: Option<processing::Replace>,
    pub notes_open: bool,
    /// A quick note can temporarily borrow the shared draft from another
    /// session. Restore that page on return unless another action chose a note.
    before_panel: Option<Uuid>,
    focus_notes: Option<NoteLine>,
    /// Back to the note, with its caret where it was.
    refocus_note: bool,
    focus_form: Option<gpui_facade::FormField>,
    agenda: Agenda,
    /// The open run's name, and the session its event is in.
    pub open_run: Option<(String, Uuid)>,
    /// The open run's id, set with `open_run`: a delete refuses each session the run's event is
    /// in (`Event::is_in`), not only the one it started in.
    pub open_run_id: Option<Uuid>,
    /// Words typed in the run's Amount that go on in the note shown then (`words_for_note`).
    waiting_words: Option<WaitingWords>,
    /// A step of the run came between, in this session's note at this revision of its words:
    /// the next word typed starts a line of its own. Any other write, a load or another session
    /// ends it (`gv_note_edit` checks both).
    break_before_words: Option<(Uuid, splat_content_ui::note_editor::history::BodyRevision)>,
    /// The session whose note a view (a DM screen tile) holds an input method's composition in,
    /// as the page found it this frame (`gv_composing`): that note's draft stays open until the
    /// composition ends ([`Self::draft_held`]).
    composing_view: Option<Uuid>,
    move_run_here: Option<(Uuid, Uuid, String)>,
    /// One view of the book's Move it here result per campaign.
    moves: std::collections::HashMap<kept::Page, kept::Moved>,
    /// The last saved WAV and its stop time on the frame clock. The rail's word ends
    /// when the file goes, the campaign changes or `SAVED_WORD_FOR` elapses.
    saved_at: Option<(Uuid, PathBuf, f64)>,
    /// The timed recording words as of the last owner update (`Recording saved` shown, `Hearing
    /// sound` shown), with their revision.
    timed_words: TimedWords,
    note_had_focus: bool,
    /// A place the plan wrote to (a rewards block's last line, in characters) for the note's
    /// editor to show once: the session it was written in and the draft's revision after the
    /// write. Any later change of the note (typing, an Undo) or an explicit request
    /// for the keyboard ends it, so it never moves the DM's typing (`gv_take_caret_to_show`).
    caret_to_show: Option<(Uuid, splat_content_ui::note_editor::history::Place)>,
    /// The last look at the disk (`CHECK_DISK_EVERY`).
    last_check: Option<DiskLook>,
    /// When the folder was last scanned (`SCAN_EVERY`), on the frame clock.
    last_scan: Option<f64>,
    /// The open note's file and the count of its draft's writes that the folder's read last
    /// followed (`follow_own_write`).
    followed_write: Option<(PathBuf, u64)>,
    /// Row 123: a count that changes when a listing of the folder (`refresh`) finds other notes
    /// (an id, a file or a label), so a plan line's owner is checked against the notes only then.
    pub(super) notes_revision: u64,
    /// The campaign's manifest changed, so what holds a copy of it must reload.
    pub manifest_changed: Option<PathBuf>,
    /// The Sessions page is showing, so a button there need not lead here.
    pub on_page: bool,
    /// A modal is open over the app (the close prompt or the copy dialog, set by the frame
    /// logic). Ctrl+S waits for it, as every shortcut does.
    pub modal: bool,
    pub wants_recording_settings: Option<RecordingDestination>,
    /// The DM asked to see the session this is about.
    pub wants_sessions_page: bool,
    pub wants_event: Option<String>,
    /// The encounter to start, by its path.
    pub wants_fight: Option<String>,
    /// A planned fight's `Edit encounter`: its encounter, by its ID, opens in the editor, whose
    /// way back is this session.
    pub wants_edit_encounter: Option<Uuid>,
    pub wants_campaign_link: bool,
    pub wants_runs_refresh: bool,
    pub wants_new_fight: bool,
    pub wants_encounters: bool,
    pub wants_new_group: bool,
    /// The plan footer's `Undo discard` of a plan group, by its line's ticket
    /// (`Encounters::undo_group_discard_in_plan`).
    pub wants_group_undo: Option<design::results::Ticket>,
    /// The session whose plan a group is being assembled in. It is the one that gets the link.
    group_session: Option<Uuid>,
    /// B4 review F1: the plan's group whose name the DM pressed while an unsaved draft refuses
    /// to open it: the session and the group's stable id (B4b N2: not its path, which another
    /// group can take). The plan paints the refusing reason under that group's line. It ends at
    /// the next press of a group's name; when the plan's groups are read and that group is not
    /// among them (removed, renamed away, its file replaced by another group); and, in
    /// `lib.rs` while it is stored, when nothing unsaved refuses any more, another session is
    /// selected, or a new read of the campaign lost the group (B4c; that check is cached by
    /// `Encounters::plan_refusal_stands`, so an unchanged frame compares no draft).
    pub plan_group_refused: Option<(Option<Uuid>, Uuid)>,
    /// Notes that kept a group's old name, because they could not be written.
    rename_problem: Option<String>,
    /// The open fight's Arrivals panel, for a planned group that has come.
    pub wants_arrivals: Option<Uuid>,
    /// The path of a group to edit in the plan.
    pub wants_group: Option<String>,
    /// What tonight's note links, kept while another session's note is open.
    tonight_links: Option<TonightLinks>,
    no_groups: PlannedGroups,
    pub wants_back_to_run: bool,
    /// A saved run to open, to read in full.
    pub wants_saved_run: Option<PathBuf>,
    /// Resume and Continue must recheck the displayed file at dispatch.
    pub wants_resume: Option<crate::encounter_run::RunTarget>,
    pub wants_continue: Option<crate::encounter_run::RunTarget>,
    /// An entry to open in Lookup by its id: a planned fight's encounter.
    pub wants_lookup_id: Option<Uuid>,
    /// Where a link in an embedded note goes when opened in Lookup.
    pub wants_destination: Option<crate::lookup::card::Destination>,
    /// A scene's NPC or creature, by its ID, to start a fight that nobody planned with.
    pub wants_start_fight: Option<crate::world::StartFight>,
    /// A done scene's entry to open in Lookup with its Log field.
    pub wants_log: Option<SceneLog>,
    /// A command wrote a file, so Lookup must read the campaign again.
    pub wants_content_refresh: bool,
    /// The session notes came, went or moved: Lookup's index reads them again.
    pub wants_index_refresh: bool,
}

/// A page notice that is a fault: an act that failed, or one the DM must check. Its words are
/// the page's own sentence; the kind gives the tone.
enum PageFault {
    Failed(Sentence),
    Check(Sentence),
}

impl Fault for PageFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Failed(_) => Severity::NotSaved,
            Self::Check(_) => Severity::NeedsFixing,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Failed(words) | Self::Check(words) => words.clone(),
        }
    }
}

use splat_content_ui::session_notes::notice_sentence;

/// The words a conflict or discard choice dropped and their Undo, in the footer
/// of the pane that holds the draft: the result its store keeps (M0437), with the store's order,
/// taken at the act, and its ticket. The Undo names the draft's note or template (`name`,
/// M0438, M0440).
fn add_dropped<'f>(
    frame: &'f PaneFrame,
    messages: &mut Messages<'f, SessionAct>,
    draft: &Draft,
    name: &str,
    sessions: &Sessions,
) {
    if draft.dropped.is_none() {
        if let Some(shown) = sessions
            .overwrites
            .get(&draft.path)
            .and_then(|results| results.newest_first(&draft.path).next())
            .filter(|shown| shown.value().revision == draft.revision())
        {
            messages.kept(shown.outcome(frame, |_| {
                KeptOutcome::Notice(
                    Notice::new(crate::sentence!("Replaced the file with your draft.")),
                    UndoStep::of(Verb::Overwrite, name).pressed_as(SessionAct::UndoDrop),
                )
            }));
        }
        return;
    }
    let Some(shown) = sessions.dropped.get(&kept::DraftFile {
        path: draft.path.clone(),
    }) else {
        return;
    };
    messages.kept(shown.outcome(frame, |dropped| {
        if dropped.reloaded {
            KeptOutcome::Notice(
                Notice::new(crate::sentence!(
                    "Reloaded from disk. Undo before you edit, open another note or change the file."
                )),
                UndoStep::of(Verb::Reload, name).pressed_as(SessionAct::UndoDrop),
            )
        } else {
            KeptOutcome::Notice(
                Notice::new(crate::sentence!("Draft discarded.")),
                UndoStep::of(Verb::Discard, name).pressed_as(SessionAct::UndoDrop),
            )
        }
    }));
}

/// After a draft's warning: a Reload or Discard that dropped the draft's words records their
/// result, at the act, so it lists as the newest.
fn keep_dropped(
    dropped: &mut design::Results<kept::DraftFile, kept::Dropped>,
    draft: &Draft,
    act: DraftAct,
) {
    if matches!(act, DraftAct::Reload | DraftAct::Discard)
        && let Some(words) = &draft.dropped
    {
        dropped.record(kept::Dropped {
            file: kept::DraftFile {
                path: draft.path.clone(),
            },
            reloaded: matches!(words, Dropped::Reloaded(_)),
        });
    }
}

fn processing_llm(settings: &ProcessingSettings) -> String {
    let config = settings.in_use();
    if config.provider == processing::Provider::CodexCli {
        format!("Codex ({})", config.llm_model.trim())
    } else {
        processing::host(&config.llm_url)
    }
}

const RECORDED_CONTEXT: &str = "the recorded session’s name, notes and events";

fn recording_destination(
    settings: &ProcessingSettings,
    plan: processing::AudioPlan,
    draft: bool,
) -> String {
    let llm = processing_llm(settings);
    let from = if draft { "current draft" } else { "saved file" };
    let review = format!(
        "{llm} receives the raw transcript, any saved first pass (unchecked) and {RECORDED_CONTEXT} (notes from the {from})."
    );
    let audio = match plan {
        processing::AudioPlan::TranscriptOnly => {
            return format!("{review} The audio is not sent again.");
        }
        processing::AudioPlan::Remaining { first, total } => {
            format!("The rest of the audio (parts {first} to {total})")
        }
        processing::AudioPlan::All => "The audio".to_owned(),
    };
    let config = settings.in_use();
    let prompt = if processing::accepts_prompt(&config.speech_model) {
        format!(
            " Each part includes the session and campaign names and up to {} characters of earlier transcript text.",
            processing::SPEECH_PROMPT_CHARACTERS
        )
    } else {
        String::new()
    };
    format!(
        "{audio} goes to {} for a transcript.{prompt}\n{review}",
        processing::host(&config.speech_url)
    )
}

/// A clean result: the same status in the session list as on the recording's own row.
fn processed_clean() -> Status<'static> {
    Status {
        icon: icons::OK,
        word: "Processed",
        color: colors().result.success,
    }
}

pub fn processed_warning() -> Status<'static> {
    Status {
        icon: icons::WARN,
        word: "Processed, with a warning",
        color: colors().result.warning,
    }
}

/// R5: what a recording, its processing or its result shows now. One producer makes it
/// (`Sessions::recording_status`, and `Sessions::rail_recording_status` for the rail), and every
/// place that shows it (the rail, the list row, the Record line, the Recordings panel, the banner)
/// takes its colours from it: no screen picks the colour of a live recording. Red is a fault: a
/// live recording paints only its record icon in the `recording` token, its words in the text
/// colour (`StatusKind::Recording`).
#[derive(Clone, Copy, Debug)]
pub struct RecordingStatus {
    pub icon: &'static str,
    pub word: &'static str,
    look: RecordingLook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecordingLook {
    /// A status whose kind decides its icon's and its words' colours.
    Kind(design::StatusKind),
    /// The icon and the words in one colour: a fault, a warning, a result.
    One(Color),
}

impl RecordingStatus {
    /// A live recording that saves audio.
    pub fn live() -> Self {
        let kind = design::StatusKind::Recording;
        Self {
            icon: kind.icon(),
            word: "Recording",
            look: RecordingLook::Kind(kind),
        }
    }

    fn one(status: Status<'static>) -> Self {
        Self {
            icon: status.icon,
            word: status.word,
            look: RecordingLook::One(status.color),
        }
    }

    pub fn icon_color(self) -> Color {
        match self.look {
            RecordingLook::Kind(kind) => kind.icon_color(),
            RecordingLook::One(color) => color,
        }
    }

    pub fn word_color(self) -> Color {
        match self.look {
            RecordingLook::Kind(kind) => kind.word_color(),
            RecordingLook::One(color) => color,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WrittenRead {
    notes: design::memo::Revision,
    event: design::memo::Revision,
    draft: Option<(Uuid, splat_content_ui::note_editor::history::BodyRevision)>,
}

fn words_to_read(body: &str) -> String {
    super::without_empty_sections(&crate::timeline::checks::without_marks(body))
}

/// Travel marks leave line breaks intact. Count the original bytes before
/// the retained line so marks and empty headings both stay in the draft.
fn excerpt_source(body: &str, excerpt: &crate::lookup::panel_view::Excerpt) -> Option<usize> {
    let words = timeline::checks::without_marks(body);
    let mut selected = None;
    let shown = super::read_sections(&words, |number, range| {
        if range.contains(&excerpt.at) {
            selected = Some((number, range.start));
        }
    });
    if shown != excerpt.text.as_ref() {
        return None;
    }
    let (number, start) = selected?;
    let mut lines = body.split_inclusive('\n');
    let before: usize = lines.by_ref().take(number).map(str::len).sum();
    let line = lines.next()?;
    // Only a trailing mark leaves the selected column unchanged.
    let visible = shown.get(start..)?.lines().next()?;
    line.starts_with(visible)
        .then_some(before + (excerpt.at - start))
}

#[cfg(test)]
fn updated_event_links(body: &str, book: &Book) -> (String, usize) {
    links_for_event(body, book, None)
}

fn links_for_event(body: &str, book: &Book, only: Option<&str>) -> (String, usize) {
    let shape = book.shape();
    let days = shape.days();
    let mut out = String::new();
    let mut copied = 0;
    let mut count = 0;
    timeline::each_reference(body, |start, end, id, label| {
        out.push_str(&body[copied..start]);
        if only.is_none_or(|only| only == id)
            && let Some(at) = book.position(id)
            && let Some(event) = book.events().get(at)
            && let Some(label) = label
            && book
                .renamed_links
                .get(id)
                .is_some_and(|old| old.iter().any(|old| old == label))
            && label != timeline::reference_label(event, days[at])
        {
            // A link in a table keeps its `\|` (`links::Inside`).
            let bar = splat::content::links::Inside::of(&body[start + 2..end - 2]).bar();
            out.push_str(&timeline::reference(event, days[at]).replacen('|', bar, 1));
            count += 1;
        } else {
            out.push_str(&body[start..end]);
        }
        copied = end;
    });
    out.push_str(&body[copied..]);
    (out, count)
}

/// The lines that hold prose, never a line made only of links.
fn prose<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let lines: Vec<_> = lines
        .into_iter()
        .filter(|line| {
            let mut prose = line.trim().trim_start_matches(['-', '*', ' ']).to_owned();
            while let Some(start) = prose.find("[[") {
                let Some(end) = prose[start..].find("]]") else {
                    break;
                };
                prose.replace_range(start..start + end + 2, "");
            }
            !prose.trim().is_empty()
        })
        .collect();
    (!lines.is_empty()).then(|| plain_links(lines.join("\n").trim()))
}

/// The lines of words of `body` that start in `range` (`Headings::blocks`): never a heading's
/// line or a line in a code block.
fn words_in<'a>(
    found: &'a super::Headings<'_>,
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = &'a str> + 'a {
    found.blocks(range).filter_map(|block| match block.kind {
        super::Kind::Words(line) => Some(line),
        super::Kind::Heading | super::Kind::Code { .. } => None,
    })
}

/// The prose under a note's `What happened` (`Headings::section`, `words_in`): the session's own
/// words, as the Last time line and Carry over both read them.
fn written_prose(found: &super::Headings<'_>) -> Option<String> {
    let section = found.section("What happened")?;
    prose(words_in(found, section.words))
}

/// The recap's list of what the DM already recorded in `session`: each event in it, a fight
/// that went on in it too, one per line.
fn recorded_events(book: &Book, session: Uuid) -> Vec<String> {
    let days = timeline::day_numbers(book.events());
    book.events()
        .iter()
        .zip(&days)
        .filter(|(event, _)| event.is_in(Some(session)))
        .map(|(event, day)| format!("- {}", timeline::Stored::of(event).name(*day)))
        .collect()
}

/// What a recording's processing sends to the outside service with the audio: the session's
/// name, its note's words that may be sent out (`shareable_words`), and the events the DM
/// already recorded.
fn recording_context(label: &str, body: &str, events: &[String]) -> String {
    format!(
        "{label}\n\n{}\n\nEvents the DM already recorded:\n{}",
        super::shareable_words(body),
        events.join("\n")
    )
}

/// Only the Last time excerpt drops inline Markdown. Carry over still gets the original prose.
fn recap_preview(body: &str, processed: impl FnOnce() -> Option<String>) -> Option<String> {
    use pulldown_cmark::{Event, TagEnd};

    let words = recap_prose(body, processed)?;
    let mut shown = String::new();
    for (event, _) in splat::content::note_events(&words) {
        match event {
            Event::Text(text) | Event::Code(text) => shown.push_str(&text),
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Item)
                if !shown.ends_with('\n') =>
            {
                shown.push('\n')
            }
            _ => {}
        }
    }
    let shown = shown.trim();
    (!shown.is_empty()).then(|| shown.to_owned())
}

/// Prefer What happened, then the processed recap, then the first line of prose
/// outside the previous recap and the plan. The caller removes the title and date.
fn recap_prose(body: &str, processed: impl FnOnce() -> Option<String>) -> Option<String> {
    // Only words that may be shown to players: never the DM's secrets.
    let shared = super::shareable_words(body);
    let body = shared.as_ref();
    // The note's headings, read once for every section below.
    let found = super::headings(body);
    if let Some(words) = written_prose(&found) {
        return Some(words);
    }
    if let Some(words) = processed() {
        return Some(words);
    }
    // Skipped: every section under the recap's and the plan's headings, walked once in the
    // note's order beside the blocks.
    let mut skipped: Vec<_> = ["Recap of last time", super::PLAN]
        .into_iter()
        .flat_map(|name| found.sections(name))
        .map(|section| section.words)
        .collect();
    skipped.sort_by_key(|range| range.start);
    let mut skipped = skipped.into_iter().peekable();
    found
        .blocks(0..body.len())
        .filter(|block| {
            let at = block.lines.start;
            while skipped.peek().is_some_and(|range| range.end <= at) {
                skipped.next();
            }
            !skipped.peek().is_some_and(|range| range.contains(&at))
        })
        .find_map(|block| {
            let super::Kind::Words(line) = block.kind else {
                return None;
            };
            let line = super::task_parts(line.trim()).map_or(line, |(_, words)| words);
            prose([line])
        })
}

/// Keep plan links in the file, but show the plan only once beside the note. `scenes`
/// are the scenes' whole lines, as the plan model found them.
#[cfg(test)]
pub(super) fn compact_plan_for_reading(
    body: &str,
    fights: &[PlanFight],
    groups: &[std::sync::Arc<crate::encounter_run::RunGroup>],
    scenes: &[&str],
    beside: bool,
) -> String {
    let mut text = body.to_owned();
    if let Some((range, summary)) = compact_plan(
        &super::headings(body),
        &plan::targets(fights, groups),
        scenes,
        0,
        beside,
    ) {
        text.replace_range(range, summary.as_deref().unwrap_or_default());
    }
    text
}

/// The exact source range replaced by the plan summary in the note. When
/// the plan sits beside the note, omit the heading and rows together.
fn compact_plan(
    headings: &super::Headings<'_>,
    targets: &plan::Targets,
    scenes: &[&str],
    events: usize,
    beside: bool,
) -> Option<(std::ops::Range<usize>, Option<String>)> {
    let found = headings.section(super::PLAN)?;
    // The plan's blocks (`Headings::blocks`): a heading or a code block in it is the DM's own,
    // so the plan stays as it is.
    let mut own = false;
    // A line planned from a journey's check ends with its mark, which no reader shows.
    let lines: Vec<_> = headings
        .blocks(found.words.clone())
        .filter_map(|block| match block.kind {
            super::Kind::Words(line) => Some(line),
            super::Kind::Heading | super::Kind::Code { .. } => {
                own = true;
                None
            }
        })
        .filter(|line| !line.trim().is_empty())
        .map(|line| crate::timeline::checks::marked(line).words)
        .collect();
    let mut fight_count = 0;
    let mut group_rows = std::collections::HashSet::new();
    let scene_lines: std::collections::HashSet<_> = scenes.iter().copied().collect();
    let only_planned_links = !own
        && !lines.is_empty()
        && lines.iter().all(|line| {
            if scene_lines.contains(line.trim_end()) {
                return true;
            }
            let Some(link) = line
                .trim()
                .strip_prefix("- ")
                .or_else(|| line.trim().strip_prefix("* "))
            else {
                return false;
            };
            let links = super::each_link(link);
            let [(target, span)] = links.as_slice() else {
                return false;
            };
            if *span != (0..link.len()) {
                return false;
            }
            match targets.resolve(target).one() {
                Some(plan::Target::Fight(_)) => fight_count += 1,
                Some(plan::Target::Group(at)) => {
                    group_rows.insert(*at);
                }
                None => return false,
            }
            true
        });
    if !only_planned_links {
        return None;
    }
    let group_count = group_rows.len();
    let counts = [
        (fight_count, "fight", "fights"),
        (group_count, "group", "groups"),
        (scenes.len(), "scene", "scenes"),
        (events, "event", "events"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, one, many)| design::count(count, one, many))
    .collect::<Vec<_>>();
    let words = format!("{}, in the plan", splat_campaign::and_list(&counts));
    Some(if beside {
        (found.heading.start..found.words.end, None)
    } else {
        (found.words, Some(words))
    })
}

/// Whether `body` has written words (`Headings::blocks`): a code block, or a line of words that
/// is not blank and not a lone list mark or rule. A heading is not.
fn has_written_text(found: &super::Headings<'_>, range: std::ops::Range<usize>) -> bool {
    found.blocks(range).any(|block| match block.kind {
        super::Kind::Words(line) => {
            let line = line.trim();
            !line.is_empty() && !matches!(line, "-" | "*" | "---")
        }
        super::Kind::Code { .. } => true,
        super::Kind::Heading => false,
    })
}

/// A session that is not tonight's: the session being played is dated before today, or the open
/// session is not the one being played. Nothing is lost while it waits for the DM's act, but a
/// forgotten `New session` files tonight's notes and audio in the wrong place, and the rail
/// already marks it as a warning; so every place that says it is a warning (R41; the design
/// system's "the warning that this is not the session being played or that its date has
/// passed"). This is the one value that the Session footer, the Notes panel's footer, the Record
/// step and the rail's `Old session` read.
pub struct NotTonight;

impl NotTonight {
    /// The tone of every place that says it.
    const TONE: Tone = Tone::Warning;

    /// A footer's notice of it, in its tone.
    fn notice<A>(words: Sentence) -> Notice<A> {
        match Self::TONE {
            Tone::Warning => Notice::warning(words),
            _ => Notice::new(words),
        }
    }

    /// The rail's mark while a run files itself under a session dated before today.
    pub fn rail() -> Status<'static> {
        let (icon, color) = match Self::TONE {
            Tone::Warning => (icons::WARN, colors().result.warning),
            _ => (icons::INFO, colors().result.info),
        };
        Status {
            icon,
            word: "Old session",
            color,
        }
    }
}

/// Session numbers can repeat after a missing note is saved as a new file.
fn session_warning_names(open: &Note, destination: &Note) -> (String, String) {
    let name = |note: &Note| {
        if open.number == destination.number {
            note.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            note.label()
        }
    };
    (name(open), name(destination))
}

/// After Discard, a note with no file left: the editor shows its last saved words.
const DISCARDED_GONE: &str = "This file is gone from the folder. The editor shows its last saved words. Save them as a new file to keep them.";

/// A choice of a draft's warning (`draft_warning`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftAct {
    Overwrite,
    Reload,
    SaveAgain,
    SaveMoved,
    Discard,
    Save,
}

impl Sessions {
    /// The note and template share the conflict choices and their results.
    fn apply_draft_act(&mut self, template: bool, revision: u64, act: DraftAct) {
        let Some(draft) = (if template {
            self.template_draft.as_mut()
        } else {
            self.draft.as_mut()
        }) else {
            return;
        };
        // A choice belongs to the draft the DM saw, even if a different one is open now.
        if draft.revision() != revision {
            return;
        }
        match act {
            DraftAct::Overwrite => {
                if let Some(write) = draft.overwrite()
                    && write.written() != write.replaced()
                {
                    self.overwrites
                        .entry(draft.path.clone())
                        .or_default()
                        .record(kept::Overwritten {
                            file: kept::DraftFile {
                                path: draft.path.clone(),
                            },
                            write,
                            revision: draft.revision(),
                        });
                }
            }
            DraftAct::Reload => {
                drop(draft.reload_keeping_undo());
            }
            DraftAct::SaveAgain => draft.save_again(),
            DraftAct::SaveMoved => draft.save_moved(),
            DraftAct::Discard => draft.discard(),
            DraftAct::Save => draft.save(),
        }
        keep_dropped(&mut self.dropped, draft, act);
    }
}

/// A missing note's words. A known new place says why it is offered; with none, the file is
/// only gone.
fn missing_note_words(moved_to: Option<String>) -> String {
    moved_to.map_or_else(
        || "This file is gone from the folder. Your draft is still here. Choose where to save it, or discard it.".to_owned(),
        |path| format!("This note was moved or renamed. It is now {path}. Your draft is still here."),
    )
}

/// The banner can appear beside another editor. Identify the template or note
/// in each warning, keeping the underlying cause.
fn owned_words(subject: Option<&str>, words: &str) -> String {
    let Some(subject) = subject else {
        return words.to_owned();
    };
    if let Some(rest) = words
        .strip_prefix("This note ")
        .or_else(|| words.strip_prefix("This file "))
    {
        format!("{subject} {rest}")
    } else if let Some(rest) = words.strip_prefix("Not saved. ") {
        format!("{subject} was not saved. {rest}")
    } else {
        format!("{subject}: {words}")
    }
}

fn recording_recovery(missing_input: bool) -> &'static str {
    if missing_input {
        "Choose an input, then record again."
    } else {
        "Check the microphone, then record again."
    }
}

/// Plain words for an error the recorder is known to give. Its own words stay in hover.
fn plain_recorder_words(said: &str) -> Option<&'static str> {
    let said = said.to_lowercase();
    [
        (MISSING_INPUT_ERROR, "the microphone is no longer connected"),
        (
            "device or resource busy",
            "another program is using the microphone",
        ),
        (
            "permission denied",
            "the system did not let Splat use the microphone",
        ),
    ]
    .into_iter()
    .find(|(known, _)| said.contains(known))
    .map(|(_, plain)| plain)
}

/// The hover for a plain recorder error: what the recorder itself said.
fn recorder_said(said: &str) -> String {
    format!(
        "The recorder said: {}.",
        said.trim().trim_end_matches(['.', '!', '?'])
    )
}

fn recording_detail(words: &str, missing_input: bool, recovery: bool) -> String {
    if let Some(cancelled) = words.strip_prefix("Processing cancelled: ") {
        if let Some(tail) = cancelled.strip_prefix("Transcribing part ") {
            let part = tail.split('.').next().unwrap_or(tail);
            return format!("Cancelled at part {part}. Continue processing goes on from there.");
        }
        let step = cancelled.split(". Cancelled.").next().unwrap_or(cancelled);
        return format!("Cancelled during {step}. Continue processing goes on from there.");
    }
    if let Some(said) = words.strip_prefix("Stopped by itself:") {
        let said = said.trim().trim_end_matches('.');
        let reason = plain_recorder_words(said).unwrap_or(said);
        let mut detail = format!("Stopped by itself: {reason}.");
        if recovery {
            detail.push(' ');
            detail.push_str(recording_recovery(missing_input));
        }
        return detail;
    }
    let detail = words.strip_prefix("Failed: ").unwrap_or(words);
    if let Some((step, rest)) = detail.split_once(", ")
        && let Some((elapsed, error)) = rest.split_once(". ")
        && (elapsed.ends_with(" s") || elapsed.ends_with(" min"))
    {
        return format!(
            "Processing stopped at {}, after {elapsed}. {error}",
            step.replacen(": ", ", ", 1).to_lowercase()
        );
    }
    detail.to_owned()
}

fn clock(seconds: u64) -> String {
    if seconds < 3600 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
    }
}

use processing::elapsed as spoken_length;

fn file_size(bytes: u64) -> String {
    match bytes {
        0 => "0 KB".to_owned(),
        1..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ => format!("{:.0} MB", bytes as f64 / 1_000_000.0),
    }
}

impl Sessions {
    /// The campaign's folder: a session note's draft refuses a save while it is read only, as
    /// `save_entry` does (`Draft::in_campaign`).
    pub(crate) fn campaign_root(&self) -> Option<std::path::PathBuf> {
        self.campaign.as_ref().map(|campaign| campaign.path.clone())
    }

    pub fn end_superseded(&mut self) {
        let event = design::results::FileEvent::Superseded;
        self.link_updates
            .disk_changed(kept::LinkUpdate::still_owned);
        self.separate.sweep_files(&event);
        self.deleted_templates.sweep_files(&event);
        self.overwrites.retain(|_, results| {
            results.disk_changed(|result| !result.write.act().superseded());
            !results.is_empty()
        });
    }

    /// Closing a draft releases a Reload or Discard result. A saved overwrite remains
    /// with the file. Check only the open files, once per revision.
    fn end_dropped(&mut self) {
        self.dropped.end_unreachable(|result| {
            [self.draft.as_ref(), self.template_draft.as_ref()]
                .into_iter()
                .flatten()
                .any(|draft| draft.path == result.file.path && draft.dropped.is_some())
        });
        for draft in [self.draft.as_ref(), self.template_draft.as_ref()]
            .into_iter()
            .flatten()
        {
            let Some(results) = self.overwrites.get_mut(&draft.path) else {
                continue;
            };
            results.disk_changed(|result| {
                if result.revision == draft.revision() {
                    return true;
                }
                // A fresh read can be the same note reopened. Check the bytes once per read.
                result.revision = draft.revision();
                draft.state == DraftState::Clean
                    && draft.file_text() == Some(result.write.written())
            });
            if results.is_empty() {
                self.overwrites.remove(&draft.path);
            }
        }
    }

    /// Follow the active campaign, watch the recorder and the job, and save what is due.
    pub fn poll(&mut self, ctx: &StateContext, active: Option<&Campaign>, book: &mut Book) {
        if self.campaign.as_ref().map(|c| (c.id, &c.path)) != active.map(|c| (c.id, &c.path)) {
            self.open_campaign(active);
        }
        self.link_book(book);
        book.open(self.folder.as_deref());
        self.follow_fight(book);
        self.end_dropped();
        if let Some(live) = &mut self.live {
            live.recorder.poll();
            if live.recorder.finishing() || matches!(live.recorder.health(), Health::Stopped(_)) {
                self.stop_recorder();
                ctx.request_repaint_after(Duration::from_millis(50));
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        if let Some((job, session)) = &mut self.job {
            let session = *session;
            if let Some(result) = job.poll() {
                self.finish_job(result, session);
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        for draft in [&mut self.draft, &mut self.template_draft]
            .into_iter()
            .flatten()
        {
            if draft.autosaves() {
                #[cfg(not(any(test, feature = "test-support")))]
                if draft.due_at(std::time::Instant::now()) {
                    draft.save();
                }
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
        // The page's timers run on the frame clock, which a test holds still.
        let now = crate::frame_clock::now();
        if self
            .last_check
            .is_none_or(|look| now - look.at >= CHECK_DISK_EVERY.as_secs_f64())
        {
            self.last_check = Some(DiskLook::after(self.last_check, now));
            // Check the footer and rail at this bounded interval, even while
            // nothing records. Neither needs a disk read on each frame.
            self.check_saved_recordings();
            for retry in self
                .alerts
                .iter_mut()
                .filter_map(|alert| alert.retry.as_mut())
            {
                retry.audio = processing::AudioPlan::read(&retry.path);
                retry.summary = processing::summary_path(&retry.path).exists();
            }
            // The live file's length and size change, and it can appear after the first look.
            if self.live.as_ref().map(|live| live.session) == self.selected
                && self.selected.is_some()
            {
                self.refresh_recordings();
            } else if self
                .selected
                .is_some_and(|session| self.recording_row_here(session))
            {
                // A sync may change the next part while the row is visible.
                for row in &mut self.recordings {
                    row.audio = processing::AudioPlan::read(&row.path);
                    row.transcript = processing::transcript_path(&row.path).exists();
                    row.summary = processing::summary_path(&row.path).exists();
                    row.first = processing::cleaned_path(&row.path).exists();
                    row.marked = processing::marked_path(&row.path).exists();
                    row.review = processing::review_path(&row.path).exists();
                }
            }
            for draft in [&mut self.draft, &mut self.template_draft]
                .into_iter()
                .flatten()
            {
                draft.follow_disk();
            }
            if let Some(read) = &mut self.played_plan {
                read.follow_disk(&mut self.played_reads);
            }
        }
        // Round 30 re-check N1 of PR 400: a kept `Recording saved: …` must end when its file goes
        // also with no input, so while one is kept the app wakes for the next disk check. Only
        // then: with nothing kept, this asks for no frame.
        if self.saved_at.is_some() || !self.saved.is_empty() {
            let since = self.last_check.map_or(CHECK_DISK_EVERY, |look| {
                Duration::from_secs_f64((now - look.at).clamp(0.0, CHECK_DISK_EVERY.as_secs_f64()))
            });
            ctx.request_repaint_after(CHECK_DISK_EVERY.saturating_sub(since));
        }
        if let Some(id) = self.draft.as_mut().and_then(|draft| draft.restored.take()) {
            self.refresh();
            let missing = self.selected.filter(|old| self.gv_note_of(*old).is_none());
            self.scene_drafts.recreated(missing, id);
            self.selected = Some(id);
            self.refresh_recordings();
        }
        self.follow_own_write();
        // Notes can be renamed or moved in Obsidian, so the list follows the folder.
        if self
            .last_scan
            .is_none_or(|at| now - at >= SCAN_EVERY.as_secs_f64())
        {
            self.last_scan = Some(now);
            self.scan_folder();
        }
        self.link_book(book);
        // Row 123: the note's own events end a plan line's result, and its journey's removal
        // ends a refused Undo's answer, on every page.
        self.follow_plan_line();
        self.follow_note_change();
        self.end_plan_answers_of_lost_journeys(book);
        book.poll(ctx);
        // After the book's last update this frame, so the Add result is checked against the
        // book its footer will read.
        self.settle_timed(ctx);
    }

    /// A panel can own actions only while the DM can reach its contents.
    fn recordings_here(&self, session: Uuid) -> bool {
        self.on_page
            && self.selected == Some(session)
            && self.panel_state() == PanelState::Open(Panel::Recordings)
            && self.panel_available()
            && self.reading.is_none()
    }

    fn recording_row_here(&self, session: Uuid) -> bool {
        self.recordings_here(session) && !self.recordings.is_empty()
    }

    // An older WAV, or the live file under a new name, has no Stop action.
    fn live_row_here(&self, live: &Live) -> bool {
        self.recording_row_here(live.session)
            && self
                .recordings
                .iter()
                .any(|row| row.path == live.recorder.path())
    }

    // An unverified file may have no row. Keep its warning on every page.
    fn alert_row_here(&self, alert: &Alert) -> bool {
        self.recordings_here(alert.session)
            && alert
                .path()
                .is_some_and(|path| self.recordings.iter().any(|row| row.path == path))
    }

    fn stalled_elsewhere(&self) -> Option<&Live> {
        self.live
            .as_ref()
            .filter(|live| live.recorder.stalled() && !self.live_row_here(live))
    }

    /// Only the current fault offers recovery. A recording's saved stop reason is history.
    fn recording_recovery_row(&self) -> Option<usize> {
        let path = if let Some(live) = &self.live {
            if !live.recorder.stalled() {
                return None;
            }
            live.recorder.path()
        } else {
            self.alerts
                .iter()
                .find_map(|alert| alert.stopped.as_deref())?
        };
        self.recordings.iter().position(|row| row.path == path)
    }

    fn process_row(&self, settings: &ProcessingSettings) -> Option<usize> {
        self.recordings.iter().position(|row| {
            !row.summary
                && self
                    .processing_blocked(&row.path, row.audio, row.summary, settings)
                    .is_none()
        })
    }

    /// One enabled recovery action owns primary across the composed screen.
    fn banner_primary_owner(&self, settings: &ProcessingSettings) -> Option<usize> {
        if self.consent != Consent::Closed {
            return None;
        }
        if self.stalled_elsewhere().is_some() {
            return Some(usize::MAX);
        }
        let visible = |alert: &&Alert| !self.alert_row_here(alert);
        self.alerts
            .iter()
            .enumerate()
            .find(|(_, alert)| {
                visible(alert)
                    && alert.kind == AlertKind::Stopped
                    && (settings.input_missing()
                        || alert.missing_input()
                        || self.record_blocked(settings).is_none())
            })
            .or_else(|| {
                if self
                    .selected
                    .is_some_and(|session| self.recording_row_here(session))
                    && (self.recording_recovery_row().is_some()
                        || self.process_row(settings).is_some())
                {
                    return None;
                }
                self.alerts.iter().enumerate().find(|(_, alert)| {
                    visible(alert)
                        && alert.retry.as_ref().is_some_and(|retry| {
                            self.processing_blocked(
                                &retry.path,
                                retry.audio,
                                retry.summary,
                                settings,
                            )
                            .is_none()
                        })
                })
            })
            .map(|(index, _)| index)
    }

    /// The notice that arrived on its own is still the one to show.
    fn notice_arrived(&self) -> bool {
        self.notice().is_some_and(|notice| notice.arrived)
    }

    /// Round 26 FM7: the session's own Recordings panel shows the processed row, so the DM has
    /// read the `is processed` notice there. Its banner does not show, and the view ends it.
    fn processed_notice_read_here(&self) -> bool {
        self.notice_arrived()
            && self
                .notice_session()
                .is_some_and(|session| self.recording_row_here(session))
    }

    fn notebook_visible(&self) -> bool {
        self.on_page
            && self.view == View::Notes
            && (!self.gv_form_open() || self.gv_editing_details())
    }

    fn has_banner_notices(&self) -> bool {
        let notes = self.notebook_visible();
        let selected = self.gv_selected_note();
        (notes
            && self.notice_arrived()
            && !self.processed_notice_read_here()
            && (self.notice_session().is_none() || self.notice_session() == self.selected))
            || (notes && selected.is_some_and(|note| !note.also.is_empty()))
            || (notes && !self.unreadable.is_empty())
            || self.draft.as_ref().is_some_and(Draft::needs_attention)
            || (self.on_page
                && self.view == View::Templates
                && self
                    .template_draft
                    .as_ref()
                    .is_some_and(Draft::needs_attention))
    }

    /// The session note's name for its warning: `Session 1: The Bridge`, or its file's name
    /// when the note is no longer listed.
    fn note_name(&self) -> Option<String> {
        let draft = self.draft.as_ref()?;
        Some(self.gv_selected_note().map_or_else(
            || {
                draft
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
            Note::label,
        ))
    }

    fn banner_has_primary(&self, settings: &ProcessingSettings) -> bool {
        self.banner_primary_owner(settings).is_some()
    }

    fn scan_folder(&mut self) {
        // The folder's listing follows the disk also while the New session form is open; the
        // form and its unsent words are not refreshed.
        self.end_folder_listing();
        if self.form.is_some() {
            // The form's choices follow the folder, so a template removed outside shows its
            // reason before the press; the form's own words stay.
            if let Some(folder) = &self.folder {
                self.templates = list_templates(folder);
            }
            return;
        }
        self.refresh();
        if let (Some(id), Some(draft)) = (self.selected, &self.draft) {
            // A discarded or reloaded draft keeps its Undo until the DM uses it or types. The
            // scan does not follow the note to a new file under it, or the Undo would go.
            if !draft.unsaved() && draft.dropped.is_none() {
                match self.notes.iter().find(|note| note.id == id) {
                    // A composition in a view of the note holds its draft: the move is
                    // followed at the scan after it ends.
                    Some(note) if note.path != draft.path && !self.draft_held() => {
                        // The one note with this ID moved, so its Undo goes with it. A copy
                        // that claims the ID too is not followed.
                        let moved = note
                            .also
                            .is_empty()
                            .then(|| (draft.path.clone(), note.path.clone()));
                        if let Some(leaving) = self.draft.take() {
                            self.rewards.park(id, leaving);
                        }
                        self.select(Some(id));
                        if let Some((from, to)) = moved {
                            let owner = self.of_session(Some(id));
                            if let Some(links) = self.note_changes.get_mut(&owner) {
                                links.source_changed(|link| {
                                    link.undo.moved(&from, &to);
                                    true
                                });
                            }
                            self.carries.moved(&from, &to);
                        }
                    }
                    None => {
                        self.draft = None;
                        self.select(self.notes.first().map(|note| note.id));
                    }
                    Some(_) => {}
                }
            }
        }
    }

    fn finish_job(&mut self, result: Result<Option<String>, String>, session: Uuid) {
        let job = self.job.take();
        let failed_recording = job.as_ref().map(|(job, _)| job.recording.clone());
        let progress = job
            .as_ref()
            .map(|(job, _)| job.progress.words())
            .unwrap_or_default();
        if let Some(path) = &failed_recording {
            let words = match &result {
                Err(error) => Some(format!(
                    "{}: {progress}. {error}",
                    if error == processing::CANCELLED {
                        "Processing cancelled"
                    } else {
                        "Failed"
                    }
                )),
                _ => None,
            };
            let state = Owned::RecordingState { recording: path };
            if let Some(words) = words {
                owned::write(state, words.as_bytes()).ok();
            } else {
                owned::remove(state).ok();
            }
        }
        let label = self
            .notes
            .iter()
            .find(|note| note.id == session)
            .map_or_else(|| "this session".to_owned(), Note::label);
        match result {
            Ok(None) => {
                self.processed_session = Some(session);
                self.processed_recording = failed_recording.clone();
                self.job_done = true;
                self.job_warned = false;
                self.say_arrived(
                    Tone::Success,
                    format!(
                        "“{label}” is processed. Read the result, and add the events you want to the Timeline."
                    ),
                    Some(session),
                );
            }
            Ok(Some(warning)) => {
                self.processed_session = Some(session);
                self.processed_recording = failed_recording.clone();
                self.job_done = true;
                self.job_warned = true;
                // The recording's row has the words, for as long as the result stands.
                let _ = warning;
                self.end_notice();
            }
            Err(error) if error == processing::CANCELLED => {
                self.end_notice();
                self.raise(Alert {
                    session,
                    stopped: None,
                    retry: failed_recording
                        .map(|path| Retry::new(path, self.added_to_name(Some(session)))),
                    said: None,
                    kind: AlertKind::Cancelled,
                    words: format!("Processing cancelled. {}", processing::CONTINUE_ADVICE),
                });
            }
            Err(error) => {
                self.end_notice();
                self.raise(Alert {
                    session,
                    stopped: None,
                    retry: failed_recording
                        .map(|path| Retry::new(path, self.added_to_name(Some(session)))),
                    said: None,
                    kind: AlertKind::Failed,
                    words: format!("Processing “{label}” failed. What is done is kept. {error}"),
                });
            }
        }
        if self.selected == Some(session) {
            self.refresh_recordings();
        }
    }

    fn open_campaign(&mut self, active: Option<&Campaign>) {
        self.flush();
        self.draft_editor = Default::default();
        // A live recording blocks a campaign switch, so none is lost here.
        self.draft = None;
        self.template_draft = None;
        self.end_dropped();
        self.overwrites.clear();
        self.selected = None;
        self.before_panel = None;
        self.template = None;
        self.gv_cancel_new_template();
        self.reading = None;
        self.form = None;
        // The page's notices and link updates are the old campaign's, of every session folder it
        // had (review A item 3): the switch ends them all, not only the open folder's.
        self.notices = design::Results::new();
        self.deletion_folder = None;
        self.link_updates = design::Results::new();
        self.note_changes.clear();
        self.scenes = plan::Scenes::default();
        self.scene_drafts = plan::SceneDrafts::default();
        self.open_planned.clear();
        self.parked_forms_mut().clear();
        self.other_template = None;
        self.rewards = plan::Rewards::default();
        // Their marks are the old campaign's: they end with its results (review of PR 629, P2).
        self.deleted_run = Default::default();
        // Row 123: a journey's acts, results and plan line are the campaign's: the change ends
        // them here, as it happens.
        self.travel = plan::Travel::default();
        self.threads = threads::State::default();
        // A saved recording's result is its campaign's: the change ends it, not only hides it.
        self.saved = design::Results::new();
        self.saved_at = None;
        self.campaign = active.cloned();
        self.initial_panel = PanelState::Auto;
        self.folder_error = None;
        match active {
            Some(campaign) => {
                self.folder_text =
                    folder_setting(campaign).unwrap_or_else(|_| DEFAULT_FOLDER.to_owned());
                self.saved_folder_text.clone_from(&self.folder_text);
                match super::open_folder_typed(campaign) {
                    Ok(folder) => self.folder = Some(folder),
                    Err(fault) => {
                        self.folder = None;
                        self.folder_error = Some(fault);
                    }
                }
            }
            None => self.folder = None,
        }
        self.refresh();
        self.today();
        self.target(self.after_play());
        self.alerts.clear();
        self.processed_session = None;
        self.processed_recording = None;
        self.job_done = false;
        self.job_warned = false;
        // A folder move's result stays its campaign's (`folder_moves`): this campaign's scope
        // hides it, and coming back shows it again. The page's notice does not: the change
        // ends it (`notices` above), and coming back does not bring it back.
        self.select(self.current().or(self.notes.first().map(|note| note.id)));
    }

    /// A count that changes when a listing of the folder finds other notes (an id, a file or a
    /// label): what `links` says changes only with it, but for the mentions.
    pub fn notes_revision(&self) -> u64 {
        self.notes_revision
    }

    /// Which sessions plan each fight, with its revision (Encounters' `Story`).
    pub fn planned(
        &self,
    ) -> &crate::design::memo::Revised<splat_session_records::encounters::PlannedIn> {
        self.folder_read.planned()
    }

    /// The Timeline’s Add to choice, including No session.
    pub fn chosen_session(&self) -> Option<Option<Uuid>> {
        match self.events_to {
            EventTarget::Chosen(session) => Some(session),
            _ => None,
        }
    }

    fn destination(&self) -> Option<Option<Uuid>> {
        match self.events_to {
            EventTarget::Interrupted(_) | EventTarget::Unassigned => Some(None),
            EventTarget::Playing(id) => Some(Some(id)),
            _ => self.chosen_session(),
        }
    }

    /// The end event of the folder's listing (`FolderScan`): the next draw lists the folder again.
    fn end_folder_listing(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        FOLDER_SCAN_ENDS.with(|ends| ends.set(ends.get() + 1));
        self.folder_scan = None;
    }

    /// The book's session links, the one owner of them: made again only when the notes changed
    /// (a new book takes the old one's links, `Book::open`; a book made afresh has none).
    fn link_book(&mut self, book: &mut Book) {
        if self.links_of == Some(self.notes.revision())
            && (book.session_links.is_empty() == self.notes.is_empty())
        {
            return;
        }
        self.links_of = Some(self.notes.revision());
        book.session_links = self
            .notes
            .iter()
            .map(|note| (note.id, note.link()))
            .collect();
    }

    pub fn refresh(&mut self) {
        // The disk event of the folder's listing and of a move's result: the next draw lists
        // the folder again, and a result whose folder is gone ends.
        self.end_folder_listing();
        self.folder_moves.disk_changed(|moved| {
            moved.to.metadata().map_or_else(
                |error| error.kind() != std::io::ErrorKind::NotFound,
                |meta| meta.is_dir(),
            )
        });
        self.separate
            .sweep_files(&design::results::FileEvent::Reload);
        self.deleted_templates
            .sweep_files(&design::results::FileEvent::Reload);
        let Some(folder) = &self.folder else {
            if !self.notes.is_empty() {
                self.notes_revision += 1;
                self.notes.revise(|notes| {
                    notes.clear();
                    crate::design::memo::Changed::Yes
                });
            }
            self.today_note = None;
            self.unreadable.clear();
            self.templates.clear();
            self.timeline_links = None;
            self.folder_read = super::folder_read::SessionFolder::default();
            return;
        };
        if !folder.is_dir() {
            self.folder_error = Some(FolderFault::Missing(folder.clone()));
            // No session plans a fight while the folder is gone: no Ready row keeps old words.
            self.folder_read.forget_plans();
            return;
        }
        self.folder_error = None;
        let folder = folder.clone();
        // The folder as last read (`SessionFolder`): a scan reads only the files whose stamp
        // changed, so a quiet scan reads none and leaves the list, its revision and the names
        // as they are. Its first scan of a folder always takes the list.
        if self.folder_read.scan(&folder, std::time::SystemTime::now()) {
            self.take_folder_read();
        }
        // The note previews and the Last time recap follow the folder at every scan: a
        // note's words can change outside Splat with its row the same.
        self.last_time = None;
        self.carries.scanned();
        if let Err(error) = self.folder_read.remember() {
            self.folder_error = Some(FolderFault::NotSaved(error));
        }
        self.templates = list_templates(&folder);
    }

    /// Take the list and the unreadable names from the folder as last read (`folder_read`),
    /// after it changed.
    fn take_folder_read(&mut self) {
        self.timeline_links = None;
        let folder = self.folder.as_ref();
        self.discarded_forms.retain(|owner, results| {
            Some(&owner.root) != folder
                || results.get(owner).is_some_and(|shown| {
                    let discard = shown.value();
                    discard.form.editing.as_ref().is_none_or(|note| {
                        match self.folder_read.note_print(&note.path) {
                            Some(print) if discard.source.is_some() => {
                                Some(print) == discard.source
                            }
                            _ => discard.check_source().unwrap_or(true),
                        }
                    })
                })
        });
        let notes = self.folder_read.notes().to_vec();
        let today = self.today();
        self.today_note = notes
            .iter()
            .find(|note| note.date == today)
            .map(|note| note.id);
        // A new, renamed or removed note: the campaign's content holds session notes too,
        // so Lookup and the note's links find it. A new number or title too: Lookup and World
        // name a session by its label (round 28 FC8).
        let place = |notes: &[Note]| -> Vec<(Uuid, PathBuf, String)> {
            notes
                .iter()
                .map(|note| (note.id, note.path.clone(), note.label()))
                .collect()
        };
        let changed = place(&notes) != place(&self.notes);
        self.wants_index_refresh |= changed;
        if changed {
            // Row 123: a plan line's owners are checked again only now.
            self.notes_revision += 1;
        }
        // The same notes again keep their revision.
        self.notes.revise(|kept| {
            if *kept == notes {
                return crate::design::memo::Changed::No;
            }
            *kept = notes;
            crate::design::memo::Changed::Yes
        });
        self.unreadable = self.folder_read.unreadable().to_vec();
        // A sync gap must not hand live work to another note. The play bar
        // keeps the session identity until the file returns or the DM ends play.
        if let Some(Some(id)) = self.next_event
            && self.gv_note_of(id).is_none()
        {
            self.next_event = Some(None);
        }
    }

    /// A changed list can change link targets across the campaign. Otherwise only the files
    /// with new bytes need to update Lookup's mentions and Recent play.
    pub fn take_index_change(&mut self) -> crate::lookup::Changed {
        use crate::lookup::Changed;
        let files = self.folder_read.take_changed_notes();
        if std::mem::take(&mut self.wants_index_refresh) {
            return Changed::Everything;
        }
        let mut changed = Changed::Nothing;
        if let Some(campaign) = &self.campaign {
            for file in files {
                let path = crate::world::indexed_path(&campaign.path, &file);
                changed.add(Changed::note(campaign.id, &path));
            }
        }
        changed
    }

    /// Splat's own save of the open note, by whichever act or timer made it: the folder's read
    /// follows it in this frame (`read_file_again`), not at the next scan, so the list, the
    /// links and the plans hold the saved words, and the next scan finds that file as it read it.
    /// One count compared a frame; no read of the disk while no write was made.
    fn follow_own_write(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };
        let writes = draft.writes();
        if self
            .followed_write
            .as_ref()
            .is_some_and(|(path, followed)| *path == draft.path && *followed == writes)
        {
            return;
        }
        let path = draft.path.clone();
        self.followed_write = Some((path.clone(), writes));
        if writes > 0 {
            self.separate
                .sweep_files(&design::results::FileEvent::Written(
                    [path.as_path()].into(),
                ));
            self.read_file_again(&path);
        }
    }

    /// Read the file at `path` again now, after Splat wrote it, so its row and links follow the
    /// write before the next scan.
    fn read_file_again(&mut self, path: &Path) {
        self.read_files_again([path]);
    }

    fn read_files_again<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        if self
            .folder_read
            .read_again(paths, std::time::SystemTime::now())
        {
            self.take_folder_read();
        }
    }

    /// The Timeline event ids the note `id` links to: the open draft's words for its own note,
    /// else its file as last read (`SessionFolder::mentions_of`). The one source of a note's
    /// links; the draft's ends when it closes or reloads.
    fn mentions_of(&self, id: Uuid) -> &[String] {
        match &self.draft {
            Some(draft) if self.selected == Some(id) => draft.body.mentions(),
            _ => self.folder_read.mentions_of(id),
        }
    }

    fn refresh_recordings(&mut self) {
        (self.recordings, self.recordings_error) = match (&self.folder, self.selected) {
            (Some(folder), Some(session)) => super::read_recordings(folder, session),
            _ => Default::default(),
        };
        // The live row has the private file's identity and the proposed recording's name.
        if let Some(live) = &self.live
            && let Some(row) = self
                .recordings
                .iter_mut()
                .find(|row| row.path == live.recorder.path())
        {
            let destination = live.recorder.destination();
            row.name = destination
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            row.title = recording_title(destination);
            self.recordings.sort_by(|a, b| b.name.cmp(&a.name));
        }
        self.check_saved_recordings();
    }

    // Changing tools can dismiss the footer before the rail's word expires.
    // Both still end with their own WAV, whichever session is open.
    fn check_saved_recordings(&mut self) {
        let gone = |path: &Path| matches!(path.try_exists(), Ok(false));
        self.saved.disk_changed(|saved| !gone(&saved.path));
        if self
            .saved_at
            .as_ref()
            .is_some_and(|(_, path, _)| gone(path))
        {
            self.saved_at = None;
        }
    }

    /// Save what can be saved. Called on the way to anything that can lose a draft.
    /// Make now the saves the autosave timer would make (`Draft::autosaves`), without its
    /// wait: a test's capture shows what the DM sees once the timer has run. A failed write is
    /// left for the DM's retry.
    pub fn save_pending(&mut self) {
        for draft in [&mut self.draft, &mut self.template_draft]
            .into_iter()
            .flatten()
        {
            if draft.autosaves() {
                draft.save();
            }
        }
    }

    pub fn flush(&mut self) {
        for draft in [&mut self.draft, &mut self.template_draft]
            .into_iter()
            .flatten()
        {
            draft.save();
        }
        self.follow_own_write();
    }

    pub fn folder_missing(&self) -> bool {
        matches!(self.folder_error, Some(FolderFault::Missing(_)))
            || self.folder.as_ref().is_some_and(|folder| !folder.is_dir())
    }

    /// The group editor inside the draft: where the rail's `Group draft` link
    /// takes a group that the plan owns (FF2), so that its Save still links it there.
    pub fn show_group_plan(&mut self) {
        if let Some(session) = self.group_session {
            self.open(session);
            if self.selected == self.group_session && !self.gv_locked() {
                self.agenda = Agenda::Open;
            }
        }
    }

    /// Whether a view holds a composition in the open note now (`gv_composing`): until it ends,
    /// no change that the DM did not make here replaces the note's draft (the session played
    /// changed, the note's file moved), so the composed letters land in this note, where they
    /// were composed, and are saved with it.
    pub(super) fn draft_held(&self) -> bool {
        self.composing_view.is_some()
            && self.composing_view == self.selected
            && self.draft.is_some()
    }

    pub fn select(&mut self, session: Option<Uuid>) {
        self.before_panel = None;
        self.flush();
        // Words that could not be saved stay on screen, with the choice of what to do.
        if self.draft.as_ref().is_some_and(Draft::needs_attention) {
            self.gv_cancel_note_jump();
            return;
        }
        // Already open, so there is nothing to read again.
        if session == self.selected && self.draft.is_some() {
            return;
        }
        // Undo and note links can switch drafts while inline details are open.
        // Keep those fields with their owner, just as when leaving via the list.
        if self.gv_editing_details() && self.selected != session {
            self.leave_form();
        }
        // The draft that closes leaves its note's links to its file, saved just now.
        if let Some(path) = self.draft.as_ref().map(|draft| draft.path.clone()) {
            self.read_file_again(&path);
        }
        // The panel is for the session being played. It must not follow the page to an
        // older note, or the next words typed at the table go there.
        if self.notes_open && session != self.current() {
            self.notes_open = false;
        }
        // Only the view changes. The note keeps its last act and Undo.
        if self.selected != session {
            self.scene_drafts.select(session);
            self.scenes = plan::Scenes::default();
        }
        // The draft that was open may have saved the played note: it is read again.
        self.played_plan = None;
        self.tonight_links = None;
        if let (Some(id), Some(draft)) = (self.selected, self.draft.take()) {
            self.rewards.park(id, draft);
        }
        self.selected = session;
        self.gv_cancel_note_jump();
        self.draft = session
            .and_then(|id| self.notes.iter().find(|note| note.id == id))
            .and_then(|note| self.rewards.open(note).ok())
            .map(|draft| draft.in_campaign(self.campaign_root().as_deref()));
        self.reading = None;
        self.open_event = None;
        self.fight = None;
        if self.notice().is_some_and(|notice| notice.session.is_none()) {
            self.end_notice();
        }
        self.consent = Consent::Closed;
        self.confirm_again = None;
        self.refresh_recordings();
    }

    /// Where new events and runs go: the newest session, unless the DM chose. Reading an
    /// older note does not change it, or tonight's run would file under last week.
    pub fn current(&self) -> Option<Uuid> {
        if let Some(choice) = self.destination() {
            let id = choice?;
            let present = self.ids.get(self.notes.revision()).map_or_else(
                || self.notes.iter().any(|note| note.id == id),
                |places| places.contains_key(&id),
            );
            // A live owner missing during sync must not hand play to another note.
            if present || self.play_lock().is_some() || self.explicit_play().is_some() {
                return present.then_some(id);
            }
        }
        self.latest_destination()
    }

    fn latest_destination(&self) -> Option<Uuid> {
        let id = self
            .today_note
            .or_else(|| self.notes.first().map(|note| note.id))?;
        // An interrupted game is an offer, including when its date is today.
        (!self.resume_offer().is_some_and(|place| place.session == id)).then_some(id)
    }

    /// A link to the note of the session being played, as a world entry's Log writes it. So
    /// what the DM changes between sessions, with no fight or recording, is not put on the
    /// last session.
    pub fn current_link(&mut self) -> Option<String> {
        let Played::Session(played) = self.played_session() else {
            return None;
        };
        self.link_to(played)
    }

    /// The link to a session's note, `[[Session 1]]`, as a Log line's stamp names it.
    pub(super) fn link_to(&mut self, session: Uuid) -> Option<String> {
        self.gv_note_of(session).map(|note| log_link(&note.link()))
    }

    /// Resolve only the sessions that the readers need, using the shared index of note IDs.
    pub fn relink_log_sessions(&mut self, readers: [&mut crate::world::Reader; 2]) {
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        for reader in readers {
            reader.relink_log_sessions(campaign, self.notes_revision, |id| self.link_to(id));
        }
    }

    /// The live owner is shared by combat, quick notes, the party bar, World and rests.
    /// A date suggests a note. Only Play, combat or recording starts play.
    pub fn played_session(&mut self) -> Played {
        self.played_now().0
    }

    /// The session being played and the dated words, from the kept answer while its inputs
    /// stand.
    fn played_now(&mut self) -> (Played, Option<String>) {
        let inputs = PlayedInputs {
            notes: self.notes.revision(),
            events_to: self.events_to,
            run_open: self.run_open,
        };
        if let Some((seen, played, dated)) = &self.played
            && *seen == inputs
        {
            return (*played, dated.clone());
        }
        #[cfg(any(test, feature = "test-support"))]
        PLAYED_WORK.with(|work| work.set(work.get() + 1));
        let today = self.today();
        let current = self.current();
        let note = current.and_then(|current| self.notes.iter().find(|note| note.id == current));
        let dated = note
            .and_then(|note| self.dated_before_today(note, &today))
            .map(|words| words.as_str().to_owned());
        let played = match self.events_to {
            EventTarget::Playing(_) => current.map_or(Played::NoNote, Played::Session),
            EventTarget::Unassigned | EventTarget::Interrupted(_) if self.run_open => {
                Played::NoNote
            }
            _ => Played::No,
        };
        self.played = Some((inputs, played, dated.clone()));
        (played, dated)
    }

    /// Today, as of when the app started. A game that passes midnight is still tonight.
    fn today(&mut self) -> String {
        self.today
            .get_or_insert_with(crate::hermetic::today)
            .clone()
    }

    /// The party bar shows if the DM said so or play has started.
    pub fn party_bar_shows(&mut self) -> bool {
        if let Some(chosen) = self.party_bar {
            return chosen;
        }
        self.played_session() != Played::No
    }

    /// A session is open in the pane: the selected note is in the folder's list.
    fn session_open(&self) -> bool {
        self.gv_selected_note().is_some()
    }

    fn notebook(&self) -> Option<&Notebook> {
        self.notebooks.get(&self.campaign.as_ref()?.id)
    }

    fn panel_state(&self) -> PanelState {
        match self.notebook().map(|book| book.panel) {
            None | Some(PanelState::Auto) => self.initial_panel,
            Some(panel) => panel,
        }
    }

    fn set_panel(&mut self, panel: PanelState) {
        if let Some(campaign) = &self.campaign {
            self.notebooks.entry(campaign.id).or_default().panel = panel;
        } else {
            self.initial_panel = panel;
        }
    }

    fn panel_choice(&self) -> Panel {
        let choice = match self.panel_state() {
            PanelState::Auto => Panel::Compare,
            PanelState::Open(panel) | PanelState::Closed(panel) => panel,
        };
        if choice == Panel::Compare && self.notes.len() < 2 {
            Panel::Outline
        } else {
            choice
        }
    }

    /// Opening Lookup or narrowing the window must never close a panel in use.
    pub fn gv_init_panel(&mut self, compare: bool) {
        if self.panel_state() == PanelState::Auto && self.notes.len() > 1 {
            self.initial_panel = if compare {
                PanelState::Open(Panel::Compare)
            } else {
                PanelState::Closed(Panel::Compare)
            };
        }
    }

    /// Without a selection the list takes over, without changing the DM's choice.
    pub fn gv_left_panel(&self) -> (Panel, bool) {
        if !self.session_open() {
            return (Panel::List, true);
        }
        (
            self.panel_choice(),
            matches!(self.panel_state(), PanelState::Open(_)),
        )
    }

    /// Only a change of tool ends the previous tool's messages. Closing and
    /// reopening the panel leaves the result available.
    pub fn gv_choose_panel(&mut self, panel: Panel) {
        let previous = self.panel_choice();
        if previous != panel {
            if previous == Panel::Recordings || panel == Panel::Recordings {
                self.clear_notice();
            }
            self.clear_success();
        }
        self.set_panel(PanelState::Open(panel));
    }

    pub fn agenda_open(&self) -> bool {
        self.agenda != Agenda::Closed && (self.panel_available() || self.gv_editing_details())
    }

    pub fn toggle_agenda(&mut self) {
        self.agenda = match self.agenda {
            Agenda::Closed => Agenda::FocusAdd,
            Agenda::FocusAdd | Agenda::Open => Agenda::Closed,
        };
    }

    pub fn gv_hide_panel(&mut self) {
        self.set_panel(PanelState::Closed(self.panel_choice()));
    }

    pub fn gv_toggle_panel(&mut self) {
        let (panel, open) = self.gv_left_panel();
        if open {
            self.gv_hide_panel();
        } else {
            self.gv_choose_panel(panel);
        }
    }

    pub fn list_open(&self) -> bool {
        self.panel_state() == PanelState::Open(Panel::List)
    }

    pub fn panel_available(&self) -> bool {
        self.list_toggle_key()
    }

    /// A failed save still shows its mark in the list. The rows cannot switch
    /// notes until the draft is safe.
    pub fn list_toggle_key(&self) -> bool {
        self.view == View::Notes
            && !self.gv_form_open()
            && self.session_open()
            && self.folder.is_some()
            && !self.folder_missing()
    }

    pub fn toggle_list(&mut self) {
        if self.list_open() {
            self.gv_hide_panel();
        } else {
            self.gv_choose_panel(Panel::List);
        }
    }

    /// Explicit play confirms the destination without changing the saved date.
    fn dated_before_today(&self, note: &Note, today: &str) -> Option<Sentence> {
        (self.explicit_play() != Some(note.id) && note.date.as_str() < today).then(|| {
            crate::sentence!(
                "This session is dated {}. Play it tonight, or start a new one.",
                note.date
            )
        })
    }

    /// The words if new events go to a session that looks like an old one.
    pub fn current_dated(&mut self) -> Option<String> {
        self.played_now().1
    }

    pub fn play_current(&mut self) {
        let current = self.current();
        if current != self.selected {
            self.select(current);
        }
        if current == self.selected {
            self.gv_play_this_one();
        }
    }

    /// From anywhere: to the form for a new session.
    fn start_new_session(&mut self) {
        self.view = View::Notes;
        self.gv_open_form();
        self.wants_sessions_page = true;
    }

    /// Play in place. Keep the draft, date, and any open recording consent step.
    pub fn gv_play_this_one(&mut self) {
        if let Some(id) = self.selected
            && self.gv_list_playing() == Some(id)
        {
            self.gv_start_play(id);
        }
    }

    /// Only repeat the open session's identity when both numbers are the
    /// same. In that case the filenames distinguish even two equal titles.
    fn not_being_played(&mut self) -> Option<Sentence> {
        let selected = self.selected?;
        let current = self.gv_list_playing();
        if current == Some(selected) {
            return None;
        }
        let note = self.gv_note_of(selected)?.clone();
        let Some(played) = current.and_then(|id| self.gv_note_of(id)) else {
            return Some(crate::sentence!("Events from play have no session."));
        };
        let (open, destination) = session_warning_names(&note, played);
        Some(if note.number == played.number {
            crate::sentence!(
                "You are editing {}. Events from play go to {}.",
                open,
                destination
            )
        } else {
            crate::sentence!("Events from play go to {}.", destination)
        })
    }

    /// `not_being_played`, or, while a group is being assembled in another session, where.
    fn not_being_played_words(&mut self, note: &Note, plan: &Plan<'_>) -> Option<Sentence> {
        let words = self.not_being_played()?;
        if plan.group_open
            && let Some(group) = self.group_session.and_then(|id| self.gv_note_of(id))
        {
            let (open, group) = session_warning_names(note, group);
            return Some(crate::sentence!(
                "You are preparing {}. A group is being assembled in {}.",
                open,
                group
            ));
        }
        (self.explicit_play().is_some() || self.run_open || self.recording()).then_some(words)
    }

    /// A fight can be open even when its event has no session.
    pub fn play_lock(&self) -> Option<&'static str> {
        match (self.run_open, self.recording()) {
            (false, false) => None,
            (true, false) => Some("Pause or close the fight first."),
            (false, true) => Some("Stop recording first."),
            (true, true) => Some("Pause or close the fight and stop recording first."),
        }
    }

    /// A historical entry changes only the Timeline picker. It cannot change play.
    pub fn send_next_event_to(&mut self, session: Option<Uuid>) {
        self.next_event = Some(session);
    }

    pub fn timeline_destination(&mut self) -> Option<Uuid> {
        self.next_event.unwrap_or_else(|| self.gv_list_playing())
    }

    /// A manual destination belongs to one visit to Timeline.
    pub fn follow_play_for_events(&mut self) {
        self.next_event = None;
    }

    /// Each listed note's id, file (from the session folder, so two notes of one name in two
    /// folders differ) and label, in the list's order: what the Timeline's session pickers offer
    /// (`timeline::choices::sessions`), read once for each `notes_revision`.
    pub fn note_choices(&self) -> Vec<(Uuid, &std::path::Path, String)> {
        let folder = self.folder.as_deref();
        self.notes
            .iter()
            .map(|note| {
                let file = folder
                    .and_then(|folder| note.path.strip_prefix(folder).ok())
                    .unwrap_or(note.path.as_path());
                (note.id, file, note.label())
            })
            .collect()
    }

    pub fn links(&self) -> Vec<SessionLink> {
        self.notes
            .iter()
            .map(|note| SessionLink {
                id: note.id,
                label: note.label(),
                mentions: self.mentions_of(note.id).to_vec(),
            })
            .collect()
    }

    /// The Timeline form and footer use this one index. An unchanged draw does
    /// not open files, scan sessions or copy the Timeline.
    fn timeline_links(&mut self, event: &str) -> Option<&Mentioned> {
        let draft = self
            .selected
            .zip(self.draft.as_ref().map(|d| d.body.revision()));
        if self
            .timeline_links
            .as_ref()
            .is_none_or(|links| links.draft != draft)
        {
            let mut events = std::collections::HashMap::<String, Mentioned>::new();
            for note in self.notes.iter() {
                for id in self.mentions_of(note.id) {
                    events
                        .entry(id.clone())
                        .or_default()
                        .notes
                        .push((note.id, note.label()));
                }
                let edited;
                let labels = if let Some(active) = self
                    .draft
                    .as_ref()
                    .filter(|_| self.selected == Some(note.id))
                {
                    edited = super::folder_read::timeline_labels(&active.body);
                    &edited[..]
                } else {
                    self.folder_read.labels_of(note.id)
                };
                for (id, label) in labels {
                    let counts = &mut events.entry(id.clone()).or_default().counts;
                    *counts.entry(label.clone()).or_default() += 1;
                }
            }
            self.timeline_links = Some(TimelineLinks { draft, events });
        }
        self.timeline_links.as_ref()?.events.get(event)
    }

    pub fn mentioning(&mut self, event: &str) -> &[(Uuid, String)] {
        self.timeline_links(event)
            .map_or(&[], |links| links.notes.as_slice())
    }

    /// The offer's words only. A press reads the current drafts and checks
    /// their files again before it can write anything (`event_link_offer`).
    pub fn shown_link_offer(&mut self, book: &Book, event: &str) -> Option<LinkOffer<()>> {
        let renamed = book.renamed_links.get(event)?;
        let at = book.position(event)?;
        let title = timeline::reference_label(&book.events()[at], book.shape().days()[at]);
        let links = self.timeline_links(event)?;
        let mut count = 0;
        let mut old = Vec::new();
        for label in renamed {
            if label != &title
                && let Some(n) = links.counts.get(label)
            {
                count += *n;
                old.push(label.clone());
            }
        }
        (count > 0).then_some(LinkOffer {
            event: event.to_owned(),
            changes: (),
            title,
            old,
            count,
        })
    }

    /// The session whose note the page shows, for the window's Back and Forward (`places`).
    pub fn selected(&self) -> Option<Uuid> {
        self.selected
    }

    pub fn open(&mut self, session: Uuid) {
        self.view = View::Notes;
        self.leave_form();
        self.select(Some(session));
    }

    pub fn open_live_recording(&mut self) {
        let target = self
            .live
            .as_ref()
            .map(|live| (live.session, Some(live.recorder.path().to_owned())))
            .or_else(|| {
                self.job
                    .as_ref()
                    .map(|(job, session)| (*session, Some(job.recording.clone())))
            })
            .or_else(|| {
                self.alerts
                    .last()
                    .map(|alert| (alert.session, alert.path().map(Path::to_owned)))
            })
            .or_else(|| {
                self.processed_session
                    .map(|session| (session, self.processed_recording.clone()))
            })
            .or_else(|| {
                self.saved_at
                    .as_ref()
                    .map(|(session, path, _)| (*session, Some(path.clone())))
            })
            .or_else(|| self.notice_session().map(|session| (session, None)));
        if let Some((session, path)) = target {
            self.open_recording(session, path);
        }
    }

    fn open_recording(&mut self, session: Uuid, path: Option<PathBuf>) {
        self.open(session);
        if self.selected == Some(session) {
            self.reading = None;
            self.set_panel(PanelState::Open(Panel::Recordings));
            self.reveal_recording = path;
        }
    }

    /// The name of `session` as an Add result says it (`Session 2`): a rest the DM screen adds
    /// names it with the plan's words.
    pub fn added_to_name(&self, session: Option<Uuid>) -> Option<String> {
        Self::session_name(&self.notes, session)
    }

    /// The session an Add result names (`Session 2`), from the session's own note.
    fn session_name(notes: &[Note], session: Option<Uuid>) -> Option<String> {
        notes
            .iter()
            .find(|note| Some(note.id) == session)
            .map(|note| format!("Session {}", note.number))
    }

    /// Only this explicit action changes a note after an event rename.
    /// Round 26: a rename's link offer as words, its action's name and the changes it would
    /// write, for the Timeline's message footer. It reads the notes once, when it is asked.
    pub fn event_link_offer(&self, book: &Book, event: &str) -> Option<LinkOffer> {
        let renamed = book.renamed_links.get(event)?;
        let at = book.position(event)?;
        let current = &book.events()[at];
        let mut changes = Vec::new();
        let mut count = 0;
        // The old names that the notes' links say: a title typed letter by letter passes many
        // names, and the offer names only those a link holds.
        let mut said = std::collections::BTreeSet::new();
        for note in self.notes.iter() {
            let draft =
                if let Some(draft) = self.draft.as_ref().filter(|draft| draft.path == note.path) {
                    draft.clone()
                } else if let Ok(draft) = Draft::open(&note.path, note.id) {
                    draft.in_campaign(self.campaign_root().as_deref())
                } else {
                    continue;
                };
            let (body, found) = links_for_event(&draft.body, book, Some(event));
            if found > 0 {
                count += found;
                timeline::each_reference(&draft.body, |_, _, id, label| {
                    if id == event
                        && let Some(label) = label
                    {
                        said.insert(label.to_owned());
                    }
                });
                changes.push((draft, body));
            }
        }
        // Issue #569: the result and a refused Undo name the links' own words (the reference
        // label, never blank), not the event's title, which a rename can leave blank.
        let day = book.shape().days()[at];
        (count > 0).then(|| LinkOffer {
            event: event.to_owned(),
            changes,
            title: timeline::reference_label(current, day),
            old: renamed
                .iter()
                .filter(|old| said.contains(*old))
                .cloned()
                .collect(),
            count,
        })
    }

    /// The DM took the link offer: write the notes, and keep what Undo needs.
    pub fn accept_event_link_offer(&mut self, offer: LinkOffer) {
        self.update_event_link_notes(&offer.event, offer.changes, offer.title);
    }

    fn linked_event(&self, event: &str) -> kept::LinkedEvent {
        kept::LinkedEvent {
            page: self.page(),
            event: event.to_owned(),
        }
    }

    /// `Undo link update`, pressed on the result its ticket names. The result stays, with its
    /// Undo, while some notes keep the new links; it then opens with the typed refusal of the
    /// first note Undo left as it was (M7, lane N0): what was not put back, where, why, and the
    /// next step.
    pub fn undo_event_link_update(&mut self, ticket: design::results::Ticket) {
        self.undo_link_update(&ticket);
    }

    /// `undo_event_link_update`, and the typed refusal it kept on the result, if any.
    fn undo_link_update(&mut self, ticket: &design::results::Ticket) -> Option<LinkUndoRefused> {
        let page = self.page();
        if self.link_updates.get_by(ticket).is_none_or(|shown| {
            shown.value().owner.page != page || shown.value().writes().is_none()
        }) {
            return None;
        }
        let mut updates = std::mem::take(&mut self.link_updates);
        let mut left = None;
        updates
            .undo_or_refuse_kept(ticket, |update| {
                let Some(writes) = update.writes() else {
                    return Ok(());
                };
                match self.undo_event_link_notes(writes) {
                    None => Ok(()),
                    Some((refused, remaining)) => {
                        let refusal = refused.clone().refusal(&update.title);
                        left = Some((refused, remaining));
                        Err(refusal)
                    }
                }
            })
            .ok();
        let refused = left.map(|(refused, writes)| {
            // The notes it left keep their Undo for a retry.
            updates
                .revise_by(ticket, |update| {
                    update.state = kept::LinkState::Written {
                        writes,
                        partial: None,
                    };
                })
                .ok();
            refused
        });
        self.link_updates = updates;
        refused
    }

    fn shown_link_update(
        &self,
        event: &str,
    ) -> Option<design::results::Shown<'_, kept::LinkUpdate>> {
        let root = self.page().root;
        let positions = self
            .link_positions
            .get(self.link_updates.revision(), root.clone(), || {
                self.link_updates
                    .positions(&root)
                    .map(|(at, shown)| (shown.value().owner.event.clone(), at))
                    .collect()
            });
        self.link_updates.at_position(*positions.get(event)?)
    }

    /// The link update's result with its Undo, from its store, for a pane's typed footer.
    pub fn event_link_line<'f, A: 'static>(
        &self,
        event: &str,
        frame: &'f PaneFrame,
        undo: A,
    ) -> Option<design::outcome::KeptLine<'f, A>> {
        let shown = self.shown_link_update(event)?;
        shown.value().writes()?;
        Some(shown.outcome(frame, |update| {
            Said::new(crate::sentence!("Links now say “{}”.", update.title))
                .undo(crate::library::LINK_UPDATE_UNDO.pressed_as(undo))
                .into()
        }))
    }

    /// Why the last link update did not finish.
    pub fn event_link_problem(&self, event: &str) -> Option<&str> {
        self.shown_link_update(event)?.value().problem()
    }

    /// A blocked update also belongs to the event whose links the DM chose.
    fn update_event_link_notes(
        &mut self,
        event: &str,
        changes: Vec<(Draft, String)>,
        title: String,
    ) {
        let Some(state) = self.write_event_links(changes) else {
            return;
        };
        self.link_updates.record(kept::LinkUpdate {
            owner: self.linked_event(event),
            title,
            state,
        });
    }

    /// Write the notes of a link update, and say what it did (`None`: there was nothing to
    /// write).
    fn write_event_links(&mut self, changes: Vec<(Draft, String)>) -> Option<kept::LinkState> {
        // Every target is checked before the first write: its draft, the open draft of the same
        // note (its owner here), and its file on disk. One blocked target writes nothing.
        let blocked = changes.iter().find(|(before, _)| {
            before.needs_attention()
                || self
                    .draft
                    .as_ref()
                    .is_some_and(|open| open.path == before.path && open.needs_attention())
                || !before.file_unchanged()
        });
        if let Some((before, _)) = blocked {
            return Some(kept::LinkState::Blocked(format!(
                "No links changed. {} changed or needs a choice first; resolve it and try again.",
                before
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            )));
        }
        // Each note is written by its own save, which checks the file once more right before
        // writing. A failure part way is not rolled back: the result names every note already
        // written, with the error, and Undo puts back exactly those.
        let mut written = Vec::new();
        let mut failed = None;
        for (before, body) in changes {
            let mut next = before.clone();
            // An act with its own result line and Undo, written as that act: the text history
            // ends here, and so does the note's rewards record (`Draft::write_act`).
            // The DM's unsaved words are saved first; a failed save stops the update here.
            let (act, saved) = match next.write_act(body) {
                Ok(written) => written,
                Err(reason) => {
                    let name = next
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let why = if reason.is_empty() {
                        "It changed on disk.".to_owned()
                    } else {
                        reason
                    };
                    failed = Some(format!("{name} was not written. {why}"));
                    break;
                }
            };
            if self
                .draft
                .as_ref()
                .is_some_and(|draft| draft.path == next.path)
            {
                // The act wrote a copy of the open note, which takes its place.
                self.draft = Some(next.clone());
            }
            let bytes = saved.written().to_owned();
            written.push(LinkWrite {
                id: super::note_identity(&next.path, &bytes),
                before,
                act,
                saved,
                bytes,
            });
            #[cfg(any(test, feature = "test-support"))]
            AFTER_LINK_WRITE.with(|hook| {
                if let Some(hook) = hook.borrow_mut().as_mut() {
                    hook(&next.path);
                }
            });
        }
        self.last_time = None;
        let partial = match failed {
            None => None,
            Some(failed) if written.is_empty() => {
                return Some(kept::LinkState::Blocked(format!(
                    "No links changed. {failed}"
                )));
            }
            Some(failed) => {
                let names: Vec<String> = written
                    .iter()
                    .map(|write| {
                        write
                            .before
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect();
                Some(format!(
                    "Links changed only in {}. {failed} Undo link update puts {} back.",
                    names.join(", "),
                    if names.len() == 1 { "it" } else { "them" }
                ))
            }
        };
        self.read_files_again(written.iter().map(|write| write.before.path.as_path()));
        let writes = kept::LinkWrites::new(written)?;
        Some(kept::LinkState::Written { writes, partial })
    }

    /// Put back what a link update wrote, note by note. A note it cannot put back keeps the new
    /// links and its Undo: what is left comes back, those writes with the first such note's
    /// typed reason (lane N0). `None`: every note is back.
    fn undo_event_link_notes(
        &mut self,
        writes: &kept::LinkWrites,
    ) -> Option<(LinkUndoRefused, kept::LinkWrites)> {
        use design::results::{Cause, File, Recovery, Step};
        let mut remaining = Vec::new();
        let mut refused = None;
        for write in writes.as_slice() {
            if write.saved.act().superseded() {
                continue;
            }
            // Undo writes only into the file it wrote: the draft it saves through must hold the
            // same bytes and the same session, and `save` checks the file against them again
            // right before writing.
            #[cfg(any(test, feature = "test-support"))]
            BEFORE_UNDO_READ.with(|hook| {
                if let Some(hook) = hook.borrow_mut().as_mut() {
                    hook(&write.before.path);
                }
            });
            let current = match self
                .draft
                .as_ref()
                .filter(|draft| draft.path == write.before.path)
            {
                Some(open) => Ok(open.clone()),
                None => write.before.reopen(),
            };
            let same_file = |draft: &Draft| {
                draft.file_text() == Some(write.bytes.as_str())
                    && draft
                        .file_text()
                        .and_then(|text| super::note_identity(&draft.path, text))
                        == write.id
            };
            // The note's state picks the cause, and so the tone (R41): a save the system refused
            // is an error; an outside change, a missing file, another note or an edit since the
            // update is a warning.
            let by_state = |draft: &Draft| match &draft.state {
                DraftState::Failed(_) | DraftState::Unconfirmed { .. } => Some((
                    Cause::NotSaved(File::SessionNote),
                    Recovery::First(Step::Check(File::SessionNote)),
                )),
                DraftState::Conflict { .. } => Some((
                    Cause::Conflict(File::SessionNote),
                    Recovery::First(Step::ChooseWords(File::SessionNote)),
                )),
                DraftState::Missing { .. } => Some((
                    Cause::Gone(File::SessionNote),
                    Recovery::First(Step::Check(File::SessionNote)),
                )),
                _ => None,
            };
            let why = match current {
                // Another session's file at the path: its draft is not made.
                Err(ReadError::Properties | ReadError::Inaccessible(_)) => Some((
                    Cause::Unreadable(File::SessionNote),
                    Recovery::First(Step::Check(File::SessionNote)),
                )),
                Err(ReadError::Other) => Some((
                    Cause::Replaced(File::SessionNote),
                    Recovery::First(Step::Check(File::SessionNote)),
                )),
                Err(ReadError::Missing(_)) => Some((
                    Cause::Gone(File::SessionNote),
                    Recovery::First(Step::Check(File::SessionNote)),
                )),
                Ok(draft) if draft.needs_attention() && draft.has_unwritten_changes() => {
                    by_state(&draft)
                }
                Ok(draft)
                    if draft
                        .file_text()
                        .and_then(|text| super::note_identity(&draft.path, text))
                        != write.id =>
                {
                    Some((
                        Cause::Replaced(File::SessionNote),
                        Recovery::First(Step::Check(File::SessionNote)),
                    ))
                }
                Ok(draft) if !same_file(&draft) || !draft.body.same_words(write.act.after()) => {
                    let within = write.within();
                    Some((
                        Cause::EditedSince(within.clone()),
                        Recovery::First(Step::Resolve(within)),
                    ))
                }
                Ok(mut current) => {
                    // The update's Undo: an act's write too, which ends the text history. It
                    // puts back the exact bytes, only while the file holds the bytes it wrote.
                    match current.undo_saved_act(&write.saved, &write.act) {
                        Ok((_back, _)) => {}
                        // Other bytes in the file (an outside edit, even of line endings only):
                        // the words go back in the draft, and its save keeps the file's bytes
                        // (a conflict).
                        Err(_) => {
                            if current.body.undo_act(&write.act) {
                                current.edited();
                                current.save();
                            }
                        }
                    }
                    // A save that did not finish says why in the draft's state.
                    let why = current.has_unwritten_changes().then(|| {
                        by_state(&current).unwrap_or((
                            Cause::NotSaved(File::SessionNote),
                            Recovery::First(Step::Check(File::SessionNote)),
                        ))
                    });
                    if self
                        .draft
                        .as_ref()
                        .is_some_and(|draft| draft.path == current.path)
                    {
                        // The Undo wrote a copy of the open note, which takes its place.
                        self.draft = Some(current);
                    }
                    why
                }
            };
            if let Some((cause, recovery)) = why {
                refused.get_or_insert(LinkUndoRefused {
                    within: write.within(),
                    cause,
                    recovery,
                });
                remaining.push(write.clone());
            }
        }
        self.last_time = None;
        self.read_files_again(
            writes
                .as_slice()
                .iter()
                .map(|write| write.before.path.as_path()),
        );
        // The Undo ends the update's warning. Any refusal is on the result itself.
        refused.zip(kept::LinkWrites::new(remaining))
    }

    pub fn recording(&self) -> bool {
        self.live.is_some()
    }

    /// The rail's recording status: the live state, else processing, a failure or a result.
    pub fn rail_recording_status(&self) -> Option<RecordingStatus> {
        let c = colors();
        if let Some(status) = self.recording_status() {
            return Some(status);
        }
        if self.processing() {
            return Some(RecordingStatus::one(Status {
                icon: icons::AUDIO,
                word: "Processing",
                color: c.connection.busy,
            }));
        }
        if let Some(word) = self.alert_words().last() {
            return Some(RecordingStatus::one(Status {
                icon: if word == PROCESSING_CANCELLED {
                    icons::WARN
                } else {
                    icons::ERROR
                },
                word,
                color: if word == PROCESSING_CANCELLED {
                    c.result.warning
                } else {
                    c.result.error
                },
            }));
        }
        if self.job_warned() {
            return Some(RecordingStatus::one(Status {
                word: "Processed",
                ..processed_warning()
            }));
        }
        if self.processed_session.is_some() {
            return Some(RecordingStatus::one(processed_clean()));
        }
        self.just_saved().then_some(RecordingStatus::one(Status {
            icon: icons::OK,
            word: "Recording saved",
            color: c.document.saved,
        }))
    }

    /// The same timed recording words on the rail and the session page.
    pub fn recording_detail(&self) -> Option<String> {
        let Some(live) = self.live.as_ref() else {
            return self
                .rail_recording_status()
                .map(|status| status.word.to_owned());
        };
        let word = self.recording_status()?.word;
        Some(
            if matches!(word, "Not saving audio" | "Recording silence") {
                word.to_owned()
            } else {
                format!("{} {}", word, clock(live.recorder.seconds()))
            },
        )
    }

    pub fn recording_hover(&self) -> Option<String> {
        if self.live.is_none()
            && let Some((job, _)) = &self.job
        {
            return Some(format!("Processing · {}", job.progress.words()));
        }
        if let Some(live) = &self.live
            && !live.recorder.finishing()
            && *live.recorder.health() == Health::Silent
        {
            return Some(format!(
                "Recording silence · {} recorded",
                clock(live.recorder.seconds())
            ));
        }
        self.recording_detail()
    }

    /// The word the rail keeps in view. A failed recording cannot look like a live one.
    /// The live recording's state: the one producer of what every screen shows of it (R5).
    pub fn recording_status(&self) -> Option<RecordingStatus> {
        let c = colors();
        self.live.as_ref().map(|live| match live.recorder.health() {
            _ if live.recorder.finishing() => RecordingStatus::one(Status {
                icon: icons::BUSY,
                word: if live.recorder.restarting() {
                    "Restarting"
                } else {
                    "Stopping"
                },
                color: c.connection.busy,
            }),
            Health::Stalled | Health::Stopped(_) => RecordingStatus::one(Status {
                icon: icons::ERROR,
                word: "Not saving audio",
                color: c.result.error,
            }),
            Health::Silent => RecordingStatus::one(Status {
                icon: icons::WARN,
                word: "Recording silence",
                color: c.result.warning,
            }),
            Health::Starting | Health::Hearing => RecordingStatus::live(),
        })
    }

    /// A word for the run's own notice line. It takes no room of its own, so nothing moves.
    pub fn run_notice(&self) -> Option<&'static str> {
        self.live
            .as_ref()
            .filter(|live| !live.recorder.finishing() && *live.recorder.health() == Health::Silent)
            .map(|_| "Recording silence. Check the input in Settings.")
    }

    /// A recording stopped a moment ago, and its file is kept. Its owner update
    /// (`settle_words`) ends it on the frame clock; this reads no clock.
    pub fn just_saved(&self) -> bool {
        self.saved_at.is_some()
    }

    /// The owner update of the page's timed results and words (ruling L9), at the end of
    /// `poll`, after the book's last update and before any page or rail reads them: each ends
    /// here, by the frame clock, and asks for a repaint at its next end, so it ends with no
    /// input. No reader reads the clock.
    fn settle_timed(&mut self, ctx: &StateContext) {
        self.settle_words(ctx);
    }

    /// `Recording saved` ends `SAVED_WORD_FOR` after the stop, and `Hearing sound`
    /// `recording::HEARD_FOR` after the last sound, on the frame clock; each asks for a repaint
    /// at its end while it stands. The revision of the two words changes only when one comes or
    /// goes.
    fn settle_words(&mut self, ctx: &StateContext) {
        if let Some((_, _, at)) = self.saved_at {
            if crate::frame_clock::passed(at, SAVED_WORD_FOR) {
                self.saved_at = None;
            } else {
                let left = SAVED_WORD_FOR.as_secs_f64() - (crate::frame_clock::now() - at);
                ctx.request_repaint_after(Duration::from_secs_f64(left.max(0.0)));
            }
        }
        let hearing = self.live.as_mut().is_some_and(|live| {
            if let Some(left) = live.recorder.expire() {
                ctx.request_repaint_after(left);
            }
            live.recorder.heard_just_now()
        });
        self.timed_words.0.set((self.just_saved(), hearing));
    }

    /// A job finished, and the DM has not looked at it yet.
    pub fn job_done(&self) -> bool {
        self.job_done
    }

    pub fn job_warned(&self) -> bool {
        self.job_warned
    }

    /// What failed, for the rail, until the DM dismisses it or tries again.
    pub fn alert_words(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.alerts.iter().map(|alert| alert.kind.word())
    }

    /// Processing and recording each keep their latest alert.
    fn raise(&mut self, alert: Alert) {
        self.alerts
            .retain(|old| old.kind.recording() != alert.kind.recording());
        self.alerts.push(alert);
    }

    pub fn recording_label(&self) -> Option<&str> {
        self.live.as_ref().map(|live| live.label.as_str())
    }

    pub fn processing(&self) -> bool {
        self.job.is_some()
    }

    /// The session being processed, by name.
    pub fn processing_label(&self) -> Option<String> {
        let (_, session) = self.job.as_ref()?;
        self.notes
            .iter()
            .find(|note| note.id == *session)
            .map(Note::label)
    }

    /// The open note when its work is not saved and waits for the DM (a conflict, a moved
    /// file, a failed write): the one answer for its list row's mark, its title's state, the
    /// rail. An autosave that has not run yet is not one.
    pub fn unsaved_note(&self) -> Option<&Draft> {
        self.draft.as_ref().filter(|draft| draft.needs_attention())
    }

    /// Whether the open session note holds words its file does not (a file rename waits for
    /// them: `world::rename_file`).
    pub fn has_unsaved_words(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.unsaved())
    }

    pub fn draft_links_to(
        &self,
        root: &Path,
        book: &Book,
        target: &crate::world::creation::Target,
    ) -> bool {
        if book.unsaved() {
            let path = book
                .path()
                .map(|path| crate::world::indexed_path(root, path));
            let path = path.as_deref().unwrap_or(timeline::FILE);
            if book.events().iter().any(|event| {
                book.event_unsaved(&event.id)
                    && (target.at_place(&event.place)
                        || target.linked(path, &event.place)
                        || target.linked(path, &event.title)
                        || target.linked(path, &event.notes))
            }) {
                return true;
            }
        }
        self.draft.iter().chain(&self.template_draft).any(|draft| {
            draft.unsaved()
                && target.linked(
                    &crate::world::indexed_path(root, &draft.path),
                    draft.body.as_str(),
                )
        })
    }

    fn parked_forms_mut(&mut self) -> &mut Vec<Form> {
        self.parked_dates.take();
        self.parked_details.take();
        &mut self.other_forms
    }

    pub fn leave_form(&mut self) {
        if let Some(form) = self.form.take()
            && form.changed()
        {
            self.parked_forms_mut().push(form);
        }
    }

    fn resume_form(&mut self, session: Option<Uuid>) -> bool {
        if self.form.is_none() {
            self.discarded_forms.remove(&self.of_session(session));
        }
        if self.form.is_none()
            && let Some(at) = self
                .other_forms
                .iter()
                .position(|form| form.owner() == session)
        {
            self.form = Some(self.parked_forms_mut().swap_remove(at));
        }
        self.form.is_some()
    }

    /// Cancel is explicit. Escape leaves the work in `other_forms` instead.
    pub fn gv_form_cancel(&mut self) {
        if let Some(form) = self.form.take().filter(Form::changed) {
            let owner = self.of_session(form.editing.as_ref().map(|note| note.id));
            let source = form
                .editing
                .as_ref()
                .and_then(|note| self.folder_read.note_print(&note.path));
            self.discarded_forms
                .entry(owner.clone())
                .or_default()
                .record(kept::DiscardedForm {
                    owner,
                    form,
                    source,
                });
        }
    }

    fn undo_discard_form(&mut self, session: Option<Uuid>, ticket: design::results::Ticket) {
        if self.form.is_some() || self.gv_locked() || session.is_some() && session != self.selected
        {
            return;
        }
        let owner = self.of_session(session);
        let Some(result) = self.discarded_forms.get_mut(&owner) else {
            return;
        };
        let undone = result.undo_by(ticket, |discard| match discard.check_source() {
            Ok(true) => Ok(()),
            Ok(false) => Err(super::NOTE_CHANGED.to_owned()),
            Err(error) => Err(error.message()),
        });
        if let Err(ByTicket::Failed(error)) = undone {
            self.say(Tone::Error, error, session);
        } else if let Ok((discarded, ())) = undone {
            self.discarded_forms.remove(&owner);
            self.form = Some(Form {
                date_only: false,
                ..discarded.form
            });
            self.focus_form = Some(gpui_facade::FormField::Title);
        }
    }

    /// Restore the form as it opened, including the details Save checks against
    /// the file. Each explicit action clears only its own entry on the next pass.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(campaign) = self.campaign.as_ref() else {
            return;
        };
        if drafts.campaign() != Some(campaign.id) {
            return;
        }

        let (location, location_work) =
            drafts.claim::<String>(&self.draft_editor, DraftKind::SESSION_FOLDER);
        if let Some(folder) = location_work {
            self.set_folder_text(&folder);
        }
        location.changes(drafts, self.folder_unsaved(), || &self.folder_text);

        // A missing folder can only show its repair. Leave the other drafts
        // pending until there is a place to show them.
        let Some(folder) = self.folder.clone() else {
            return;
        };
        type Lines = (Option<(Uuid, String)>, BTreeMap<Uuid, String>);
        let (scenes, scenes_work) =
            drafts.claim::<Lines>(&self.draft_editor, DraftKind::SESSION_SCENES);
        if let Some((active, mut others)) = scenes_work {
            if let Some((id, words)) = active {
                others.insert(id, words);
                if self.gv_note_of(id).is_some() {
                    self.select(Some(id));
                    self.agenda = Agenda::Open;
                }
            }
            self.scene_drafts.restore(others, self.selected);
        }
        let (new_template, new_template_work) =
            drafts.claim::<String>(&self.draft_editor, DraftKind::SESSION_TEMPLATE);
        if let Some(name) = new_template_work {
            self.new_template = Some(name);
            self.keep_editing(CloseWork::NewTemplate);
        }

        let (session, session_work) =
            drafts.claim::<(Option<Form>, Vec<Form>)>(&self.draft_editor, DraftKind::SESSION_FORM);
        if let Some((active, others)) = session_work {
            *self.parked_forms_mut() = others;
            if let Some(form) = active {
                if let Some(note) = &form.editing
                    && self.gv_note_of(note.id).is_some()
                {
                    self.select(Some(note.id));
                }
                let owner = form.owner();
                self.form = Some(form);
                self.keep_editing(CloseWork::Form(owner));
            }
        }
        // Restore the files last so opening a form cannot flush either file.
        self.recover_note(drafts, &folder);
        self.recover_template(drafts, &folder.join(super::TEMPLATES));
        let forms = self.unsent_forms();
        session.changes(
            drafts,
            forms.session.is_some() || !self.other_forms.is_empty(),
            || (forms.session, &self.other_forms),
        );
        new_template.changes(drafts, forms.template.is_some(), || forms.template);
        let lines = self.scene_drafts.backup();
        scenes.changes(drafts, lines.is_some(), || lines);
    }

    /// Files can move while the app is closed. Look up a note by its ID.
    /// For a duplicate or missing note, try only its last relative path.
    fn recover_note(&mut self, drafts: &mut splat_content::recovery::Drafts, folder: &Path) {
        use splat_content_ui::note_draft::{Backup, FileDraft};
        let (note_copy, note_copy_work) =
            drafts.claim::<(Uuid, PathBuf, Backup)>(&self.draft_editor, DraftKind::SESSION_NOTE);
        if let Some((id, relative, backup)) = note_copy_work {
            let path = self
                .gv_note_of(id)
                .filter(|note| note.also.is_empty())
                .map_or_else(|| folder.join(relative), |note| note.path.clone());
            if !path.starts_with(folder) || self.has_unsaved_words() {
                return;
            }
            let Ok(file) = FileDraft::recover(&path, super::SessionNote, Some(id), backup) else {
                return;
            };
            self.select(Some(id));
            let draft = Draft::from_core(file).in_campaign(self.campaign_root().as_deref());
            if draft.needs_attention() {
                self.gv_cancel_note_jump();
            }
            self.draft = Some(draft);
        }
        let note = self
            .selected
            .zip(self.draft.as_ref())
            .filter(|(_, draft)| draft.unsaved());
        let key =
            note.map(|(id, draft)| (id, relative_path(draft, folder), draft.backup_revision()));
        self.note_copy.capture(note_copy, drafts, key, || {
            note.map(|(id, draft)| (id, relative_path(draft, folder), draft.backup()))
        });
    }

    fn recover_template(&mut self, drafts: &mut splat_content::recovery::Drafts, folder: &Path) {
        use splat_content_ui::note_draft::{Backup, FileDraft};
        let (template_copy, template_copy_work) =
            drafts.claim::<(String, PathBuf, Backup)>(&self.draft_editor, DraftKind::TEMPLATE_BODY);
        if let Some((name, file_name, backup)) = template_copy_work {
            let path = folder.join(file_name);
            if path.parent() != Some(folder)
                || self
                    .template_draft
                    .as_ref()
                    .is_some_and(|draft| draft.unsaved())
            {
                return;
            }
            let Ok(file) = FileDraft::recover(&path, super::SessionNote, None, backup) else {
                return;
            };
            self.template = Some(name);
            self.template_draft = Some(Draft::from_core(file));
        }
        let template = self
            .template
            .as_ref()
            .zip(self.template_draft.as_ref())
            .filter(|(_, draft)| draft.unsaved());
        let key = template.map(|(name, draft)| {
            (
                name.clone(),
                relative_path(draft, folder),
                draft.backup_revision(),
            )
        });
        self.template_copy.capture(template_copy, drafts, key, || {
            template.map(|(name, draft)| (name, relative_path(draft, folder), draft.backup()))
        });
    }

    fn unsent_forms(&self) -> UnsentForms<'_> {
        UnsentForms {
            session: self.form.as_ref().filter(|form| form.changed()),
            template: self
                .new_template
                .as_deref()
                .or(self.other_template.as_deref())
                .filter(|name| !name.is_empty()),
            scene: self.scene_drafts.backup().is_some(),
        }
    }

    /// Forms that need a decision before switching campaigns. A parked scene
    /// stays local to its session until the file returns.
    pub fn campaign_forms(&self) -> impl Iterator<Item = CampaignForm> {
        let forms = self.unsent_forms();
        [
            forms
                .session
                .map(|form| CampaignForm::Session(form.owner())),
            forms.template.map(|_| CampaignForm::Template),
            self.scene_drafts.line().map(|_| CampaignForm::Scene),
        ]
        .into_iter()
        .flatten()
    }

    /// Resolve names only for an open menu or the close prompt. A second
    /// note can have the same number and title after a sync.
    fn named_forms(&self) -> impl Iterator<Item = (&Form, String)> {
        let forms = self
            .unsent_forms()
            .session
            .into_iter()
            .chain(&self.other_forms);
        let mut counts = std::collections::HashMap::new();
        for note in forms.clone().filter_map(|form| form.editing.as_ref()) {
            *counts.entry(note.label()).or_insert(0) += 1;
        }
        forms.map(move |form| {
            let mut label = form.label();
            if let Some(note) = &form.editing
                && counts[&label] > 1
            {
                label.push_str(&format!(" · {}", note.link()));
            }
            (form, label)
        })
    }

    pub fn form_drafts(&self) -> impl Iterator<Item = (Option<Uuid>, String)> + '_ {
        self.named_forms()
            .map(|(form, label)| (form.owner(), label))
    }

    fn has_unsent_forms(&self) -> bool {
        self.campaign_forms().next().is_some()
    }

    /// A switch releases both drafts. Wait for even the first autosave, since a
    /// file can change under the draft before that save reaches the disk.
    pub fn holds_campaign(&self) -> bool {
        self.has_unsent_forms() || self.holds_files()
    }

    pub fn holds_files(&self) -> bool {
        self.folder_unsaved()
            || self.has_unsaved_words()
            || self
                .template_draft
                .as_ref()
                .is_some_and(|draft| draft.unsaved())
    }

    /// List forms ahead of the editors behind them. Keep editing can then show the
    /// first item without ever clearing a form with work in it.
    pub fn close_items(&self) -> Vec<(String, CloseWork, Option<String>)> {
        let mut items = Vec::new();
        let forms = self.unsent_forms();
        items.extend(
            self.named_forms().map(|(form, label)| {
                (form.close_line(&label), CloseWork::Form(form.owner()), None)
            }),
        );
        if forms.template.is_some() {
            items.push((
                "The new template is not made yet.".to_owned(),
                CloseWork::NewTemplate,
                None,
            ));
        }
        for (item, draft) in self.edited_files().filter(|(_, draft)| draft.unsaved()) {
            let name = draft.path.file_stem().unwrap_or_default().to_string_lossy();
            let line = if matches!(draft.state, DraftState::Unconfirmed { edited: false }) {
                format!("“{name}” needs a retry.")
            } else if matches!(item, CloseWork::Note) {
                let label = self.note_name().unwrap_or_else(|| name.to_string());
                format!("Notes in “{label}” are not saved.")
            } else {
                format!("Template “{name}” is not saved.")
            };
            let remedy = match &draft.state {
                DraftState::Failed(_) | DraftState::Unconfirmed { .. } => {
                    draft.problem().map(|error| {
                        error
                            .strip_prefix("Not saved. ")
                            .unwrap_or(&error)
                            .to_owned()
                    })
                }
                DraftState::Conflict { .. } => {
                    Some("The file changed on disk. Compare both copies before saving.".to_owned())
                }
                DraftState::Missing { .. } => Some(
                    "The file moved or disappeared. Choose where to save your draft.".to_owned(),
                ),
                _ => None,
            };
            items.push((line, item, remedy));
        }
        if forms.scene {
            items.push((
                "The new scene is not added to the plan yet.".to_owned(),
                CloseWork::Scene,
                None,
            ));
        }
        items
    }

    pub fn can_save_on_close(&self, item: CloseWork) -> bool {
        match item {
            CloseWork::Form(owner) => {
                self.other_forms.is_empty()
                    && self.form.as_ref().is_some_and(|form| {
                        owner.is_some()
                            && form.owner() == owner
                            && form.check(&self.templates).is_ok()
                    })
            }
            CloseWork::Note => self.draft.as_ref().is_some_and(|draft| draft.can_save()),
            CloseWork::Template => self
                .template_draft
                .as_ref()
                .is_some_and(|draft| draft.can_save()),
            CloseWork::NewTemplate | CloseWork::Scene => false,
        }
    }

    /// Retry the failed files. Only submit details if the prompt included
    /// that form. Other work may already be safe as a local draft.
    pub fn save_for_close(&mut self, save_details: bool) -> bool {
        self.flush();
        if self.busy_with_edit() {
            return false;
        }
        if save_details {
            if !self.can_save_on_close(CloseWork::Form(self.selected)) {
                return false;
            }
            self.gv_form_create();
            return self.form.is_none();
        }
        true
    }

    /// Show the first session item in the close prompt, also at widths where the list
    /// or another tool would otherwise hide the edit.
    pub fn keep_editing(&mut self, item: CloseWork) {
        match item {
            CloseWork::NewTemplate | CloseWork::Template => {
                self.view = View::Templates;
                self.templates_list_only = false;
                if matches!(item, CloseWork::NewTemplate) {
                    self.gv_new_template();
                } else if self.unsent_forms().template.is_none() {
                    self.new_template = None;
                }
            }
            CloseWork::Form(owner) => {
                if self.form.as_ref().is_none_or(|form| form.owner() != owner) {
                    if !self.other_forms.iter().any(|form| form.owner() == owner) {
                        return;
                    }
                    if let Some(id) = owner {
                        self.select(Some(id));
                        if self.selected != owner {
                            return;
                        }
                    }
                    self.leave_form();
                    self.resume_form(owner);
                }
                self.view = View::Notes;
                self.focus_form = Some(if self.gv_date_only() && self.gv_editing_details() {
                    gpui_facade::FormField::Date
                } else {
                    gpui_facade::FormField::Title
                });
            }
            CloseWork::Scene | CloseWork::Note => {
                self.view = View::Notes;
                if self.unsent_forms().session.is_none() {
                    self.form = None;
                }
                if matches!(item, CloseWork::Scene) {
                    if self.scene_drafts.line().is_none()
                        && let Some(id) = self
                            .notes
                            .iter()
                            .map(|note| note.id)
                            .find(|id| self.scene_drafts.has_parked(*id))
                    {
                        self.select(Some(id));
                    }
                    self.agenda = Agenda::Open;
                    self.scenes.focus_now = true;
                } else {
                    self.gv_cancel_note_jump();
                    self.refocus_note = true;
                }
            }
        }
    }

    /// The session form, while its words changed since it opened.
    pub fn form_not_saved(&self) -> Option<String> {
        self.unsent_forms()
            .session
            .map(|form| form.close_line(&form.label()))
    }

    pub fn edited_files(&self) -> impl Iterator<Item = (CloseWork, &Draft)> {
        self.draft
            .iter()
            .map(|draft| (CloseWork::Note, draft))
            .chain(
                self.template_draft
                    .iter()
                    .map(|draft| (CloseWork::Template, draft)),
            )
    }

    pub fn busy_with_edit(&self) -> bool {
        self.edited_files()
            .any(|(_, draft)| draft.needs_attention())
    }

    /// Stop the recording, and arm the end of its `Recording saved` (`settle_words`), so a stop
    /// made after this frame's owner update still ends with no input.
    pub fn gv_stop_recording(&mut self, ctx: &StateContext) {
        // An explicit Stop cancels even a Record again waiting on a slow child.
        if let Some(live) = &mut self.live {
            live.recorder.restart_after_stop(None);
        }
        self.stop_recorder();
        self.settle_words(ctx);
    }

    /// Stop and check the finished file. A slow recorder finishes on a later poll.
    fn stop_recorder(&mut self) {
        let Some(mut live) = self.live.take() else {
            return;
        };
        let Some(finished) = live.recorder.try_stop() else {
            self.live = Some(live);
            return;
        };
        let Live {
            session,
            label,
            recorder,
        } = live;
        let path = finished.path;
        let recorded = Recorded::check(&path);
        if matches!(recorded, Recorded::Unverified) {
            self.raise(Alert {
                kind: AlertKind::Unverified,
                words: format!("Splat could not verify the recording of “{label}”. Please check the Recordings folder for moved or hidden WAV files."),
                session,
                stopped: None,
                retry: None,
                said: None,
            });
        } else if let Health::Stopped(words) = recorder.health() {
            let reason = words.trim_end_matches(['.', '!', '?']);
            let state = format!("Stopped by itself: {reason}.");
            owned::write(Owned::RecordingState { recording: &path }, state.as_bytes()).ok();
            let kept = if matches!(recorded, Recorded::Audio) {
                "What it captured is kept."
            } else {
                "Nothing was captured."
            };
            let plain = plain_recorder_words(words);
            self.raise(Alert {
                kind: AlertKind::Stopped,
                session,
                stopped: Some(path),
                retry: None,
                words: match plain {
                    Some(plain) => format!("The recording of “{label}” stopped by itself: {plain}. {kept}"),
                    None => format!("The recording of “{label}” stopped by itself. {kept} The recorder said: {reason}."),
                },
                said: plain.map(|_| recorder_said(words)),
            });
        } else if matches!(recorded, Recorded::Audio) {
            self.saved_at = Some((session, path.clone(), crate::frame_clock::now()));
            self.saved.record(RecordingSaved {
                owner: self.of_session(Some(session)),
                path,
            });
        } else {
            self.say(
                Tone::Warning,
                format!("Nothing was recorded for “{label}”."),
                Some(session),
            );
        }
        self.refresh_recordings();
        if let Some(restart) = finished.restart
            && let Err(error) =
                self.begin_recording(session, restart.tool, restart.input.as_deref())
        {
            self.raise(Alert {
                kind: AlertKind::Stopped,
                words: format!("The recording did not start again. {error}"),
                session,
                stopped: None,
                retry: None,
                said: None,
            });
        }
    }

    fn start_recording(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
    ) -> Result<(), String> {
        if let Some(reason) = self.play_blocked(Some(session)) {
            return Err(reason.to_owned());
        }
        let tool = settings.ready_recorder()?;
        if let Some(live) = &mut self.live {
            if live.session != session || !live.recorder.finishing() {
                return Err("Wait for the recorder to finish.".to_owned());
            }
            live.recorder
                .restart_after_stop(Some(crate::recording::Restart {
                    tool,
                    input: settings.input().map(str::to_owned),
                }));
            return Ok(());
        }
        self.begin_recording(session, tool, settings.input())
    }

    fn begin_recording(
        &mut self,
        session: Uuid,
        tool: crate::recording::Tool,
        input: Option<&str>,
    ) -> Result<(), String> {
        let Some(folder) = self.folder.as_ref().filter(|folder| folder.is_dir()) else {
            return Err(
                "Session folder is gone. Edit the session folder before recording.".to_owned(),
            );
        };
        let label = self
            .notes
            .iter()
            .find(|note| note.id == session)
            .map_or_else(|| "this session".to_owned(), Note::label);
        let path = new_recording_path(folder, session);
        let recorder = Recorder::start(tool, input, path)?;
        self.play_for_activity(session, label.clone());
        self.processed_session = None;
        self.processed_recording = None;
        self.job_done = false;
        self.job_warned = false;
        self.end_notice();
        // A new recording answers an old failure of this session.
        self.alerts
            .retain(|alert| !(alert.kind.recording() && alert.session == session));
        // And it ends the session's last `Recording saved: …` (`RecordingSaved`).
        self.saved.owner_changed(&self.of_session(Some(session)));
        self.live = Some(Live {
            session,
            label,
            recorder,
        });
        self.refresh_recordings();
        Ok(())
    }

    /// A recorder can keep writing after a move, even into another session.
    /// If its file is missing, wait for Stop before acting on any WAV.
    fn recorder_may_write(&self, path: &Path) -> bool {
        self.live.as_ref().is_some_and(|live| {
            let current = live.recorder.path();
            current == path || !current.is_file()
        })
    }

    pub fn can_open_audio(&self, path: &Path) -> bool {
        !self.recorder_may_write(path) && path.is_file()
    }

    fn require_idle_recording(&mut self, path: &Path) -> bool {
        if self
            .job
            .as_ref()
            .is_some_and(|(job, _)| job.recording == path)
        {
            self.say(Tone::Warning, "This recording is in use.".to_owned(), None);
            return false;
        }
        if self.recorder_may_write(path) {
            self.say(Tone::Warning, "Stop recording first.".to_owned(), None);
            return false;
        }
        true
    }

    fn processing_blocked(
        &self,
        recording: &Path,
        audio: processing::AudioPlan,
        summary: bool,
        settings: &ProcessingSettings,
    ) -> Option<ProcessBlock> {
        if !recording.exists() {
            Some(ProcessBlock::Recording(
                "Audio removed. Restore the WAV file to process it.",
            ))
        } else if self.recorder_may_write(recording) {
            Some(ProcessBlock::Recording("Stop recording first."))
        } else if self.job.is_some() {
            Some(ProcessBlock::Recording(
                "One recording is processed at a time.",
            ))
        } else if summary && audio != processing::AudioPlan::TranscriptOnly {
            Some(ProcessBlock::Recording(
                "Restore the complete raw transcript before processing again.",
            ))
        } else {
            settings.problem(audio).map(ProcessBlock::Settings)
        }
    }

    fn clear_retry(&mut self, recording: &Path) {
        self.alerts.retain(|alert| {
            alert
                .retry
                .as_ref()
                .is_none_or(|retry| retry.path != recording)
        });
    }

    /// The preview and the job read the same source anew on each press. A retry can
    /// be on another page, where the session footer cannot show the refusal.
    pub fn processing_context(&mut self, session: Uuid, book: &Book) -> Option<(String, String)> {
        let input = self.read_processing_context(session, book);
        if let Some(retry) = self
            .alerts
            .iter_mut()
            .filter(|alert| alert.session == session)
            .find_map(|alert| alert.retry.as_mut())
        {
            retry.note_problem = input.as_ref().err().cloned();
        }
        if let Err(reason) = &input
            && self.recordings_here(session)
        {
            self.say(Tone::Warning, reason.clone(), Some(session));
        }
        input.ok()
    }

    fn read_processing_context(
        &mut self,
        session: Uuid,
        book: &Book,
    ) -> Result<(String, String), String> {
        let note = self
            .note_places()
            .get(&session)
            .copied()
            .map(|at| &self.notes[at]);
        let unavailable = || {
            let name = note
                .map(|note| note.path.as_path())
                .or_else(|| self.folder_read.last_path(session))
                .map_or_else(|| "the session note".to_owned(), super::path_name);
            format!("Splat cannot open {name}. Check the session folder and try again.")
        };
        let saved;
        let (label, body) = if self.selected == Some(session) {
            let draft = self
                .draft
                .as_ref()
                .filter(|draft| draft.owner() == Some(session))
                .ok_or_else(unavailable)?;
            let label = note.map_or_else(|| super::path_name(&draft.path), Note::label);
            (label, draft.body.as_str())
        } else {
            let note = note.ok_or_else(unavailable)?;
            saved = fs::read_to_string(&note.path)
                .map_err(splat_content::file_fault::on_read(&note.path))?;
            if super::note_identity(&note.path, &saved) != Some(session) {
                return Err(format!(
                    "{} no longer belongs to this session. Restore the note and try again.",
                    super::path_name(&note.path)
                ));
            }
            (note.label(), body_of(&saved))
        };
        let context = recording_context(&label, body, &recorded_events(book, session));
        Ok((label, context))
    }

    fn review_replacement(&mut self, session: Uuid, recording: &Path) {
        self.wants_sessions_page = true;
        self.open_recording(session, Some(recording.to_owned()));
        if self.selected == Some(session) {
            self.refresh_recordings();
            self.confirm_again = Some(processing::Replace::of(recording));
        }
    }

    /// Starts processing `recording`. `replace`: the results the DM agreed to replace in the
    /// Process again dialog; without it the job makes only the results that are not there.
    fn process_recording(
        &mut self,
        ctx: &StateContext,
        (session, recording): (Uuid, &Path),
        settings: &ProcessingSettings,
        book: &Book,
        approved: processing::AudioPlan,
        replace: Option<processing::Replace>,
    ) {
        let summary = processing::summary_path(recording).exists();
        if let Some(reason) = self.processing_blocked(recording, approved, summary, settings) {
            self.say(Tone::Warning, reason.words(), None);
            return;
        }
        // A failed replacement, or a summary synced since the last frame, needs a fresh
        // decision. Both row and banner reach this point before starting a worker.
        if replace.is_none() && summary {
            self.review_replacement(session, recording);
            return;
        }
        let Some((note, context)) = self.processing_context(session, book) else {
            return;
        };
        self.end_notice();
        owned::remove(Owned::RecordingState { recording }).ok();
        self.processed_session = None;
        self.processed_recording = None;
        self.job_done = false;
        self.job_warned = false;
        self.clear_retry(recording);
        let job = processing::start(
            ctx,
            Request {
                recording: recording.to_owned(),
                config: settings.in_use().clone(),
                context,
                speech_hint: format!(
                    "A Dungeons & Dragons session at the table. {note}, in the campaign {}.",
                    self.campaign.as_ref().map_or("", |c| c.name.as_str())
                ),
                speech_key: None,
                llm_key: None,
                codex_program: "codex".into(),
                replace,
            },
            approved,
            settings.key_loader(approved),
        );
        self.job = Some((job, session));
    }

    /// Why `Record` cannot start now, in words.
    fn record_blocked(&self, settings: &ProcessingSettings) -> Option<String> {
        if self.folder.as_ref().is_none_or(|folder| !folder.is_dir()) {
            Some("Session folder is gone. Edit the session folder before recording.".into())
        } else if let Some(live) = &self.live {
            Some(format!("Stop the recording of {} first.", live.label))
        } else {
            settings.ready_recorder().err().map(str::to_owned)
        }
    }

    /// A note's state says it is the note, beside a control about audio.
    fn note_save_status(draft: &Draft) -> Status<'static> {
        Self::note_state_status(&draft.state)
    }

    pub fn note_state_status(state: &DraftState) -> Status<'static> {
        let c = colors();
        let (icon, word, color) = match state {
            // A saved note is the calm, usual state: muted, never green, in every view.
            DraftState::Clean | DraftState::Saved => (icons::OK, SaveWord::Saved, c.document.clean),
            DraftState::Unsaved => return SaveWord::Saving.status(),
            DraftState::Conflict { .. } => return SaveWord::ChangedOnDisk.status(),
            // A moved or gone note keeps the draft safe and offers a choice, so it is a warning
            // here, in the rail and in its banner alike. A failed write stays an error (FM5).
            DraftState::Missing { .. } => (icons::WARN, SaveWord::NotSaved, c.document.external),
            DraftState::Unconfirmed { edited } => (
                icons::WARN,
                if *edited {
                    SaveWord::Unsaved
                } else {
                    SaveWord::Saved
                },
                c.document.external,
            ),
            DraftState::Failed(_) => return SaveWord::NotSaved.status(),
        };
        Status {
            icon,
            word: word.words(),
            color,
        }
    }

    pub fn attention_files(
        &self,
    ) -> impl Iterator<Item = (CloseWork, Status<'static>, &'static str, String)> {
        self.edited_files()
            .filter(|(_, draft)| draft.needs_attention())
            .map(|(owner, draft)| {
                let word = match (owner, draft.state.is_conflict()) {
                    (CloseWork::Template, true) => "Template changed",
                    (CloseWork::Template, false) => "Template not saved",
                    (_, true) => "Notes changed",
                    (_, false) => "Notes not saved",
                };
                let name = draft.path.file_stem().unwrap_or_default().to_string_lossy();
                let change = if draft.state.is_conflict() {
                    " on disk"
                } else {
                    ""
                };
                (
                    owner,
                    Self::note_save_status(draft),
                    word,
                    format!("{word}{change} · {name}"),
                )
            })
    }

    /// The message footer of a pane whose body is one draft's editor: the draft's own result
    /// with its Undo, and for a template, the template action's error. Returns where the body
    /// ends.
    fn draft_messages<'f>(&self, frame: &'f PaneFrame, template: bool) -> Messages<'f, SessionAct> {
        let mut messages = Messages::new();
        let draft = if template {
            self.template_draft.as_ref()
        } else {
            self.draft.as_ref()
        };
        if let Some(draft) = draft {
            let name = if template {
                self.template.clone()
            } else {
                self.note_name()
            };
            add_dropped(frame, &mut messages, draft, &name.unwrap_or_default(), self);
        }
        if template {
            self.template_lines(frame, &mut messages);
            if let Some(error) = &self.template_error {
                messages.outcome(FaultMessage::new(&PageFault::Failed(notice_sentence(
                    error,
                ))));
            }
        }
        messages
    }

    /// A press in a draft's footer: the Undo of its dropped words, or of a template's delete.
    pub fn gv_draft_press(&mut self, press: Press<SessionAct>, template: bool) {
        let Some(ticket) = press.ticket else {
            return;
        };
        match press.id {
            SessionAct::UndoDrop => self.undo_draft_choice(template, ticket),
            SessionAct::UndoDeleteTemplate => self.undo_delete_template(ticket),
            _ => {}
        }
    }

    fn undo_draft_choice(&mut self, template: bool, ticket: design::results::Ticket) {
        let Some(draft) = (if template {
            self.template_draft.as_mut()
        } else {
            self.draft.as_mut()
        }) else {
            return;
        };
        if draft.dropped.is_some() {
            self.dropped
                .undo_by(ticket, |result| {
                    if draft.path != result.file.path {
                        return Err(());
                    }
                    draft.undo_dropped();
                    Ok(())
                })
                .ok();
            return;
        }
        let Some(results) = self.overwrites.get_mut(&draft.path) else {
            return;
        };
        use splat_content_ui::file_act::OverwriteRefusal;
        let error = match results.undo_by(ticket, |result| draft.undo_overwrite(&result.write)) {
            Ok((_, warning)) => {
                self.overwrites.remove(&draft.path);
                warning
            }
            Err(ByTicket::Failed(OverwriteRefusal::Retry(error))) => Some(error),
            Err(ByTicket::Failed(OverwriteRefusal::Changed)) => {
                self.overwrites.remove(&draft.path);
                Some(super::NOTE_CHANGED.to_owned())
            }
            Err(ByTicket::Failed(OverwriteRefusal::Missing(error))) => {
                self.overwrites.remove(&draft.path);
                Some(error)
            }
            Err(ByTicket::Gone) => return,
        };
        if template {
            self.template_error = error;
        } else if let Some(error) = error {
            self.say(Tone::Error, error, self.selected);
        }
    }

    /// The new-session form, for every way in (the page's `New session`, the Notes panel's,
    /// the DM screen's). A form open already is the DM's work: it is shown as it is, never
    /// replaced by a blank one.
    pub fn gv_open_form(&mut self) {
        self.focus_form = Some(gpui_facade::FormField::Title);
        if self.resume_form(None) {
            return;
        }
        // A template edited a moment ago is the one a new session starts from.
        self.flush();
        self.refresh();
        let number = self.notes.iter().map(|note| note.number).max().unwrap_or(0) + 1;
        let template = self
            .templates
            .iter()
            // The one the last new session used, while the folder has it.
            .find(|template| {
                self.notebook().and_then(|book| book.template.as_ref()) == Some(&template.name)
            })
            // Else the standard one, or a customized copy of it. A name that only sorts first,
            // such as a downtime template, is not what a new session wants.
            .or_else(|| {
                self.templates
                    .iter()
                    .find(|template| template.name == super::BUILT_IN_TEMPLATES[0].0)
            })
            .or(self.templates.first())
            .map_or_else(String::new, |template| template.name.clone());
        self.form = Some(
            Form {
                editing: None,
                date_only: false,
                number: number.to_string(),
                title: String::new(),
                date: crate::hermetic::today(),
                template,
                error: None,
                opened: Default::default(),
            }
            .opened(),
        );
    }

    /// The form's Create (or Save): made when nothing blocks it, else the form stays
    /// with its reason or its fault. Returns the form that stays open. Both UIs call it.
    fn press_create(&mut self, mut form: Form) -> Option<Form> {
        // A press reads the templates as the folder holds them now: one changed or removed
        // outside Splat since the form opened is never made from the listing's copy. The press
        // is judged on that and on the form after this frame's typing; a refused press leaves
        // the reason on the kept line.
        if form.editing.is_none()
            && let Some(folder) = &self.folder
        {
            self.templates = list_templates(folder);
        }
        let Ok(checked) = form.check(&self.templates) else {
            return Some(form);
        };
        match self.submit_form(checked) {
            Ok(id) => {
                self.refresh();
                self.select(Some(id));
                if form.editing.is_none() {
                    self.say_where_the_run_stays(id);
                    if self.selected == Some(id) {
                        self.gv_cancel_note_jump();
                        self.focus_notes = self
                            .draft
                            .as_ref()
                            .map(|draft| NoteLine::Created(draft.body.revision()));
                    }
                    if let Some(campaign) = &self.campaign {
                        self.notebooks.entry(campaign.id).or_default().template =
                            Some(form.template.clone());
                    }
                }
                None
            }
            Err(error) => {
                form.error = Some(error);
                // The act failed and the form stays: the keyboard goes back to it.
                self.focus_form = Some(gpui_facade::FormField::Title);
                Some(form)
            }
        }
    }

    /// The warning about an old session has gone, and the open run's event has not moved.
    fn say_where_the_run_stays(&mut self, new: Uuid) {
        self.moves.remove(&self.page());
        let Some((name, session)) = self.open_run.clone().filter(|(_, session)| *session != new)
        else {
            return;
        };
        let Some(note) = self.notes.iter().find(|note| note.id == session) else {
            return;
        };
        let words = format!("{name} stays in {}.", note.label());
        self.move_run_here = self.open_run_id.map(|run| (run, new, words.clone()));
        self.say(Tone::Info, words, Some(new));
    }

    /// Move the open run's event and show its result in this session.
    fn move_run_to_session(&mut self, book: &mut Book, run: Uuid, session: Uuid) {
        let Some(ticket) = book.move_run_to_session(run, session) else {
            return;
        };
        let name = self
            .open_run
            .as_ref()
            .map_or("Fight", |(name, _)| name.as_str());
        let number = self
            .notes
            .iter()
            .find(|note| note.id == session)
            .map_or(1, |note| note.number);
        let name = name.to_owned();
        // The `stays in` notice is answered: the result takes its place.
        self.end_notice();
        let moved = kept::Moved {
            ticket,
            session,
            run,
            body: design::memo::Revised::new(
                self.draft
                    .as_ref()
                    .map_or_else(String::new, |draft| draft.body.as_str().to_owned()),
            ),
            shape: book.shape(),
            revision: book.shape_revision(),
            name,
            number,
        };
        self.open_run = self.open_run.take().map(|(name, _)| (name, session));
        self.move_run_here = None;
        self.moves.insert(self.page(), moved);
    }

    /// A note edit or a change to the Timeline's shape ends the offer. A save makes
    /// another copy of the shape. Compare it once and keep the new copy if it matches.
    fn expire_move(&mut self, book: &Book) {
        let page = self.page();
        let Some(moved) = self.moves.get_mut(&page) else {
            return;
        };
        let shape = book.shape();
        if book.run_move_view(&moved.ticket).is_none()
            || (moved.revision != book.shape_revision() && moved.shape != shape)
            || self.draft.as_ref().is_none_or(|draft| {
                !draft
                    .body
                    .same_as(moved.body.revision(), &moved.body, &self.same_moved)
            })
        {
            self.moves.remove(&page);
        } else {
            moved.shape = shape;
            moved.revision = book.shape_revision();
        }
    }

    /// The Session page of this campaign's folder: the owner of the page's kept results.
    fn page(&self) -> kept::Page {
        kept::Page {
            root: self.folder.clone().unwrap_or_default(),
        }
    }

    /// The page's one notice, while it stands (#597).
    fn notice(&self) -> Option<&kept::PageNotice> {
        self.notices.get(&self.page()).map(|shown| shown.value())
    }

    /// The session the page's notice is about: `None` for whichever is open, or no notice.
    fn notice_session(&self) -> Option<Uuid> {
        self.notice().and_then(|notice| notice.session)
    }

    /// Say `words` in `tone`, about `session` (`None`: whichever is open). It replaces the
    /// page's notice and takes a new order, as the newest result.
    fn say(&mut self, tone: Tone, words: String, session: Option<Uuid>) {
        let page = self.page();
        self.notices.record(kept::PageNotice {
            page,
            tone,
            words,
            session,
            arrived: false,
            files: None,
        });
    }

    /// What a job said when it finished while the DM was elsewhere: it stands in the bottom
    /// banner until the DM reads it where it happened.
    fn say_arrived(&mut self, tone: Tone, words: String, session: Option<Uuid>) {
        let page = self.page();
        self.notices.record(kept::PageNotice {
            page,
            tone,
            words,
            session,
            arrived: true,
            files: None,
        });
    }

    /// The page's notice ends.
    fn end_notice(&mut self) {
        let page = self.page();
        self.notices.owner_changed(&page);
    }

    /// One session of this campaign's folder.
    fn of_session(&self, session: Option<Uuid>) -> kept::OfSession {
        kept::OfSession {
            root: self.folder.clone().unwrap_or_default(),
            session,
        }
    }

    fn campaign_name(&self) -> &str {
        self.campaign.as_ref().map_or("", |campaign| &campaign.name)
    }

    fn submit_form(
        &mut self,
        CheckedForm { form, number }: CheckedForm<'_>,
    ) -> Result<Uuid, String> {
        if let Some(note) = &form.editing {
            // A parked form can outlive a folder move. Follow only an unambiguous
            // id, retaining the original details for update_details to compare.
            let current = self
                .gv_note_of(note.id)
                .filter(|current| current.also.is_empty() || current.path == note.path)
                .ok_or_else(|| "This session is gone from the folder.".to_owned())?;
            let mut note = note.clone();
            note.path.clone_from(&current.path);
            self.flush();
            if self.draft.as_ref().is_some_and(Draft::needs_attention) {
                return Err("Choose what to do with the unsaved notes first.".to_owned());
            }
            update_details(&note, &form.title, &form.date, number, self.campaign_name())?;
            // The file changed, so the draft reads it again.
            self.draft = None;
            return Ok(note.id);
        }
        let folder = self.folder.as_ref().ok_or("No session folder.")?;
        let campaign = self.campaign.as_ref().ok_or("No campaign.")?;
        let template = self
            .templates
            .iter()
            .find(|template| template.name == form.template)
            .map(|template| template.body.as_ref().map(|text| text.source.as_str()))
            .transpose()
            .map_err(Clone::clone)?
            .unwrap_or_default();
        let note = create_note(
            folder,
            &NewNote {
                number,
                title: &form.title,
                date: form.date.trim(),
                campaign: &campaign.name,
                template,
            },
        )?;
        if self.notes.is_empty()
            && self.run_open
            && self.run_destination().is_none()
            && self.resume_offer().is_none()
            && note.date == self.today()
        {
            // An unassigned fight may take its first note when the DM creates it for today.
            self.play_for_activity(note.id, note.label());
        } else if self.resume_offer().is_none()
            && self.explicit_play().is_none()
            && self.play_lock().is_none()
        {
            self.choose(None);
        }
        Ok(note.id)
    }

    pub fn fresh_focus_in_panel(&mut self) {
        self.focus_notes = (self.notes_open && self.current().is_some()).then_some(NoteLine::Play);
    }

    /// Adding a summary or an event link is one checked note insertion.
    pub(super) fn add_to_note(&mut self, words: &str, name: String) -> bool {
        let (Some(draft), Some(session)) = (&mut self.draft, self.selected) else {
            return false;
        };
        let mut end = 0;
        let result = draft.insert_checked(session, |before| {
            let mut after = before.to_owned();
            end = insert_in_note(&mut after, words);
            Some(after)
        });
        match result {
            Ok(undo) | Err(crate::sessions::ActFault::NotSaved(_, undo)) => {
                self.keep_note_edit(kept::NoteEdit::Notes, name, undo);
                self.gv_show_in_note(end);
                true
            }
            Err(fault) => {
                self.say(Tone::Warning, fault.words().to_owned(), Some(session));
                false
            }
        }
    }

    /// Words the DM typed in the run's Amount, going on with the note the Notes panel shows:
    /// they wait for that draft (its session and load), as a new thought. With no such note
    /// they wait for nothing: the run hands words on only while a note takes them
    /// (`gv_panel_takes_words`).
    pub fn words_for_note(&mut self, words: String) {
        self.waiting_words = self.draft_owner().map(|owner| WaitingWords {
            owner,
            // Text from outside enters the note's code here: its line endings become `\n` first.
            words: splat_content_ui::note_editor::normalise_line_endings(&words).into_owned(),
        });
        if self.waiting_words.is_some() {
            self.refocus_note = true;
        }
    }

    /// The draft shown now: its session and the load its words come from.
    pub(super) fn draft_owner(
        &self,
    ) -> Option<(Uuid, splat_content_ui::note_editor::history::LoadId)> {
        Some((self.selected?, self.draft.as_ref()?.body.snapshot().load))
    }

    /// The waiting words, taken by the draft they wait for while the Notes panel is open; words
    /// of another draft (another session, a load, a new note), or after the panel closed, end
    /// here unread.
    pub(super) fn take_waiting_words(&mut self) -> Option<String> {
        let waiting = self.waiting_words.take()?;
        (self.notes_open && Some(waiting.owner) == self.draft_owner()).then_some(waiting.words)
    }

    /// After a step of the run, what is typed next is a new thought. Nothing changes in the
    /// note until the DM types it, so a click alone leaves the note as it was.
    pub fn after_a_step_back_to_note(&mut self, notes_gave_way: bool) {
        self.return_focus_to_note();
        self.break_before_words = (self.refocus_note || notes_gave_way)
            .then(|| Some((self.selected?, self.draft.as_ref()?.body.revision())))
            .flatten();
    }

    pub fn return_focus_to_note(&mut self) {
        let in_page_editor = self.on_page && self.note_had_focus;
        self.refocus_note = self.notes_open || in_page_editor;
    }

    /// The shortcut and the rail button always name the same destination.
    pub fn notes_hint(&mut self) -> String {
        if self.form.is_some() {
            return "Press Escape to keep the draft, then press Ctrl+J for Notes.".into();
        }
        let Some(id) = self.current() else {
            return if self.resume_offer().is_some() {
                "Resume or dismiss the interrupted session before taking notes."
            } else {
                "Choose a session to play before taking notes."
            }
            .into();
        };
        let back = if self.selected.is_some() && self.selected != Some(id) {
            " Alt+Left goes back."
        } else {
            ""
        };
        let name = self
            .gv_note_of(id)
            .map_or_else(|| "the current session".to_owned(), Note::label);
        format!("Go to What happened in {name} (Ctrl+J).{back}")
    }

    /// Open or close the note beside the current page. A pending Resume
    /// offer alone never sends the keyboard into the open prep draft.
    pub fn toggle_notes(&mut self, on_this_page: bool) {
        // The DM asks for the notes: a rewards jump for the page's note gives way.
        self.gv_cancel_note_jump();
        // A form open here holds typed words, and it comes first.
        if on_this_page && self.form.is_some() {
            let hint = self.notes_hint();
            if let Some(form) = &mut self.form {
                form.error.get_or_insert(hint);
            }
            return;
        }
        let open = on_this_page || !self.notes_open;
        if !on_this_page {
            self.notes_open = open;
        }
        if open {
            let Some(current) = self.current() else {
                if on_this_page {
                    let hint = self.notes_hint();
                    self.say(Tone::Info, hint, self.selected);
                }
                return;
            };
            if self.selected != Some(current) {
                let previous = self.before_panel.or(self.selected);
                self.select(Some(current));
                if !on_this_page && self.selected == Some(current) {
                    self.before_panel = previous;
                }
            }
            // Words that could not be saved came first, and they are on the page.
            if self.selected != Some(current) {
                self.notes_open = false;
                self.wants_sessions_page = true;
                return;
            }
            self.focus_notes = Some(NoteLine::Play);
            if on_this_page {
                self.view = View::Notes;
            }
        }
    }

    /// Back after Lookup, with the caret where it was, on the session being played.
    pub fn notes_come_back(&mut self) {
        self.gv_cancel_note_jump();
        if self.selected.is_some() && self.current() == self.selected {
            self.notes_open = true;
            self.refocus_note = true;
        } else if !self.on_page {
            self.toggle_notes(false);
        }
    }

    /// The Notes panel's footer: the draft's dropped words with their Undo, and, for a session
    /// dated before today, `Play it tonight` and `New session` (both UIs).
    fn panel_messages<'f>(&mut self, frame: &'f PaneFrame) -> Messages<'f, SessionAct> {
        let today = self.today();
        let dated = self
            .gv_selected_note()
            .and_then(|note| self.dated_before_today(note, &today));
        let mut messages = Messages::new();
        if let Some(draft) = &self.draft {
            let name = self.note_name().unwrap_or_default();
            add_dropped(frame, &mut messages, draft, &name, self);
        }
        if let Some(words) = dated {
            messages.outcome(
                NotTonight::notice(words)
                    .choice(Choice::new(
                        MessageChoice::Choice("Play it tonight"),
                        SessionAct::PlayTonight,
                    ))
                    .choice(Choice::new(
                        MessageChoice::Choice("New session"),
                        SessionAct::NewSession,
                    )),
            );
        }
        messages
    }

    /// A press in the Notes panel's footer. Its Undo acts by the line's ticket, as the page's
    /// does: a press of a line whose result was replaced does nothing.
    pub fn gv_panel_press(&mut self, press: Press<SessionAct>) {
        match press.id {
            SessionAct::UndoDrop => self.gv_draft_press(press, false),
            SessionAct::PlayTonight => self.gv_play_this_one(),
            SessionAct::NewSession => self.start_new_session(),
            _ => {}
        }
    }

    /// A run closed, so what was read of any fight may be out of date.
    pub fn forget_fight(&mut self) {
        self.fight = None;
    }

    /// A note's link that no entry answers to. Saying so is better than a link that does nothing.
    pub fn no_entry_named(&mut self, name: &str) {
        self.say(Tone::Info, format!("No entry is named {name}."), None);
    }

    /// Words at the end of the plan in this session's note, so that the file holds the plan.
    pub fn add_to_plan(&mut self, name: &str) {
        self.add_saved_to_plan(Ok(format!("[[{name}]]")));
    }

    pub fn add_saved_to_plan(&mut self, link: Result<String, String>) {
        if self.draft.is_none() || self.selected.is_none() {
            return;
        }
        if let Err(why) = link.and_then(|link| self.add_link_to_plan(&link)) {
            self.say(Tone::Warning, why, None);
        }
    }

    /// A plan line of `link` (`[[…]]`), added to the open note's plan. `Err`: nothing was
    /// written, and why.
    pub fn add_link_to_plan(&mut self, link: &str) -> Result<(), String> {
        let (Some(draft), Some(session)) = (&mut self.draft, self.selected) else {
            return Err("Open a session first, then add it.".to_owned());
        };
        let line = format!("- {link}");
        let mut not_shown = None;
        let result = draft.insert_checked(session, |words| {
            let mut words = words.to_owned();
            insert_in_plan(&mut words, &line)
                .map_err(|why| not_shown = Some(why))
                .ok()?;
            Some(words)
        });
        match crate::sessions::with_shown(result, not_shown) {
            Ok(undo) | Err(crate::sessions::ActFault::NotSaved(_, undo)) => {
                self.scenes.reveal_added = Some(draft.revision());
                self.keep_note_edit(
                    kept::NoteEdit::Plan,
                    crate::sessions::plain_links(link),
                    undo,
                );
                Ok(())
            }
            Err(fault) => Err(fault.words().to_owned()),
        }
    }

    /// A saved group has a new name. Every note's link to it follows, so that no plan loses it.
    pub fn rename_links(&mut self, old: &str, new: &str) {
        if let Some(campaign) = &self.campaign {
            let other_entry = splat::content::read_directory(&campaign.path)
                .is_ok_and(|(entries, _)| entries.iter().any(|entry| same_name(&entry.name, old)));
            let session_folder = self.folder.as_deref().unwrap_or(&campaign.path);
            let other_note = crate::world::scan(&campaign.path, session_folder)
                .notes
                .iter()
                .any(|note| same_name(&note.name, old));
            if other_entry || other_note {
                self.rename_problem = Some(format!(
                    "More than one note can answer to {old}. Links were kept. Choose the group in each note before renaming its link."
                ));
                return;
            }
        }
        if let (Some(draft), Some(_)) = (&mut self.draft, self.selected) {
            let renamed = draft
                .body
                .own(|body| body.edit(|body| rename_links(body, old, new)));
            if renamed {
                draft.edited();
            }
        }
        // The rename can change the played session's file while another note is open.
        self.played_plan = None;
        let kept: Vec<String> = self
            .notes
            .iter()
            .filter(|note| Some(note.id) != self.selected)
            .filter(|note| rename_links_in_file(&note.path, old, new).is_err())
            .map(Note::label)
            .collect();
        self.rename_problem = (!kept.is_empty()).then(|| {
            format!(
                "{} could not be changed, and still links {old}. Change the link to {new}.",
                kept.join(", ")
            )
        });
    }

    /// The groups tonight's note links, for the run. The note on screen gives its words not yet
    /// saved. Another session's note on screen does not change what tonight's plan holds.
    pub fn tonight_groups(
        &mut self,
        files: design::memo::Revision,
        targets: impl FnOnce() -> Arc<plan::Targets>,
    ) -> PlannedGroups {
        let Some(id) = self.gv_list_playing() else {
            return self.no_groups.clone();
        };
        let (read, body) = if let Some(draft) = self.played_draft(id) {
            (
                TonightRead::Draft(id, draft.revision()),
                draft.body.as_str(),
            )
        } else {
            self.load_played_plan(id);
            let Some(plan) = &self.played_plan else {
                return self.no_groups.clone();
            };
            let Ok(body) = plan.body() else {
                return self.no_groups.clone();
            };
            (TonightRead::Disk(plan.revision()), body)
        };
        if let Some(kept) = &self.tonight_links
            && kept.read == read
            && kept.files == files
        {
            return kept.groups.clone();
        }
        let names = super::linked_names_in(&super::headings(body));
        let targets = targets();
        let groups = PlannedGroups::new(Arc::new(
            names
                .iter()
                .filter_map(|link| targets.one_group(link))
                .collect(),
        ));
        self.tonight_links = Some(TonightLinks {
            read,
            files,
            groups: groups.clone(),
        });
        groups
    }

    /// A session snapshot comes from the same folder read as the list. The open
    /// draft wins. Keep the source links intact for the Markdown reader.
    fn written_session(&self, note: &Note) -> Option<Written> {
        let body = self
            .draft
            .as_ref()
            .filter(|_| self.selected == Some(note.id))
            .map(|draft| draft.body.as_str())
            .or_else(|| self.folder_read.lookup_body(&note.path))?;
        let body = without_own_heading(body, note, self.campaign_name());
        Some(Written {
            title: note.label(),
            detail: format!("Session note · {}", note.date),
            text: words_to_read(body).into(),
            place: WrittenIn::Session(note.id),
        })
    }

    fn written_event(book: &Book, at: usize) -> Written {
        let event = &book.events()[at];
        let summary = event.facts();
        Written {
            title: event.label(book.shape().days()[at]),
            detail: if summary.is_empty() {
                "Timeline".to_owned()
            } else {
                format!("Timeline · {summary}")
            },
            text: timeline::page::written_text(event, None).0.into(),
            place: WrittenIn::Event(event.id.clone()),
        }
    }

    /// A full snapshot only on a new listing or event order.
    pub fn written(&self, book: &Book) -> Vec<Written> {
        self.notes
            .iter()
            .filter_map(|note| self.written_session(note))
            .chain((0..book.events().len()).map(|at| Self::written_event(book, at)))
            .collect()
    }

    /// Follow changes independently of which page or panel happens to be open.
    pub fn follow_written(
        &mut self,
        book: &Book,
        lookup: &mut crate::lookup::Lookup,
        seen: &mut Option<WrittenRead>,
    ) {
        let now = WrittenRead {
            notes: self.notes.revision(),
            event: book.revision(),
            draft: self
                .selected
                .zip(self.draft.as_ref().map(|draft| draft.body.revision())),
        };
        let mut changed = self.folder_read.take_lookup_edits();
        let previous = seen.replace(now);
        if previous == Some(now) && changed.is_empty() {
            return;
        }
        if let Some(previous) = previous
            && previous.notes == now.notes
            && let Some(edits) = book.word_edits_since(previous.event)
        {
            if now.draft != previous.draft {
                changed.extend(previous.draft.map(|(id, _)| id));
                changed.extend(now.draft.map(|(id, _)| id));
            }
            let mut updates: Vec<_> = edits
                .into_iter()
                .map(|edit| Self::written_event(book, edit.at))
                .collect();
            for id in changed {
                let Some(&at) = self.note_places().get(&id) else {
                    continue;
                };
                let Some(note) = self.written_session(&self.notes[at]) else {
                    lookup.set_written(self.written(book));
                    return;
                };
                updates.push(note);
            }
            if lookup.replace_written(updates) {
                return;
            }
        }
        lookup.set_written(self.written(book));
    }

    /// Read what the session before the selected one left, once for each selection. Returns
    /// the selected session. Both UIs call it before they draw the Last time line.
    fn see_last_time(&mut self, book: &Book, plan: &Plan<'_>) -> Option<Uuid> {
        let selected = self.selected?;
        if self.last_time.as_ref().map(|(id, _)| *id) != Some(selected) {
            let previous = self
                .notes
                .iter()
                .position(|note| note.id == selected)
                .and_then(|at| self.notes.get(at + 1));
            let found = previous.map(|note| {
                let text = fs::read_to_string(&note.path).unwrap_or_default();
                let body = body_of(&text);
                // Two notes with one title: the link names its file, as the list's second line
                // does, so it cannot read as a link to the open session.
                let label = note.label();
                let shared = self
                    .notes
                    .iter()
                    .any(|other| other.id != note.id && other.label() == label);
                let label = match note.path.file_name() {
                    Some(file) if shared => format!("{label} ({})", file.to_string_lossy()),
                    _ => label,
                };
                let source = self.carry_source(note, plan, book);
                let what_happened = recap_preview(
                    without_own_heading(body, note, self.campaign_name()),
                    || match &source {
                        Some(Ok(source)) if source.id == note.id => {
                            source.processed().map(str::to_owned)
                        }
                        _ => carry::processed_recap(self.folder.as_deref()?, note.id),
                    },
                );
                LastTime {
                    body: splat_content_ui::note_editor::normalise_line_endings(body).into(),
                    print: splat_campaign::file_batch::Print::of(text.as_bytes()),
                    id: note.id,
                    label,
                    what_happened,
                    source,
                    offer: None,
                }
            });
            self.last_time = Some((selected, found));
        }
        Some(selected)
    }

    /// A message of success has done its work once the DM has moved on.
    fn clear_success(&mut self) {
        // A recording stays available until its row is shown or the file changes.
        // News of another session's job waits until the DM has seen it.
        if self
            .notice()
            .is_some_and(|notice| notice.tone == Tone::Success)
            && (self.notice_session().is_none() || self.notice_session() == self.selected)
        {
            self.end_notice();
        }
    }

    /// Read the comment and the words that follow it from the same file revision.
    fn open_reading(
        &mut self,
        recording: &Recording,
        made: Made,
        target: Option<(std::sync::Arc<Suggestion>, String)>,
    ) {
        let path = made.path(&recording.path);
        let (suggestion, text, mut error) = match target {
            Some((suggestion, text)) => (Some(suggestion), text, None),
            None => match fs::read_to_string(&path) {
                Ok(text) => (None, text, None),
                Err(error) => (
                    None,
                    String::new(),
                    Some(splat_content::file_fault::on_read(&path)(error)),
                ),
            },
        };
        let (body, marker_ranges) = timeline::markers_for_reading_with_ranges(body_of(&text));
        if error.is_none() && body.trim().is_empty() {
            error = Some(format!("{} has no text.", path.display()));
        }
        let summary = (made == Made::Summary && error.is_none())
            .then(|| crate::sessions::nested_in_note(body.trim()));
        let parts = parts_of(&body);
        let marker = suggestion.and_then(|suggestion| {
            let (part, offset) = part_at(&parts, marker_ranges.get(suggestion.nth)?.start)?;
            Some(ReadingMarker {
                suggestion,
                part,
                offset,
            })
        });
        self.clear_success();
        let part = marker.as_ref().map_or(0, |marker| marker.part);
        self.reading = Some(Reading {
            revision: Suggestion::revision(&text),
            places: Default::default(),
            resumed: false,
            error,
            summary,
            marker,
            recording: recording.path.clone(),
            name: recording.title.clone(),
            made,
            parts,
            full_text: body.into(),
            marker_ranges,
            part,
            short_of: matches!(made, Made::Transcript)
                .then(|| processing::transcript_short_of(&recording.path))
                .flatten(),
            shown: None,
        });
    }

    /// Round 26 FM4, FD3: the session page's results and notices that come and go sit in its
    /// message footer, so the title's line, Last time, the tabs and the recordings never move
    /// when one comes. Made before the body draws (`Messages` hold no borrow of the page), so
    /// the body may change anything; `gv_session_press` acts on the footer's press after it.
    #[allow(
        clippy::disallowed_methods,
        reason = "staged: the notice slot of the page keeps its own order (`outcome_at`, design::results::STAGED)"
    )]
    fn session_messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        _settings: &ProcessingSettings,
        book: &Book,
        plan: &Plan<'_>,
        note: &Note,
    ) -> Messages<'f, SessionAct> {
        self.expire_move(book);
        self.end_carry_results();
        let shown = self.notice_session().is_none() || self.notice_session() == self.selected;
        if shown && self.job_done() {
            self.job_done = false;
        }
        let mut messages = Messages::new();
        let dismiss = || Choice::new(MessageChoice::Dismiss(Lost::Nothing), SessionAct::Dismiss);
        if !self.agenda_open() || self.gv_editing_group_here(plan.group_open) {
            self.note_change_message(frame, &mut messages);
        }
        if let Some(draft) = &self.draft {
            let name = self.note_name().unwrap_or_default();
            add_dropped(frame, &mut messages, draft, &name, self);
        }
        if let Some(notice) = self.notice().filter(|_| shown && !self.notice_arrived()) {
            let revision = self.notices.revision();
            let expanded = self.expanded_report == Some(revision);
            let words = if expanded {
                notice.files.as_ref().unwrap_or(&notice.words)
            } else {
                &notice.words
            };
            let tone = notice.tone;
            let here = self
                .move_run_here
                .as_ref()
                .filter(|(run, session, notice)| {
                    Some(*session) == self.selected
                        && notice == words
                        && plan.open_run == Some(*run)
                })
                .map(|&(run, session, _)| SessionAct::MoveRunHere { run, session });
            let sentence = notice_sentence(words);
            let files = !expanded && notice.files.is_some();
            let details = || {
                Choice::new(
                    MessageChoice::Choice("Show files"),
                    SessionAct::ShowDeletedFiles(revision),
                )
            };
            if let Some(action) = here {
                messages.outcome(
                    Notice::new(sentence)
                        .choice(Choice::new(MessageChoice::Choice("Move it here"), action)),
                );
            } else {
                match tone {
                    Tone::Error | Tone::Warning => {
                        let fault = if tone == Tone::Error {
                            PageFault::Failed(sentence)
                        } else {
                            PageFault::Check(sentence)
                        };
                        let mut result = FaultMessage::new(&fault);
                        if files {
                            result = result.choice(details());
                        }
                        messages.outcome(result.choice(dismiss()));
                    }
                    Tone::Success => {
                        // A success is a kept line: its order and its ticket are the store's.
                        if let Some(shown) = self.notices.get(&self.page()) {
                            messages.kept(shown.outcome(frame, |_| {
                                let mut result = Said::new(sentence);
                                if files {
                                    result = result.choice(details());
                                }
                                result.choice(dismiss()).into()
                            }));
                        }
                    }
                    Tone::Info => {
                        messages.outcome(Notice::new(sentence).choice(dismiss()));
                    }
                }
            }
        }
        self.kept_lines(frame, book, &mut messages);
        let today = self.today();
        if self.consent == Consent::Closed
            && self.gv_list_playing() == self.selected
            && let Some(words) = self.dated_before_today(note, &today)
        {
            messages.outcome(NotTonight::notice(words).choice(Choice::new(
                MessageChoice::Choice("Play this one"),
                SessionAct::PlayTonight,
            )));
        }
        if let Some(words) = self.not_being_played_words(note, plan) {
            let destination = self.gv_list_playing();
            let current = if plan.group_open {
                self.group_session
            } else {
                destination
            };
            let mut notice = Notice::new(words);
            if let Some(target) = current.and_then(|id| self.gv_note_of(id)) {
                notice = notice.choice(Choice::named(
                    crate::choice!("Open {}", format!("Session {}", target.number)),
                    SessionAct::Open(current),
                ));
            }
            messages.outcome(notice);
        }
        self.carry_in_messages(frame, &mut messages);
        messages
    }

    /// Recordings shows the book's result only for the original session and active tool.
    fn marker_result<'a>(
        &self,
        book: &'a Book,
    ) -> Option<design::results::Shown<'a, timeline::EventAct>> {
        book.added_view(self.marker_add.as_ref()?)
            .filter(|shown| shown.value().event().own_session() == self.selected)
    }

    fn separation_lock(&self) -> (FileUndoLock, Arc<FileUndoLock>) {
        let mut open = FileUndoLock::new(&UNDO_WAITS_FOR_DRAFT);
        if let Some(draft) = &self.draft
            && (draft.unsaved() || self.draft_held())
        {
            open.add(draft.owner(), draft.path.clone());
        }
        if let Some(note) = self
            .form
            .as_ref()
            .filter(|form| form.changed())
            .and_then(|form| form.editing.as_ref())
        {
            open.add(Some(note.id), note.path.clone());
        }
        let parked = self.parked_details.get_or_init(|| {
            let mut lock = FileUndoLock::new(&UNDO_WAITS_FOR_DRAFT);
            for note in self
                .other_forms
                .iter()
                .filter_map(|form| form.editing.as_ref())
            {
                lock.add(Some(note.id), note.path.clone());
            }
            Arc::new(lock)
        });
        (open, parked.clone())
    }

    /// The page's kept results with their Undo, each from its own store, in the footer of the
    /// session it belongs to: a separate session, the open run moved here, a marker's event.
    fn kept_lines<'f>(
        &self,
        frame: &'f PaneFrame,
        book: &Book,
        messages: &mut Messages<'f, SessionAct>,
    ) {
        let page = self.page();
        // A copy that claims this session arrives from the folder, so it sits in the bottom
        // banner; its result is here.
        let (open, parked) = self.separation_lock();
        for (shown, filename, step) in splat_content_ui::file_act::named_separations(
            frame,
            &self.separation_names,
            page.root.clone(),
            &self.separate,
            &page.root,
            |_| Some(&page.root),
            Some("session"),
        ) {
            messages.kept(shown.outcome(frame, |result| {
                Said::new(crate::sentence!("{} is now a separate session.", filename))
                    .undo(result.undo_step(
                        step.pressed_as(SessionAct::UndoIdentity),
                        [&open, parked.as_ref()],
                    ))
                    .into()
            }));
        }
        if let Some(moved) = self
            .moves
            .get(&page)
            .filter(|moved| Some(moved.session) == self.selected)
            && let Some(shown) = book.run_move_view(&moved.ticket)
        {
            messages.kept(shown.outcome(frame, |_| {
                Said::new(crate::sentence!(
                    "{} moved to Session {}.",
                    moved.name,
                    moved.number
                ))
                .undo(UndoStep::of(Verb::Move, moved.name.clone()).pressed_as(SessionAct::UndoMove))
                .into()
            }));
        }
        // A deleted session's result, in the footer of the session the page shows after it.
        self.deleted_lines(frame, messages);
        let mine = self.of_session(self.selected);
        // Round 30 `recording-result-owner`: a saved recording's result, in its own session's
        // footer while its file stands (`RecordingSaved`).
        if let Some(shown) = self.saved.get(&mine) {
            messages.kept(shown.outcome(frame, |saved| {
                Said::new(crate::sentence!(
                    "Recording saved: {}.",
                    recording_title(&saved.path)
                ))
                .choice(Choice::new(
                    MessageChoice::Choice("Show recordings"),
                    SessionAct::ShowSaved,
                ))
                .choice(Choice::new(
                    MessageChoice::Dismiss(Lost::Nothing),
                    SessionAct::DismissSaved,
                ))
                .into()
            }));
        }
        // Round 27 FI3, FN2: a marker's Add result, in its own session's footer while its event
        // stands. The marker row keeps `✓ On the Timeline`.
        if let Some(shown) = self.marker_result(book) {
            let session = Self::session_name(&self.notes, self.selected);
            messages.kept(shown.outcome(frame, |added| {
                let words = timeline::page::added_message(added.label(), session.as_deref(), None);
                Said::new(timeline::page::as_sentence(&words))
                    .undo(
                        UndoStep::of(Verb::Add, added.label().to_owned())
                            .pressed_as(SessionAct::UndoMarker),
                    )
                    .into()
            }));
        }
    }

    /// A press on one of `kept_lines`: the store acts on the entry the ticket names. Gives back
    /// any other press.
    fn kept_press(
        &mut self,
        press: Press<SessionAct>,
        book: &mut Book,
    ) -> Option<Press<SessionAct>> {
        match press.id {
            SessionAct::UndoMove => {
                self.expire_move(book);
                let page = self.page();
                if let Some(ticket) = press.ticket
                    && let Some(moved) = self.moves.get(&page)
                    && moved.ticket == ticket
                    && Some(moved.session) == self.selected
                    && let Some(id) = book.undo_run_move(&ticket)
                {
                    if self.open_run_id == Some(moved.run)
                        && let Some((_, session)) = &mut self.open_run
                        && let Some(at) = book.position(&id)
                        && let Some(previous) = book.events()[at].own_session()
                    {
                        *session = previous;
                    }
                    self.moves.remove(&page);
                }
            }
            SessionAct::UndoIdentity => {
                if let Some(ticket) = press.ticket {
                    let (open, parked) = self.separation_lock();
                    match self
                        .separate
                        .undo_in(&self.page().root, ticket, |separate| {
                            if let Some(reason) = separate.undo_lock([&open, parked.as_ref()]) {
                                return Err(reason.as_str().to_owned());
                            }
                            separate.data.restore_session()
                        }) {
                        Ok((_, warning)) => {
                            self.refresh();
                            if let Some(warning) = warning {
                                self.say(Tone::Error, warning, None);
                            }
                        }
                        // The result stays, with its Undo, beside the reason.
                        Err(ByTicket::Failed(error)) => {
                            self.say(Tone::Error, error, None);
                        }
                        Err(ByTicket::Gone) => {}
                    }
                }
            }
            SessionAct::UndoMarker => {
                if let Some(ticket) = press.ticket
                    && self.marker_add.as_ref() == Some(&ticket)
                    && self.marker_result(book).is_some()
                    && book.undo_added(&ticket).is_some()
                {
                    self.marker_add = None;
                }
            }
            SessionAct::ShowDeletedFiles(revision) => {
                if revision == self.notices.revision() {
                    self.expanded_report = Some(revision);
                }
            }
            SessionAct::ShowSaved => {
                if let Some(ticket) = press.ticket
                    && let Some(saved) = self.saved.use_press_by(ticket)
                    && saved.owner == self.of_session(self.selected)
                {
                    self.reading = None;
                    self.gv_choose_panel(Panel::Recordings);
                    self.reveal_recording = Some(saved.path);
                }
            }
            SessionAct::DismissSaved => {
                if let Some(ticket) = press.ticket {
                    let _ = self.saved.use_press_by(ticket);
                }
            }
            SessionAct::UndoDiscardForm(session) => {
                if let Some(ticket) = press.ticket {
                    self.undo_discard_form(session, ticket);
                }
            }
            SessionAct::UndoDeleteSession => {
                if let Some(ticket) = press.ticket {
                    self.undo_delete_session(ticket);
                }
            }
            _ => return Some(press),
        }
        None
    }

    /// What a press in the session page's footer does. A kept result's Undo acts on the entry
    /// its ticket names; an entry replaced or ended since is gone, and nothing happens.
    pub fn gv_session_press(&mut self, press: Press<SessionAct>, book: &mut Book, plan: &Plan<'_>) {
        let Some(press) = self.kept_press(press, book) else {
            return;
        };
        match press.id {
            SessionAct::MoveRunHere { run, session } => {
                if plan.open_run == Some(run)
                    && self.selected == Some(session)
                    && self
                        .move_run_here
                        .as_ref()
                        .is_some_and(|&(original, to, _)| (original, to) == (run, session))
                {
                    self.move_run_to_session(book, run, session);
                }
            }
            // The kept results' presses (`kept_press`).
            SessionAct::UndoMove
            | SessionAct::UndoIdentity
            | SessionAct::UndoMarker
            | SessionAct::ShowDeletedFiles(_)
            | SessionAct::ShowSaved
            | SessionAct::DismissSaved
            | SessionAct::UndoDiscardForm(_)
            | SessionAct::UndoDeleteSession => {}
            // A success's close icon uses its kept line up, by its ticket; another notice's ends
            // the page's notice.
            SessionAct::Dismiss => match press.ticket {
                Some(ticket) => {
                    let _ = self.notices.use_press_by(ticket);
                }
                None => self.end_notice(),
            },
            SessionAct::Open(session) if plan.group_open && session == self.group_session => {
                self.show_group_plan();
            }
            SessionAct::Open(session) => self.select(session),
            SessionAct::UndoCarry(session) => self.undo_carry(session, press.ticket),
            SessionAct::UndoDrop => self.gv_draft_press(press, false),
            SessionAct::PlayTonight => self.gv_play_this_one(),
            SessionAct::NewSession => self.start_new_session(),
            // The template pane's own press (`gv_draft_press`), and the plan's.
            // Another owner's line: the app gives its press to that owner.
            SessionAct::Plan(plan::FooterAct::UndoNoteChange) => {
                if let Some(ticket) = press.ticket {
                    self.undo_note_change(ticket);
                }
            }
            SessionAct::UndoDeleteTemplate | SessionAct::Plan(_) | SessionAct::Outside(_) => {}
        }
    }

    fn select_template(&mut self, name: &str) {
        self.flush();
        if self
            .template_draft
            .as_ref()
            .is_some_and(Draft::needs_attention)
        {
            return;
        }
        self.template = Some(name.to_owned());
        self.template_draft = self
            .templates
            .iter()
            .find(|template| template.name == name)
            .and_then(|template| template.path.as_deref())
            .and_then(|path| Draft::without_id(path).ok());
    }

    /// The template list's footer, with the list alone on screen: the delete result.
    fn list_messages<'f>(&self, frame: &'f PaneFrame) -> Messages<'f, SessionAct> {
        let mut messages = Messages::new();
        self.template_lines(frame, &mut messages);
        messages
    }

    fn template_lines<'f>(&self, frame: &'f PaneFrame, messages: &mut Messages<'f, SessionAct>) {
        let page = self.page();
        let rows = self
            .template_rows
            .positions(&self.deleted_templates, page.root.clone());
        for shown in self.deleted_templates.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |deleted| {
                Said::new(crate::sentence!("Deleted “{}”.", deleted.name))
                    .undo(
                        UndoStep::of(Verb::Delete, deleted.name.clone())
                            .pressed_as(SessionAct::UndoDeleteTemplate),
                    )
                    .into()
            }));
        }
    }

    /// `Undo delete`: the deleted template's file comes back at its own path with the exact
    /// words it had. A file there now keeps its words, and the Undo says why.
    fn undo_delete_template(&mut self, ticket: design::results::Ticket) {
        // It leaves the store only when the file is written again; else it stays, with its
        // Undo, beside the reason.
        match self
            .deleted_templates
            .undo_in(&self.page().root, ticket, |deleted| {
                super::restore_template(&deleted.act, &deleted.name)
            }) {
            Ok((deleted, warning)) => {
                self.refresh();
                self.select_template(&deleted.name);
                self.template_error = warning;
            }
            Err(ByTicket::Failed(error)) => self.template_error = Some(error),
            Err(ByTicket::Gone) => {}
        }
    }

    pub fn delete_label(&mut self, id: Uuid) -> &'static str {
        if self
            .gv_note_of(id)
            .and_then(|note| SessionRemoval::reason(1 + note.also.len(), None))
            .is_some()
        {
            "Delete session…"
        } else {
            "Delete session"
        }
    }

    /// The row may not be the open session. Reading its draft must not silently
    /// accept a change made since the list read its file.
    pub fn delete_row(&mut self, book: &Book, id: Uuid, revision: design::memo::Revision) {
        if revision != self.gv_notes_revision()
            || self.gv_locked()
            || self.form.is_some()
            || self.delete_blocked(book, id).is_some()
        {
            return;
        }
        if self.selected != Some(id) {
            let Some(path) = self.gv_note_of(id).map(|note| note.path.clone()) else {
                return;
            };
            let seen = self.folder_read.note_print(&path);
            self.select(Some(id));
            if self.selected != Some(id) || self.gv_locked() {
                return;
            }
            let now = self
                .draft
                .as_ref()
                .filter(|draft| draft.path == path)
                .and_then(|draft| draft.file_text())
                .map(|text| splat_campaign::file_batch::Print::of(text.as_bytes()));
            if seen.is_none() || seen != now {
                self.say(
                    Tone::Error,
                    "Not deleted. The session changed on disk. Check the file and try again."
                        .to_owned(),
                    Some(id),
                );
                return;
            }
        }
        self.press_delete_session(book);
    }

    /// One file goes to Trash with Undo. Show every file before deleting copies,
    /// and always ask before a permanent deletion.
    pub fn press_delete_session(&mut self, book: &Book) {
        let Some(id) = self.selected else {
            return;
        };
        if self.form.is_some() || self.gv_locked() {
            return;
        }
        let Some(note) = self.gv_selected_note() else {
            return;
        };
        let Some(folder) = &self.folder else {
            return;
        };
        if let Some(words) = self.delete_blocked(book, id) {
            self.say(Tone::Error, words.to_owned(), Some(id));
            return;
        }
        let (mut fights, mut events) = (0, 0);
        for &at in book.shape().of_session(Some(id)) {
            let event = &book.events()[at];
            if event.run.is_some() {
                fights += 1;
            } else {
                events += 1;
            }
        }
        let files = std::iter::once(&note.path)
            .chain(&note.also)
            .map(|path| (path.clone(), self.folder_read.note_print(path)))
            .collect();
        let target = SessionRemoval {
            files,
            id,
            label: note.label(),
            fights,
            events,
            recordings: list_recordings(folder, id).len(),
            bin: splat_campaign::file_batch::trash::Bin::of(folder),
        };
        let reason = SessionRemoval::reason(target.files.len(), Some(&target.bin));
        if let Some(now) = self.deletion.request(target, reason) {
            self.delete_session(book, &now);
        }
    }

    pub fn delete_ask(&self) -> Option<&design::removal::Review<SessionRemoval, DeleteReason>> {
        self.deletion.review()
    }

    pub fn confirm_delete_session(&mut self, book: &Book, shown: design::removal::Question) {
        if let Some(target) = self.deletion.answer(shown) {
            self.delete_session(book, &target);
        }
    }

    /// Only the copy choice from this dialog can proceed to Separate copy.
    pub fn keep_session(&mut self, shown: design::removal::Question) -> bool {
        self.deletion.answer(shown).is_some()
    }

    /// Why the session cannot be deleted now: a fight of it is open (one that started in it or
    /// went on in it, `Event::is_in`), it is recording, or a recording of it is processing.
    pub fn delete_blocked(&self, book: &Book, id: Uuid) -> Option<&'static str> {
        let open_fight = self.open_run_id.is_some_and(|run| {
            book.shape()
                .of_session(Some(id))
                .iter()
                .any(|&at| book.events()[at].run == Some(run))
        });
        if open_fight {
            Some("Not deleted. A fight of this session is open. Close the fight first.")
        } else if self.live.as_ref().is_some_and(|live| live.session == id) {
            Some("Not deleted. This session is recording. Stop the recording first.")
        } else if self.job.as_ref().is_some_and(|(_, session)| *session == id) {
            Some(
                "Not deleted. A recording of this session is processing. Wait for it, or cancel it.",
            )
        } else {
            None
        }
    }

    /// The session's note goes: its file, then each other file that claims it (a sync's copy),
    /// each to the Trash (or for good, as the ask said) only while it holds the words of the
    /// read that listed it (the open draft's baseline for its own file). Words not saved are
    /// saved first; a draft that cannot save, an open fight of the session, or its recording
    /// or processing stop the delete, with the reason in the footer. A file that stays (it
    /// changed, or the system refused) stops the rest; the files that went keep their Undo.
    fn delete_session(&mut self, book: &Book, ask: &SessionRemoval) {
        let id = ask.id;
        if self.selected != Some(id) || self.form.is_some() {
            return;
        }
        let Some(note) = self.notes.iter().find(|note| note.id == id).cloned() else {
            return;
        };
        let label = note.label();
        let refuse =
            |sessions: &mut Self, words: String| sessions.say(Tone::Error, words, Some(id));
        if std::iter::once(&note.path)
            .chain(&note.also)
            .ne(ask.paths())
            || ask
                .files
                .iter()
                .any(|(path, print)| self.folder_read.note_print(path) != *print)
        {
            refuse(
                self,
                "Not deleted. The session files changed. Check the files and try again.".to_owned(),
            );
            return;
        }
        if let Some(words) = self.delete_blocked(book, id) {
            refuse(self, words.to_owned());
            return;
        }
        let open = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.path == note.path);
        if open && let Some(draft) = &mut self.draft {
            draft.save();
            if draft.unsaved() {
                refuse(
                    self,
                    format!(
                        "Not deleted. “{label}” has words that are not saved. Save them first."
                    ),
                );
                return;
            }
        }
        use splat_campaign::file_batch::{Print, Refusal, Written, trash_seen};
        let (mut trashed, mut gone) = (Vec::new(), 0);
        let mut warnings = Vec::new();
        let mut error = None;
        for (path, print) in &ask.files {
            let seen = match (&self.draft, open && *path == note.path) {
                (Some(draft), true) => draft.file_text().map(|text| Print::of(text.as_bytes())),
                _ => *print,
            };
            let Some(seen) = seen else {
                error = Some(super::not_deleted_by(path, &Refusal::Changed));
                break;
            };
            if let Some(failed) = super::failing_remove(path) {
                error = Some(super::not_deleted(path, &failed));
                break;
            }
            let slot = match trash_seen(path, &seen, &ask.bin) {
                Written::Done(slot) => slot,
                Written::Unsynced(slot, warning) => {
                    warnings.push(session_file_warning("Deleted", path, &warning));
                    slot
                }
                Written::Refused(refusal) => {
                    error = Some(super::not_deleted_by(path, &refusal));
                    break;
                }
                outcome @ Written::NotRestored { .. } => {
                    error = outcome.words(path);
                    break;
                }
            };
            gone += 1;
            trashed.extend(slot);
        }
        if gone == 0 {
            if let Some(words) = error {
                refuse(self, words);
            }
            return;
        }
        // The row after it in the list (else the one before) is shown next. The result has a
        // place of its own: the footer of the page shown, or the empty page when no session is
        // left (`deleted_messages`).
        let next = self.next_in_list(id);
        if open {
            self.draft = None;
        }
        self.note_changes.remove(&self.of_session(Some(id)));
        let scene = self.scene_drafts.delete(id, error.is_none());
        if !trashed.is_empty() {
            self.deleted_sessions.record(kept::DeletedSession {
                session: self.of_session(Some(id)),
                label,
                stays: ask.stays(),
                scene,
                trashed,
            });
        }
        if self.selected == Some(id) {
            self.selected = None;
            self.scenes = plan::Scenes::default();
        }
        self.refresh();
        if self.explicit_play() == Some(id) && self.gv_note_of(id).is_none() {
            self.gv_end_play();
        }
        self.select(next);
        warnings.extend(error);
        if !warnings.is_empty() {
            self.say(Tone::Error, warnings.join(" "), next);
        }
    }

    /// `Undo delete` of a session: its files come back from the Trash at their own paths with
    /// their exact words, and it opens. A file at one of the paths now keeps its words, and the
    /// Undo says why; the files still in the Trash keep the Undo, and a file already back stays
    /// back (`file_batch::take_back`).
    fn undo_delete_session(&mut self, ticket: design::results::Ticket) {
        let mut warnings = Vec::new();
        let taken = self
            .deleted_sessions
            .undo_in(&self.page().root, ticket, |deleted| {
                for trashed in &deleted.trashed {
                    let path = trashed.path();
                    if let Some(warning) = splat_campaign::file_batch::take_back(trashed)
                        .map_err(|refusal| super::not_put_back(path, &refusal))?
                    {
                        warnings.push(session_file_warning("Restored", path, &warning));
                    }
                }
                Ok(())
            });
        match taken {
            Ok((deleted, ())) => {
                if let Some(scene) = deleted.scene {
                    self.scene_drafts.undo(scene);
                }
                self.refresh();
                self.select(deleted.session.session);
            }
            Err(ByTicket::Failed(error)) => {
                // Some files may be back: the list shows them, and the Undo stays for the rest.
                self.refresh();
                warnings.push(error);
            }
            Err(ByTicket::Gone) => {}
        }
        if !warnings.is_empty() {
            self.say(Tone::Error, warnings.join(" "), self.selected);
        }
    }

    /// Each deleted session's Undo, and the Undo of a cancelled form. The same
    /// results are available with and without an open note.
    fn deleted_lines<'f>(&self, frame: &'f PaneFrame, messages: &mut Messages<'f, SessionAct>) {
        let page = self.page();
        if self.form.is_none() && !self.gv_locked() {
            for session in std::iter::once(None).chain(self.selected.map(Some)) {
                let owner = self.of_session(session);
                if let Some(shown) = self.discarded_forms.get(&owner).and_then(|r| r.get(&owner)) {
                    messages.kept(shown.outcome(frame, |discarded| {
                        let name = discarded.form.editing.as_ref().map_or_else(
                            || "new session".to_owned(),
                            |note| format!("details for {}", note.label()),
                        );
                        Said::new(crate::sentence!("Discarded {}.", name))
                            .undo(
                                UndoStep::of(Verb::Discard, name)
                                    .pressed_as(SessionAct::UndoDiscardForm(session)),
                            )
                            .into()
                    }));
                }
            }
        }
        let rows = self
            .deleted_rows
            .positions(&self.deleted_sessions, page.root.clone());
        for shown in self.deleted_sessions.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |deleted| {
                let words = if deleted.stays.is_empty() {
                    crate::sentence!("Deleted “{}”.", deleted.label)
                } else {
                    crate::sentence!(
                        "Deleted “{}”. {}.",
                        deleted.label,
                        deleted.stays.trim_end_matches('.')
                    )
                };
                Said::new(words)
                    .undo(
                        UndoStep::of(Verb::Delete, deleted.label.clone())
                            .pressed_as(SessionAct::UndoDeleteSession),
                    )
                    .into()
            }));
        }
    }

    /// The empty page's footer (no session left): the deleted sessions' results with their Undo.
    fn deleted_messages<'f>(&self, frame: &'f PaneFrame) -> Messages<'f, SessionAct> {
        let mut messages = Messages::new();
        if self.selected.is_none()
            && let Some(notice) = self.notice()
            && notice.session.is_none()
            && !notice.arrived
            && notice.tone == Tone::Error
        {
            messages.outcome(
                FaultMessage::new(&PageFault::Failed(notice_sentence(&notice.words))).choice(
                    Choice::new(MessageChoice::Dismiss(Lost::Nothing), SessionAct::Dismiss),
                ),
            );
        }
        self.deleted_lines(frame, &mut messages);
        messages
    }

    /// A press in the empty page's footer.
    fn deleted_press(&mut self, press: Press<SessionAct>) {
        match (press.id, press.ticket) {
            (SessionAct::Dismiss, None) => self.end_notice(),
            (SessionAct::UndoDeleteSession, Some(ticket)) => self.undo_delete_session(ticket),
            (SessionAct::UndoDiscardForm(session), Some(ticket)) => {
                self.undo_discard_form(session, ticket)
            }
            _ => {}
        }
    }

    /// The New template form's Create: a template that starts with the title line only.
    /// Returns whether it was made (both UIs).
    fn create_new_template(&mut self, name: &str) -> bool {
        use splat_content_ui::note_template::{SESSION_TITLE, WORLD_TITLE};
        let Some(folder) = &self.folder else {
            return false;
        };
        let title = if super::world_template(&super::file_safe(name)) {
            WORLD_TITLE
        } else {
            SESSION_TITLE
        };
        match create_template(folder, name, &format!("{title}\n\n")) {
            Ok(template) => {
                self.template_error = None;
                self.refresh();
                self.select_template(&template.name);
                true
            }
            Err(error) => {
                self.template_error = Some(error);
                false
            }
        }
    }

    /// `Customize` of a built-in template: a copy in the folder to edit (both UIs).
    fn customize_template(&mut self, index: usize) {
        let Some(folder) = &self.folder else {
            return;
        };
        let name = self.templates[index].name.clone();
        let Ok(text) = &self.templates[index].body else {
            return;
        };
        match create_template(folder, &name, &text.source) {
            Ok(created) => {
                self.refresh();
                self.select_template(&created.name);
            }
            Err(error) => self.template_error = Some(error),
        }
    }

    /// A menu can outlive the read that opened it. The draft may save its own
    /// pending words, but a disk reload or another edit ends the command.
    pub fn gv_delete_template(&mut self, target: &TemplateDelete) {
        let path = &target.path;
        let Some(template) = self
            .templates
            .iter()
            .find(|t| t.path.as_ref() == Some(path))
        else {
            return;
        };
        let name = template.name.clone();
        let draft = self
            .template_draft
            .as_mut()
            .filter(|draft| draft.path == *path);
        let owns_draft = draft.is_some();
        let read = match (&target.read, draft) {
            (TemplateRead::Draft(revision), Some(draft)) if draft.revision() == *revision => {
                draft.save();
                if draft.unsaved() {
                    self.template_error = Some(format!(
                        "Not deleted. “{name}” has words that are not saved. Save them first."
                    ));
                    return;
                }
                let Some(read) = draft.file_text() else {
                    return;
                };
                read.to_owned()
            }
            (TemplateRead::Draft(_), Some(_)) => {
                self.template_error = Some(format!(
                    "Not deleted. “{name}” changed. Look at it again, then delete it."
                ));
                return;
            }
            (TemplateRead::Listed(read), None) => read.clone(),
            // The editor moved to or from this file after the command was drawn.
            _ => return,
        };
        if let Some(error) = super::failing_remove(path) {
            self.template_error = Some(super::not_deleted(path, &error));
            return;
        }
        use splat_campaign::file_batch::{Action, Change, FileAct};
        let change = Change {
            path: path.clone(),
            before: Some(read.into_bytes()),
            after: None,
        };
        match FileAct::write_with(vec![change], |_| Action::Delete(&name)) {
            Ok(act) => {
                if owns_draft {
                    self.template_draft = None;
                    self.template = None;
                }
                self.deleted_templates.record(kept::DeletedTemplate {
                    template: kept::Template {
                        root: self.page().root,
                        path: path.clone(),
                    },
                    name,
                    act,
                });
                self.refresh();
            }
            Err(words) => self.template_error = Some(words),
        }
    }

    /// Work a folder change would lose. The save row and both choices check this,
    /// and the press checks again after trying to write the note and template.
    fn folder_edit_wait(&self) -> Option<FolderWait> {
        if self.busy_with_edit() {
            Some(FolderWait::Unsaved)
        } else if self.has_unsent_forms() {
            Some(FolderWait::Form)
        } else {
            None
        }
    }

    /// Why the folder cannot be saved now, by the folder's own state; `None` when it can.
    fn folder_wait(&self, book: &Book, changed: bool, files: &FolderFiles) -> Option<FolderWait> {
        if self.live.is_some() {
            Some(FolderWait::Recording)
        } else if self.job.is_some() {
            Some(FolderWait::Processing)
        } else if let Some(wait) = self.folder_edit_wait() {
            Some(wait)
        } else if book.not_saved() {
            Some(FolderWait::Unsaved)
        } else if files.is_err() {
            Some(FolderWait::CannotRead)
        } else if !changed {
            Some(FolderWait::NoChanges)
        } else {
            None
        }
    }

    /// The DM's act on the folder: Save session folder (no files offered), or one of the warning's two
    /// choices. Each reads the disk at the act.
    fn save_folder_act(&mut self, campaign: &Campaign, book: &Book, act: FolderAct) {
        let move_files = act == FolderAct::Move;
        self.flush();
        if let Some(wait) = self.folder_edit_wait() {
            if wait == FolderWait::Unsaved {
                self.folder_error = Some(FolderFault::NoteNotSaved);
            }
            return;
        }
        // The rule: an act commits only what the DM was shown. The row and the warning were
        // drawn from the kept listing, which can be older than the disk, so every act reads the
        // current folder now. Save session folder (offered with no files) stops when files came; Save
        // without moving stops when the files differ from the counts its warning named; a folder
        // that cannot be read stops all three. Move files and save moves what is there at the
        // act, and its result names what it moved (`move_storage`), never the counts shown.
        let shown = {
            let drawn = self.folder_files();
            self.folder_move_counts(book, &drawn)
        };
        self.end_folder_listing();
        let now = self.folder_files();
        if let Err(error) = &now {
            self.folder_error = Some(FolderFault::CannotRead(error.clone()));
            return;
        }
        match act {
            FolderAct::Save
                if now
                    .as_ref()
                    .is_ok_and(|now| now.is_some_and(|now| now.files > 0)) =>
            {
                self.folder_error = Some(FolderFault::FilesCame);
                return;
            }
            // The refusals of Save without moving end at the draft's next edit or Discard,
            // and when their cause goes: the warning
            // gone for `FilesChanged`, files back for `FilesGone`.
            FolderAct::WithoutMoving if self.folder_move_counts(book, &now) != shown => {
                self.folder_error = Some(if self.folder_move_counts(book, &now).is_none() {
                    FolderFault::FilesGone
                } else {
                    FolderFault::FilesChanged
                });
                return;
            }
            _ => {}
        }
        let campaign = campaign.clone();
        let link = kept::FolderLink {
            campaign: campaign.path.clone(),
        };
        // A save or a failed save of the folder ends the last move's result.
        self.folder_moves.owner_changed(&link);
        let events = book.events().len();
        let saved = if move_files {
            // What it moved, listed at the act: never the listing drawn.
            super::move_storage(&campaign, &self.folder_text)
                .map(|(folder, moved)| (folder, storage_words(moved, events)))
        } else {
            save_folder(&campaign, &self.folder_text).map(|folder| (folder, None))
        };
        match saved {
            Ok((folder, moved)) => {
                if let Some(counts) = moved {
                    self.folder_moves.record(kept::FolderMoved {
                        link,
                        counts,
                        typed: self.folder_text.clone(),
                        to: folder.clone(),
                    });
                }
                self.folder = Some(folder);
                self.saved_folder_text.clone_from(&self.folder_text);
                self.folder_error = None;
                self.manifest_changed = Some(campaign.path.clone());
                self.form = None;
                self.gv_cancel_new_template();
                self.draft = None;
                self.template_draft = None;
                self.template = None;
                self.refresh();
                self.select(self.notes.first().map(|note| note.id));
            }
            Err(error) => {
                self.folder_error = Some(FolderFault::NotSaved(error));
            }
        }
    }

    /// The Session folder form's owner in the results store: the open campaign.
    fn folder_link(&self) -> Option<kept::FolderLink> {
        self.campaign.as_ref().map(|campaign| kept::FolderLink {
            campaign: campaign.path.clone(),
        })
    }

    /// The current folder's listing: kept for its folder (`folder_scan`) until `refresh` ends
    /// it, so a frame with the form in view does not list the folder again.
    fn folder_files(&mut self) -> FolderFiles {
        let Some(folder) = &self.folder else {
            return Ok(None);
        };
        if self
            .folder_scan
            .as_ref()
            .is_none_or(|scan| &scan.folder != folder)
        {
            let listed = super::storage_files(folder)
                .map(|files| Some(super::StorageCounts::of(folder, &files)));
            self.folder_scan = Some(FolderScan {
                folder: folder.clone(),
                listed,
            });
        }
        self.folder_scan
            .as_ref()
            .map_or(Ok(None), |scan| scan.listed.clone())
    }

    /// What a Move files and save would move from the current folder, in words, when the typed
    /// folder differs and the listing drawn finds files. The form's warning says it; the move's
    /// result says what `move_storage` moved (`storage_words`).
    fn folder_move_counts(&self, book: &Book, files: &FolderFiles) -> Option<String> {
        self.folder.as_ref().filter(|_| self.folder_unsaved())?;
        storage_words(*files.as_ref().ok()?.as_ref()?, book.events().len())
    }

    /// Round 26 FN2, FN5, ruling R24: the Session folder form's messages, `S` below its save row,
    /// so a typed letter, a refusal or a result never moves the save row: why
    /// the folder cannot be used or a write failed (`FolderFault`), what Save without moving
    /// would hide (`Notice::warning`, with the two choices `Move files and save` and `Save
    /// without moving`, none while the page is locked), and the open campaign's move result from
    /// its store; a choice's press comes back from `ValueBlock::messages`. The folder's listing is read once per disk scan
    /// (`folder_scan`).
    fn folder_messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut impl design::outcome::plain::Sink<'f, FolderAct>,
        book: &Book,
        page_locked: bool,
    ) {
        let files = self.folder_files();
        if let Some(fault) = &self.folder_error {
            messages.outcome(FaultMessage::new(fault).into());
        }
        if let Some(counts) = self.folder_move_counts(book, &files) {
            // A warning before the act, in the warning tone, with its two choices: they are the
            // folder's commit when it keeps files. While the page is locked (a run), the save
            // row says why, and no choice is offered.
            let mut warning = Notice::warning(folder_keeps(&counts));
            if !page_locked {
                let wait = self.folder_wait(book, self.folder_unsaved(), &files);
                for (words, act) in [
                    (MOVE_FILES, FolderAct::Move),
                    ("Save without moving", FolderAct::WithoutMoving),
                ] {
                    let mut choice = Choice::new(MessageChoice::Choice(words), act);
                    if let Some(wait) = wait {
                        choice = choice.locked_when(true, wait.sentence());
                    }
                    warning = warning.choice(choice);
                }
            }
            messages.outcome(warning.into());
        }
        if let Some(shown) = self.folder_link().and_then(|link| {
            self.folder_moves
                .get(&link)
                .map(|shown| shown.outcome(frame, |moved| folder_moved(moved).into()))
        }) {
            messages.kept(shown);
        }
    }

    pub fn clear_notice(&mut self) {
        // Leaving Recordings closes its view of the result. The Timeline still owns it.
        self.marker_add = None;
    }
}

impl Sessions {
    /// The next poll looks at the disk, as when its interval has passed: the window came back
    /// from another app, or a sync landed (`Splat::check_files`).
    pub fn check_files(&mut self) {
        self.last_check = self.last_check.map(DiskLook::due);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Sessions {
    pub fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|(job, _)| !job.is_held())
    }

    /// A game started on the evening before the harness's fixed date.
    pub fn simulate_today(&mut self, date: &str) {
        self.today = Some(date.to_owned());
        self.today_note = self
            .notes
            .iter()
            .find(|note| note.date == date)
            .map(|note| note.id);
        self.played = None;
    }

    pub fn simulate_recordings_read(&mut self) {
        self.refresh_recordings();
    }

    /// `Recording saved: …` stands for the open session, so its footer shows it.
    pub fn recording_saved_shown(&self) -> bool {
        self.saved.get(&self.of_session(self.selected)).is_some()
    }

    /// Processing of the open session finishes now, as the background job would.
    pub fn simulate_job_finished(&mut self) {
        let session = self.selected.expect("an open session");
        self.finish_job(Ok(None), session);
    }

    /// A job that stays in progress, for a capture of that state.
    pub fn simulate_job(&mut self, progress: processing::Progress) {
        self.end_notice();
        self.processed_session = None;
        self.processed_recording = None;
        self.job_done = false;
        self.job_warned = false;
        let session = self.selected.expect("an open session");
        let path = self.recordings[0].path.clone();
        if let processing::Progress::Transcribing { part, of } = &progress {
            splat_campaign::file_batch::outside::write(
                processing::transcript_path(&path),
                format!(
                    "---\ntranscript_parts_done: {part}\ntranscript_parts: {of}\n---\n\nThe party held the bridge.\n"
                ),
            )
            .expect("a partial raw transcript before cancellation");
            self.refresh_recordings();
        }
        if matches!(progress, processing::Progress::Asking { .. }) {
            splat_campaign::file_batch::outside::write(
                processing::transcript_path(&path),
                "---\ntranscript_parts_done: 1\ntranscript_parts: 1\n---\n\nThe party held the bridge.\n",
            )
            .expect("a complete raw transcript before the LLM pass");
            self.refresh_recordings();
        }
        self.job = Some((Job::held(path, progress), session));
    }

    /// A job that ends with a warning, stored as a real one is.
    pub fn simulate_job_end_warned(&mut self, words: &str) {
        let (job, session) = self.job.as_ref().expect("a job");
        let session = *session;
        splat_campaign::file_batch::outside::write(processing::warning_path(&job.recording), words)
            .expect("the warning");
        self.finish_job(Ok(Some(words.to_owned())), session);
    }

    /// The held job ends with this result, as the background job would.
    pub fn simulate_job_end(&mut self, result: Result<Option<String>, String>) {
        let session = self.job.as_ref().expect("a job").1;
        self.finish_job(result, session);
    }

    /// The open note's file changes outside Splat while the DM has unsaved words.
    pub fn simulate_conflict(&mut self) {
        self.simulate_disk_change();
        let draft = self.draft.as_mut().expect("an open note");
        draft
            .body
            .own(|body| body.push_str("\nTyped before the outside edit.\n"));
        draft.edited();
        draft.save();
    }

    /// The next poll scans the folder, as when its interval has passed (a note moved outside).
    pub fn scan_folder_now(&mut self) {
        self.last_scan = None;
    }

    /// The next poll looks at the disk, as when its interval has passed.
    pub fn check_disk_now(&mut self) {
        self.check_files();
    }

    /// The open note changes outside Splat, as when Obsidian edits the same file.
    pub fn simulate_disk_change(&mut self) {
        let draft = self.draft.as_ref().expect("an open note");
        let text = fs::read_to_string(&draft.path).expect("the note");
        splat_campaign::file_batch::outside::write(
            &draft.path,
            format!("{text}\nWritten in Obsidian.\n"),
        )
        .expect("the note");
    }

    pub fn simulated_recording_input(&self) -> Option<&str> {
        self.live.as_ref()?.recorder.simulated_input.as_deref()
    }

    pub fn simulate_recorder_health(&mut self, health: Health) {
        if let Some(live) = &mut self.live {
            live.recorder.simulate_health(health);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::timeline::{Kind, removed_event_words};

    #[test]
    fn record_again_waits_for_the_previous_file_and_keeps_its_session() {
        use super::gpui_facade::{BannerAct, RecordingAct};
        let ctx = StateContext::new();
        let mut settings = ProcessingSettings::default();
        settings.poll(&ctx);
        let remaining = recording_destination(
            &settings,
            processing::AudioPlan::Remaining { first: 2, total: 3 },
            true,
        );
        assert!(remaining.contains("parts 2 to 3"));
        assert!(remaining.contains("up to 500 characters of earlier transcript text"));
        assert!(remaining.contains("api.openai.com"));
        let text_only =
            recording_destination(&settings, processing::AudioPlan::TranscriptOnly, true);
        assert!(
            text_only.contains("The audio is not sent again.")
                && !text_only.contains("api.openai.com")
        );
        let all = recording_destination(&settings, processing::AudioPlan::All, true);
        for notice in [all, remaining, text_only] {
            assert!(
                notice.contains("the raw transcript, any saved first pass (unchecked)"),
                "each plan discloses both possible transcript inputs: {notice}"
            );
        }
        for from_banner in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let session = Uuid::new_v4();
            let other = Uuid::new_v4();
            let mut sessions = Sessions {
                folder: Some(dir.path().to_owned()),
                selected: Some(session),
                ..Sessions::default()
            };
            let mut book = Book::default();
            sessions.start_recording(&settings, session).unwrap();
            sessions.simulate_recorder_health(Health::Stalled);
            let recorder = &mut sessions.live.as_mut().unwrap().recorder;
            let private = recorder.path().to_owned();
            let first = recorder.destination().to_owned();
            let release = recorder.delay_stop();
            if from_banner {
                sessions.gv_banner_act(BannerAct::StalledRecord, &ctx, &settings, &book);
            } else {
                sessions.gv_recording_act(
                    &private,
                    RecordingAct::RecordAgain,
                    &settings,
                    &mut book,
                    &ctx,
                );
            }
            assert!(
                private.exists() && !first.exists(),
                "a slow child still owns its WAV"
            );
            assert_eq!(sessions.recording_status().unwrap().word, "Restarting");
            sessions.selected = Some(other);
            release.send(()).unwrap();
            let waiting = std::time::Instant::now();
            while sessions
                .live
                .as_ref()
                .is_some_and(|live| live.recorder.finishing())
            {
                sessions.poll(&ctx, None, &mut book);
                assert!(waiting.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
            let second = sessions
                .live
                .as_ref()
                .expect("Record again starts after the slow child exits");
            assert_eq!(second.session, session);
            assert!(first.exists() && !private.exists());
            let release = sessions.live.as_mut().unwrap().recorder.delay_stop();
            sessions.simulate_recorder_health(Health::Stalled);
            sessions.gv_banner_act(BannerAct::StalledRecord, &ctx, &settings, &book);
            sessions.gv_stop_recording(&ctx);
            let stopping = sessions.recording_status().unwrap().word;
            release.send(()).unwrap();
            while sessions.recording() && waiting.elapsed() < Duration::from_secs(5) {
                sessions.poll(&ctx, None, &mut book);
                std::thread::yield_now();
            }
            assert!(
                stopping == "Stopping" && !sessions.recording(),
                "cancelling a restart finishes only the current clip"
            );
            assert_eq!(list_recordings(dir.path(), session).len(), 2);
            assert!(list_recordings(dir.path(), other).is_empty());
        }
    }

    #[test]
    fn a_stalled_recorder_keeps_its_file_until_a_replacement_is_ready() {
        use super::gpui_facade::{BannerAct, RecordingAct};
        let ctx = StateContext::new();
        let mut settings = ProcessingSettings::default();
        settings.poll(&ctx);
        settings.simulate_input("table.mic");
        let dir = tempfile::tempdir().unwrap();
        let session = Uuid::new_v4();
        let mut sessions = Sessions {
            folder: Some(dir.path().to_owned()),
            selected: Some(session),
            ..Sessions::default()
        };
        let mut book = Book::default();
        sessions.start_recording(&settings, session).unwrap();
        sessions.simulate_recorder_health(Health::Stalled);
        let private = sessions.live.as_ref().unwrap().recorder.path().to_owned();
        settings.look_again();
        for phase in ["refreshing", "unplugged"] {
            let row = sessions.gv_recording_rows(&settings, &book).remove(0);
            assert_eq!(
                row.actions.iter().map(|a| a.words).collect::<Vec<_>>(),
                ["Choose an input"],
                "row recovery while {phase}"
            );
            let banner = sessions.gv_banner(&settings).unwrap();
            assert_eq!(
                banner.messages[0]
                    .choices
                    .iter()
                    .map(|a| a.words.as_str())
                    .collect::<Vec<_>>(),
                ["Choose an input", "Open in Session", "Stop recording"],
                "banner recovery while {phase}"
            );
            sessions.gv_recording_act(
                &private,
                RecordingAct::RecordAgain,
                &settings,
                &mut book,
                &ctx,
            );
            assert!(
                private.exists(),
                "a stale row press keeps the recorder while {phase}"
            );
            sessions.gv_banner_act(BannerAct::StalledRecord, &ctx, &settings, &book);
            assert!(
                private.exists(),
                "a stale banner press keeps the recorder while {phase}"
            );
            settings.poll(&ctx);
            settings.simulate_input("unplugged.mic");
        }
        sessions.gv_banner_act(BannerAct::StalledStop, &ctx, &settings, &book);
        assert!(
            !sessions.recording(),
            "Stop remains available without a replacement"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_lookup_keeps_both_recording_notices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Morning.wav");
        let id = Uuid::new_v4();
        let mut sessions = Sessions {
            folder: Some(dir.path().into()),
            selected: Some(id),
            saved_at: Some((id, path.clone(), crate::frame_clock::now())),
            ..Default::default()
        };
        sessions.saved.record(RecordingSaved {
            owner: sessions.of_session(Some(id)),
            path: path.clone(),
        });
        std::os::unix::fs::symlink(&path, &path).unwrap();
        sessions.check_saved_recordings();
        assert!(
            sessions.saved_at.is_some() && sessions.recording_saved_shown(),
            "the unreadable WAV keeps both notices"
        );
    }

    #[test]
    fn iter10_c_known_recorder_errors_use_plain_words() {
        assert_eq!(
            recording_detail("Stopped by itself: no such device.", true, false),
            "Stopped by itself: the microphone is no longer connected."
        );
        assert_eq!(
            recording_detail(
                "Failed: Pass 1 of 2: cleaning the transcript, 12 min. Try again.",
                false,
                false
            ),
            "Processing stopped at pass 1 of 2, cleaning the transcript, after 12 min. Try again."
        );
        assert_eq!(
            recording_detail("Stopped by itself: no such device.", true, true),
            "Stopped by itself: the microphone is no longer connected. Choose an input, then record again."
        );
        assert_eq!(
            recording_detail("Stopped by itself: Device or resource busy", false, true),
            "Stopped by itself: another program is using the microphone. Check the microphone, then record again."
        );
        // An error Splat does not know keeps the recorder's own words.
        assert_eq!(
            recording_detail("Stopped by itself: stream error 42.", false, true),
            "Stopped by itself: stream error 42. Check the microphone, then record again."
        );
        assert_eq!(
            recorder_said("no such device."),
            "The recorder said: no such device."
        );
        // The plain words still lead to Choose an input.
        let alert = Alert {
            kind: AlertKind::Stopped,
            words: "The recording of Session 1 stopped by itself: the microphone is no longer connected."
                .to_owned(),
            session: Uuid::nil(),
            stopped: None,
            retry: None,
            said: Some(recorder_said("no such device")),
        };
        assert!(alert.missing_input());
        let unknown = Alert {
            said: None,
            words: "The recording stopped by itself. The recorder said: stream error 42."
                .to_owned(),
            ..alert
        };
        assert!(!unknown.missing_input());
    }

    #[test]
    fn iter10_c_removal_notice_names_the_removed_fight() {
        let session = Some(Uuid::new_v4());
        let fight = |id: &str, result: &str| {
            let mut event = timeline::Event::new(id.to_owned(), Kind::Encounter, session);
            event.title = "Bridge Ambush".to_owned();
            event.result = result.to_owned();
            event.run = Some(Uuid::new_v4());
            event
        };
        let mut book = Book::default();
        *book.events_mut() = vec![
            fight("a", "Round 2"),
            fight("b", "Held the bridge, round 1"),
        ];
        book.remove("a");
        assert_eq!(
            removed_event_words(&book, session, book.removals().next().unwrap(), &[]),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” and its result stay."
        );
        // A same-name fight in another session is not in this plan.
        assert_eq!(
            removed_event_words(
                &book,
                Some(Uuid::new_v4()),
                book.removals().next().unwrap(),
                &[]
            ),
            "Deleted “Bridge Ambush” (Round 2 · Paused)."
        );
        // A removal from another session (made on the Timeline page) is not "the other" fight of
        // a same-name fight in the session shown.
        let other = Some(Uuid::new_v4());
        book.events_mut()[0].set_own_session(other);
        assert_eq!(
            removed_event_words(&book, other, book.removals().next().unwrap(), &[]),
            "Deleted “Bridge Ambush” (Round 2 · Paused).",
            "iter10-lead-other-session"
        );
        book.events_mut()[0].set_own_session(session);
        // A remaining fight with no result yet stays, with no result to name.
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        book.events_mut()[1].result.clear();
        book.remove("a");
        assert_eq!(
            removed_event_words(&book, session, book.removals().next().unwrap(), &[]),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” stays."
        );
        // A planned fight of the same name counts too, with its ended run as its result.
        book.events_mut().remove(0);
        assert_eq!(
            removed_event_words(
                &book,
                session,
                book.removals().next().unwrap(),
                &[
                    ("Bridge Ambush".to_owned(), true),
                    ("Shrine".to_owned(), true)
                ]
            ),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” and its result stay."
        );
        // Neither session note owns the deleted event.
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let note = |id: Uuid, name: &str| {
            let path = dir.path().join(format!("{name}.md"));
            fs::write(&path, format!("---\nsession_id: {id}\n---\n# {name}\n")).unwrap();
            Note {
                id,
                number: 1,
                title: name.to_owned(),
                date: "2026-01-01".into(),
                path,
                also: Vec::new(),
            }
        };
        let (note_a, note_b) = (note(a, "A"), note(b, "B"));
        let mut book = Book::default();
        let in_session = |mut event: timeline::Event, session| {
            event.set_own_session(Some(session));
            event
        };
        *book.events_mut() = vec![
            in_session(fight("a", "Round 2"), a),
            in_session(fight("b", ""), b),
        ];
        let mut sessions = Sessions {
            draft: Some(Draft::open(&note_b.path, note_b.id).unwrap()),
            notes: crate::design::memo::Revised::new(vec![note_a.clone(), note_b]),
            ..Default::default()
        };
        book.remove("a");
        let words = removed_event_words(&book, Some(a), book.removals().next().unwrap(), &[]);
        assert_eq!(words, "Deleted “Bridge Ambush” (Round 2 · Paused).");
        let draft = sessions.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str("B’s words.\n"));
        draft.edited();
        assert_eq!(
            book.removed(),
            Some("Bridge Ambush"),
            "an edit to B keeps A’s Undo"
        );
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove)
                .as_deref(),
            Some("a")
        );
        assert_eq!(book.events()[0].id, "a");
        assert_eq!(book.events()[0].own_session(), Some(a));
        assert!(book.removed().is_none(), "the words go with the Undo");
        book.remove("a");
        sessions.draft = Some(Draft::open(&note_a.path, note_a.id).unwrap());
        assert_eq!(
            book.removed(),
            Some("Bridge Ambush"),
            "opening A is not an edit"
        );
        let draft = sessions.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str("[[Bridge Ambush]]\n"));
        draft.edited();

        assert!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove)
                .is_some(),
            "editing the session note keeps the event’s Undo"
        );
    }

    #[test]
    fn iter23_s_fl2_a_missing_note_names_its_new_place_only_when_known() {
        assert_eq!(
            missing_note_words(Some("Renamed in Obsidian.md".to_owned())),
            "This note was moved or renamed. It is now Renamed in Obsidian.md. Your draft is still here."
        );
        // Outside the rule: with no new place, the file is only gone.
        assert_eq!(
            missing_note_words(None),
            "This file is gone from the folder. Your draft is still here. Choose where to save it, or discard it."
        );
    }

    #[test]
    fn iter8_c_st2_warning_names_duplicate_number_files_and_keeps_ordinary_numbers() {
        let played = Note {
            id: Uuid::new_v4(),
            number: 1,
            title: "The Bridge".into(),
            date: "2026-01-01".into(),
            path: PathBuf::from("Session 1 - The Bridge.md"),
            also: Vec::new(),
        };
        let mut open = played.clone();
        open.id = Uuid::new_v4();
        open.path = PathBuf::from("Session 1 - The Bridge 2.md");
        let mut sessions = Sessions {
            notes: crate::design::memo::Revised::new(vec![played.clone(), open.clone()]),
            selected: Some(open.id),
            events_to: EventTarget::Playing(played.id),
            ..Default::default()
        };
        assert_eq!(
            sessions.not_being_played().as_ref().map(Sentence::as_str),
            Some(
                "You are editing Session 1 - The Bridge 2.md. Events from play go to Session 1 - The Bridge.md."
            ),
            "iter-8-C-ST2-files"
        );
        sessions.notes.revise(|notes| {
            notes[1].number = 2;
            crate::design::memo::Changed::Yes
        });
        assert_eq!(
            sessions.not_being_played().as_ref().map(Sentence::as_str),
            Some("Events from play go to Session 1: The Bridge.")
        );
        sessions.selected = Some(played.id);
        assert!(sessions.not_being_played().is_none());
        sessions.selected = None;
        assert!(sessions.not_being_played().is_none());
    }

    #[test]
    fn iter1_c_completed_processing_uses_processed_in_the_rail() {
        let mut page = Sessions {
            processed_session: Some(Uuid::new_v4()),
            job_done: true,
            ..Default::default()
        };
        let clean = page.rail_recording_status().unwrap();
        assert_eq!(clean.word, "Processed");
        // One status, one icon: the rail uses the list's and the row's clean status.
        assert_eq!(clean.icon, processed_clean().icon);
        assert_eq!(clean.icon, icons::OK);
        assert_eq!(clean.icon_color(), processed_clean().color);
        assert_eq!(clean.word_color(), processed_clean().color);
        page.job_warned = true;
        let status = page.rail_recording_status().unwrap();
        assert_eq!(status.word, "Processed");
        assert_eq!(status.icon, icons::WARN);
        assert_eq!(status.icon_color(), colors().result.warning);
        assert_eq!(status.word_color(), colors().result.warning);
    }

    /// Z6: the session the DM selects has its campaign's folder as its root, so a save refuses
    /// while that folder is read only, as `save_entry` does, and the file keeps its bytes.
    #[test]
    fn a_selected_session_refuses_a_save_while_the_campaign_folder_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Red Canal", dir.path());
        let folder = dir.path().join("Sessions");
        fs::create_dir(&folder).unwrap();
        let note = create_note(
            &folder,
            &NewNote {
                number: 1,
                title: "Silt",
                date: "",
                campaign: &campaign.name,
                template: "A copper skiff.",
            },
        )
        .unwrap();
        let mut sessions = Sessions {
            campaign: Some(campaign),
            folder: Some(folder),
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            ..Default::default()
        };
        sessions.select(Some(note.id));
        let draft = sessions.draft.as_mut().unwrap();
        let before = fs::read(&note.path).unwrap();
        let writable = fs::metadata(dir.path()).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(dir.path(), read_only).unwrap();
        draft.body.own(|body| body.push_str("The new lock."));
        draft.edited();
        draft.save();
        fs::set_permissions(dir.path(), writable).unwrap();
        assert_eq!(
            draft.state,
            DraftState::Failed(splat_content_ui::note_draft::Failure::Write(
                splat_content_ui::library::ReadOnly::Folder.reason().into()
            )),
            "Z6: the campaign root"
        );
        assert_eq!(fs::read(note.path).unwrap(), before);
    }

    #[test]
    fn undo_reload_follows_the_draft_that_kept_the_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut sessions = Sessions::default();
        let mut dropped = |name: &str| {
            let path = dir.path().join(name);
            fs::write(&path, "Saved").unwrap();
            let mut draft = Draft::without_id(&path).unwrap();
            draft.body.own(|body| body.push_str(" and edited"));
            draft.edited();
            draft.reload_keeping_undo().unwrap();
            keep_dropped(&mut sessions.dropped, &draft, DraftAct::Reload);
            let shown = sessions.dropped.get(&kept::DraftFile { path }).unwrap();
            (
                draft,
                shown.ticket_for_caller_test(),
                shown.ticket_for_caller_test(),
            )
        };
        let (a, stale, ticket) = dropped("A.md");
        let (b, other, _) = dropped("B.md");
        sessions.template_draft = Some(a);
        sessions.draft = Some(b);
        let undo = |ticket| Press {
            id: SessionAct::UndoDrop,
            ticket: Some(ticket),
        };
        // A press left over from a different footer cannot act on B.
        sessions.gv_draft_press(undo(stale), false);
        let wrong_draft_untouched = sessions.draft.as_ref().unwrap().body.as_str() == "Saved";
        sessions.draft = None;
        sessions.end_dropped();
        assert_eq!(
            (
                wrong_draft_untouched,
                sessions.dropped.get_by(&other).is_none(),
                sessions.dropped.get_by(&ticket).is_some()
            ),
            (true, true, true),
            "only the open draft keeps its own Undo"
        );
        sessions.gv_draft_press(undo(ticket), true);
        assert_eq!(
            sessions.template_draft.as_ref().unwrap().body.as_str(),
            "Saved and edited"
        );
        assert!(sessions.dropped.is_empty());

        // Overwrite A. Writing in B and coming back must leave A's Undo available.
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        let outside = "Outside\r\n";
        fs::write(&a, "First outside edit").unwrap();
        sessions.flush();
        let first = sessions.template_draft.as_ref().unwrap().revision();
        fs::write(&a, outside).unwrap();
        sessions.apply_draft_act(true, first, DraftAct::Overwrite);
        sessions.apply_draft_act(true, first, DraftAct::Overwrite);
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            outside,
            "An old press cannot approve a new comparison"
        );
        let revision = sessions.template_draft.as_ref().unwrap().revision();
        sessions.apply_draft_act(true, revision, DraftAct::Overwrite);
        assert_eq!(fs::read_to_string(&a).unwrap(), "Saved and edited");
        let ticket = |sessions: &Sessions| {
            sessions.overwrites[&a]
                .newest_first(&a)
                .next()
                .unwrap()
                .ticket_for_caller_test()
        };
        let stale = ticket(&sessions);
        let restore = ticket(&sessions);
        sessions.template_draft = Some(Draft::without_id(&b).unwrap());
        sessions.end_dropped();
        let other = sessions.template_draft.as_mut().unwrap();
        other.body.own(|body| body.push_str(" B"));
        other.edited();
        sessions.apply_draft_act(true, revision, DraftAct::Reload);
        sessions.flush();
        sessions.gv_draft_press(undo(stale), true);
        assert_eq!(fs::read_to_string(&a).unwrap(), "Saved and edited");
        sessions.template_draft = Some(Draft::without_id(&a).unwrap());
        sessions.end_dropped();
        sessions.gv_draft_press(undo(restore), true);
        sessions.flush();
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            outside,
            "Undo overwrite restores the exact outside file"
        );
        assert_eq!(fs::read_to_string(&b).unwrap(), "Saved B");
        let restored = sessions.template_draft.as_ref().unwrap();
        assert_eq!(restored.body.as_str(), "Saved and edited");
        assert_eq!(restored.disk(), Some(outside));
        assert!(sessions.overwrites.is_empty());

        // The rename succeeded, but the file system could not confirm the folder.
        // The warning and the action's Undo are both needed.
        let revision = restored.revision();
        splat_campaign::file_batch::fail_folder_sync(true);
        sessions.apply_draft_act(true, revision, DraftAct::Overwrite);
        splat_campaign::file_batch::fail_folder_sync(false);
        sessions.end_dropped();
        let replaced = sessions.template_draft.as_ref().unwrap();
        assert!(
            matches!(replaced.state, DraftState::Unconfirmed { edited: false })
                && replaced
                    .problem()
                    .is_some_and(|why| why.contains("did not confirm")),
            "a published Overwrite keeps its folder warning"
        );
        assert_eq!(fs::read_to_string(&a).unwrap(), "Saved and edited");
        assert!(
            sessions.overwrites.contains_key(&a),
            "A folder sync error keeps Undo overwrite"
        );
        let restore = ticket(&sessions);
        sessions.gv_draft_press(undo(restore), true);
        assert_eq!(fs::read_to_string(&a).unwrap(), outside);

        // A sync between the footer and its press must keep the new file.
        let revision = sessions.template_draft.as_ref().unwrap().revision();
        sessions.apply_draft_act(true, revision, DraftAct::Overwrite);
        let stale = ticket(&sessions);
        fs::write(&a, "New outside edit").unwrap();
        sessions.gv_draft_press(undo(stale), true);
        assert_eq!(fs::read_to_string(&a).unwrap(), "New outside edit");
        assert_eq!(
            sessions.template_error.as_deref(),
            Some(super::super::NOTE_CHANGED)
        );
        assert!(sessions.overwrites.is_empty());

        let draft = sessions.template_draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str(" again"));
        draft.edited();
        sessions.flush();
        let revision = sessions.template_draft.as_ref().unwrap().revision();
        sessions.apply_draft_act(true, revision, DraftAct::Overwrite);
        let press = |sessions: &Sessions| {
            sessions
                .draft_messages(&PaneFrame::new(), true)
                .into_plain()
                .iter()
                .find_map(|line| line.press_undo())
                .unwrap()
        };
        let retry = press(&sessions);
        splat_campaign::file_batch::fail_read(Some(&a));
        sessions.gv_draft_press(retry, true);
        splat_campaign::file_batch::fail_read(None);
        assert!(
            sessions.overwrites.contains_key(&a)
                && sessions
                    .template_error
                    .as_deref()
                    .is_some_and(|error| error.contains("no permission to read A.md")),
            "A retryable read fault names the file and keeps Undo overwrite"
        );

        let stale = press(&sessions);
        fs::remove_file(&a).unwrap();
        sessions.gv_draft_press(stale, true);
        assert!(
            sessions
                .template_error
                .as_deref()
                .is_some_and(|error| error.starts_with("Splat cannot find A.md.")),
            "Undo overwrite names the missing file"
        );
        assert!(!a.exists(), "Undo overwrite leaves the missing file absent");
        assert_eq!(
            sessions.template_draft.as_ref().unwrap().body.as_str(),
            "Saved and edited again",
            "Undo overwrite keeps the draft after the file disappears"
        );
        assert!(
            sessions.overwrites.is_empty(),
            "A missing file ends Undo overwrite"
        );
    }

    #[test]
    fn a_delete_press_cannot_restore_files_in_another_campaign() {
        let (_dirs, [a, b]) = two_campaigns_with_sessions("Mine");
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.select_template("Mine");
        let (path, _, _, delete) = sessions.gv_template().unwrap().file.unwrap();
        sessions.gv_delete_template(&delete);
        let here = sessions.page();
        let deleted = sessions
            .deleted_templates
            .newest_first(&here.root)
            .next()
            .unwrap();
        let template = deleted.ticket_for_caller_test();
        let offline = deleted.ticket_for_caller_test();
        let stale = deleted.ticket_for_caller_test();
        splat_campaign::file_batch::fail_read(Some(&path));
        sessions.poll(&ctx, Some(&b), &mut book);
        sessions.refresh();
        splat_campaign::file_batch::fail_read(None);
        assert!(
            sessions.deleted_templates.get_by(&template).is_some(),
            "An unreadable template folder keeps its ticket"
        );
        sessions.undo_delete_template(stale);
        assert!(
            !path.exists() && sessions.deleted_templates.get_by(&template).is_some(),
            "A stale template press leaves the file absent and its ticket live"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        let folder = path.parent().unwrap();
        let away = folder.with_file_name("Offline");
        fs::rename(folder, &away).unwrap();
        sessions.undo_delete_template(offline);
        assert!(
            !folder.exists() && sessions.deleted_templates.get_by(&template).is_some(),
            "Undo waits for the template folder to return"
        );
        fs::rename(away, folder).unwrap();
        sessions.undo_delete_template(template);
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "Mine",
            "The template ticket works at home"
        );

        #[cfg(target_os = "linux")]
        {
            use splat_campaign::file_batch::trash;
            let note = sessions.notes[0].clone();
            let before = fs::read(&note.path).unwrap();
            sessions.select(Some(note.id));
            trash::set_test_trash(trash::TestTrash {
                data: Some(a.path.join(".data")),
                top: None,
            });
            sessions.press_delete_session(&book);
            trash::set_test_trash(Default::default());
            let deleted = sessions
                .deleted_sessions
                .newest_first(&here.root)
                .next()
                .unwrap();
            let session = deleted.ticket_for_caller_test();
            let stale = deleted.ticket_for_caller_test();
            sessions.poll(&ctx, Some(&b), &mut book);
            sessions.undo_delete_session(stale);
            assert!(
                !note.path.exists() && sessions.deleted_sessions.get_by(&session).is_some(),
                "A stale Trash press leaves the file absent and its ticket live"
            );
            sessions.poll(&ctx, Some(&a), &mut book);
            sessions.undo_delete_session(session);
            assert_eq!(
                fs::read(note.path).unwrap(),
                before,
                "The Trash ticket works at home"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_partial_session_restore_checks_the_first_file_on_retry() {
        use splat_campaign::file_batch::{fail_folder_sync, trash};
        let (_dirs, [campaign, _]) = two_campaigns_with_sessions("Mine");
        let mut sessions = Sessions::default();
        let mut book = Book::default();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        let note = &sessions.notes[0];
        let before = fs::read_to_string(&note.path).unwrap();
        fs::write(note.path.with_file_name("Copy.md"), &before).unwrap();
        sessions.refresh();
        let note = sessions.notes[0].clone();
        let (first, second) = (&note.path, &note.also[0]);
        sessions.select(Some(note.id));
        trash::set_test_trash(trash::TestTrash {
            data: Some(campaign.path.join(".data")),
            top: None,
        });
        sessions.press_delete_session(&book);
        trash::set_test_trash(Default::default());
        let ask = sessions.delete_ask().unwrap().question;
        fail_folder_sync(true);
        sessions.confirm_delete_session(&book, ask);
        fail_folder_sync(false);
        let lines = sessions.gv_deleted_footer(&PaneFrame::new());
        assert!(
            lines
                .iter()
                .any(|line| line.words.contains("did not confirm"))
                && !first.exists()
                && !second.exists(),
            "The empty page reports an unconfirmed delete"
        );
        let undo = || {
            lines
                .iter()
                .find_map(|line| line.press_undo())
                .unwrap()
                .ticket
                .unwrap()
        };
        fs::write(second, "Occupied").unwrap();
        fail_folder_sync(true);
        sessions.undo_delete_session(undo());
        fail_folder_sync(false);
        assert!(
            sessions
                .notice()
                .is_some_and(|notice| notice.words.contains("Restored")
                    && notice.words.contains("did not confirm")
                    && notice.words.contains("in its place now"))
                && fs::read_to_string(first).unwrap() == before
                && fs::read(second).unwrap() == b"Occupied",
            "The partial restore reports both the folder warning and the blocked file"
        );
        fs::remove_file(second).unwrap();
        let edited = format!("\u{feff}{before}");
        fs::write(first, &edited).unwrap();
        sessions.undo_delete_session(undo());
        assert!(
            fs::read_to_string(first).unwrap() == edited
                && !second.exists()
                && sessions
                    .notice()
                    .is_some_and(|notice| notice.words.contains("in its place now")
                        && notice.words.contains(&super::super::path_name(first)))
                && sessions.deleted_sessions.get_by(&undo()).is_some(),
            "A byte edit at the restored name stops the retry"
        );
        fs::write(first, &before).unwrap();
        fail_folder_sync(true);
        sessions.undo_delete_session(undo());
        fail_folder_sync(false);
        assert!(
            fs::read_to_string(second).ok().as_ref() == Some(&before)
                && sessions
                    .notice()
                    .is_some_and(|notice| notice.words.contains("did not confirm")
                        && notice.words.contains(&super::super::path_name(second)))
                && sessions.deleted_sessions.get_by(&undo()).is_none(),
            "The exact first file lets the retry finish"
        );
    }

    #[test]
    fn integrity_d9_identity_undo_stays_with_its_campaign() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Copy.md");
        let expected = Uuid::new_v4();
        let before = format!("---\nsession_id: {expected}\n---\nDM's words\n");
        fs::write(&path, &before).unwrap();
        // Round 30 B7e: a refused write says plain words, never the system's, and leaves the
        // file's bytes as they were.
        let target = |path: &Path| super::super::SessionCopy {
            campaign: None,
            folder: dir.path().into(),
            path: path.into(),
            expected,
        };
        let failing = |code: Option<i32>| super::super::FAILING_WRITES.with(|c| c.set(code));
        failing(Some(13));
        assert_eq!(
            super::super::new_identity(dir.path(), None, &target(&path))
                .err()
                .as_deref(),
            Some(
                "Not saved. No permission to save. Give your user account permission to change the file and its folder."
            )
        );
        failing(None);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let (id, undo) = super::super::new_identity(dir.path(), None, &target(&path)).unwrap();
        let after = fs::read(&path).unwrap();
        failing(Some(28));
        assert_eq!(
            undo.restore_session().err().as_deref(),
            Some("Not saved. Disk is full. Free some space on the disk, then try again.")
        );
        failing(None);
        assert_eq!(fs::read(&path).unwrap(), after);
        let mut sessions = Sessions {
            folder: Some(dir.path().into()),
            ..Default::default()
        };
        let first = dir.path().join("Earlier/Copy.md");
        fs::create_dir(first.parent().unwrap()).unwrap();
        fs::write(&first, &before).unwrap();
        let separate = |sessions: &mut Sessions| {
            let _ = sessions.gv_banner_act(
                super::gpui_facade::BannerAct::Separate(target(&first)),
                &StateContext::new(),
                &ProcessingSettings::default(),
                &Book::default(),
            );
        };
        let elsewhere = tempfile::tempdir().unwrap();
        // The old path can still be inside the new folder.
        for folder in [first.parent().unwrap(), elsewhere.path()] {
            sessions.folder = Some(folder.into());
            separate(&mut sessions);
            assert!(
                sessions.notice().is_some_and(|notice| notice.words
                    == "The campaign or session folder changed. Splat left Earlier/Copy.md alone.")
                    && sessions.separate.is_empty()
                    && fs::read_to_string(&first).unwrap() == before,
                "duplicate-session-root: a stale banner explains the folder change and leaves the copy alone"
            );
        }
        sessions.folder = Some(dir.path().into());
        sessions.campaign = Some(Campaign::local(Uuid::new_v4(), "Other", dir.path()));
        separate(&mut sessions);
        assert!(
            sessions.separate.is_empty() && fs::read_to_string(&first).unwrap() == before,
            "duplicate-session-scope: another campaign can use the same folder"
        );
        sessions.campaign = None;
        for replacement in [
            "---\n{}\n---\nMy notes\n".to_owned(),
            format!(
                "---\nsession_id: {}\n---\nAnother session\n",
                Uuid::new_v4()
            ),
        ] {
            fs::write(&first, &replacement).unwrap();
            separate(&mut sessions);
            assert_eq!(
                (
                    fs::read_to_string(&first).unwrap(),
                    sessions.separate.is_empty(),
                    sessions.notice().map(|notice| notice.words.as_str()),
                ),
                (
                    replacement,
                    true,
                    Some("Earlier/Copy.md no longer belongs to that session. Nothing was changed."),
                ),
                "a stale copy choice leaves the replacement unchanged and records no result"
            );
            sessions.end_notice();
        }
        fs::write(&first, &before).unwrap();
        separate(&mut sessions);
        let ticket = sessions
            .separate
            .newest_first(dir.path())
            .next()
            .unwrap()
            .ticket_for_caller_test();
        let later = sessions.separate.record_ticketed(kept::Separate::new(
            sessions.page().root,
            id,
            undo.clone(),
        ));
        let frame = PaneFrame::new();
        let mut messages = Messages::new();
        sessions.kept_lines(&frame, &Book::default(), &mut messages);
        let lines = messages.into_plain();
        assert_eq!(
            lines
                .iter()
                .filter_map(|line| line.undo.as_ref().map(|undo| undo.label.as_str()))
                .collect::<Vec<_>>(),
            ["Undo separate Copy.md", "Undo separate Earlier/Copy.md"],
            "Both session copies have distinct Undo labels in newest-first order"
        );
        let stale = lines[1].press_undo().unwrap().ticket.unwrap();
        let first_saved = fs::read(&first).unwrap();
        sessions.folder = Some(elsewhere.path().into());
        let _ = sessions.kept_press(
            Press {
                id: SessionAct::UndoIdentity,
                ticket: Some(stale),
            },
            &mut Book::default(),
        );
        assert_eq!(
            fs::read(&first).unwrap(),
            first_saved,
            "A stale press leaves the first campaign untouched"
        );
        sessions.folder = Some(dir.path().into());
        sessions.refresh();
        sessions.select(Some(id));
        let reason = "Save or discard this draft to undo.";
        let lock_state = |sessions: &Sessions| {
            let mut messages = Messages::new();
            sessions.kept_lines(&frame, &Book::default(), &mut messages);
            let current = messages.into_plain();
            // Cancel also leaves its own Undo. Follow the two original tickets.
            let repair = |index: usize| {
                current
                    .iter()
                    .find(|line| line.ticket_order() == lines[index].ticket_order())
                    .unwrap()
            };
            let later = repair(0);
            (
                later
                    .undo
                    .as_ref()
                    .unwrap()
                    .lock
                    .reason()
                    .map(str::to_owned),
                later.press_undo().is_some(),
                repair(1).press_undo().is_some(),
            )
        };
        let blocked = (Some(reason.to_owned()), false, true);
        // The body is clean. Each details field can hold the only unsaved words.
        use super::gpui_facade::FormField;
        for (field, words) in [
            (FormField::Title, "New title"),
            (FormField::Number, "17"),
            (FormField::Date, "2026-"),
        ] {
            sessions.gv_edit_details();
            sessions.gv_form_set(field, words);
            let visible = lock_state(&sessions);
            sessions.leave_form();
            let parked = lock_state(&sessions);
            sessions.end_notice();
            let _ = sessions.kept_press(lines[0].press_undo().unwrap(), &mut Book::default());
            assert!(
                sessions
                    .notice()
                    .is_some_and(|notice| notice.words == reason)
                    && sessions.separate.get_by(&later).is_some()
                    && fs::read(&path).unwrap() == after,
                "A stale Undo keeps the session with parked details ({words})"
            );
            sessions.gv_edit_details();
            sessions.gv_form_cancel();
            assert!(
                visible == blocked
                    && parked == blocked
                    && lock_state(&sessions) == (None, true, true),
                "Unsent details block only their session until cancelled ({words})"
            );
        }
        sessions.end_notice();
        // A second name for the same bytes also works on a case-sensitive disk.
        let alias = dir.path().join("Alias.md");
        fs::hard_link(&path, &alias).unwrap();
        let saved_draft = sessions.draft.clone();
        sessions.draft = Some(Draft::open(&alias, id).unwrap());
        let draft = sessions.draft.as_mut().unwrap();
        draft.body.own(|words| words.push_str("Unsaved work"));
        draft.edited();
        let unsaved = draft.body.as_str().to_owned();
        let _ = sessions.kept_press(lines[0].press_undo().unwrap(), &mut Book::default());
        assert!(
            sessions
                .notice()
                .is_some_and(|notice| notice.words == reason)
                && sessions.separate.get_by(&later).is_some()
                && fs::read(&path).unwrap() == after
                && sessions.selected == Some(id)
                && sessions.draft.as_ref().unwrap().body.as_str() == unsaved,
            "A stale Undo explains the draft lock and keeps the session and ticket"
        );
        assert!(
            lock_state(&sessions) == blocked,
            "Only the open session waits for its draft through another path"
        );
        splat_campaign::file_batch::fail_folder_sync(true);
        let _ = sessions.kept_press(
            Press {
                id: SessionAct::UndoIdentity,
                ticket: Some(ticket),
            },
            &mut Book::default(),
        );
        splat_campaign::file_batch::fail_folder_sync(false);
        assert!(
            sessions
                .notice()
                .is_some_and(|notice| notice.words.contains("the system did not confirm it")),
            "Sessions reports a failed folder sync after Undo separate session"
        );
        assert_eq!(
            fs::read_to_string(first).unwrap(),
            before,
            "Undo reaches the first copy"
        );
        assert!(
            sessions.separate.get_by(&later).is_some() && fs::read(&path).unwrap() == after,
            "Undo of the earlier copy leaves the other copy and its ticket"
        );
        assert_eq!(
            (
                sessions.selected,
                sessions.draft.as_ref().map(|draft| draft.body.as_str())
            ),
            (Some(id), Some(unsaved.as_str())),
            "Undo of the earlier copy keeps the later selection and unsaved words"
        );
        // Leave the later file unchanged when the next selection flushes the draft.
        fs::remove_file(alias).unwrap();
        sessions.draft = saved_draft;
        for (filename, direct) in [("Direct.md", true), ("Switch.md", false)] {
            let edit = dir.path().join(filename);
            fs::write(&edit, &before).unwrap();
            let (saved_id, saved) =
                super::super::new_identity(dir.path(), None, &target(&edit)).unwrap();
            let note = super::super::note_identity(&edit, saved.written()).unwrap();
            let other = super::super::note_identity(&path, undo.written()).unwrap();
            sessions.refresh();
            let saved_ticket = sessions.separate.record_ticketed(kept::Separate::new(
                sessions.page().root,
                saved_id,
                saved,
            ));
            sessions.select(Some(note));
            let draft = sessions.draft.as_mut().unwrap();
            draft.body.own(|words| words.push_str("Saved work"));
            draft.edited();
            if direct {
                sessions.gv_save_note();
                sessions.follow_own_write();
            } else {
                sessions.select(Some(other));
            }
            assert!(
                sessions.separate.get_by(&saved_ticket).is_none(),
                "Saving {filename} ends the separation before a refresh"
            );
        }
        let here = sessions.page();
        sessions.open_campaign(None);
        // Another campaign shows none of it; the file keeps the new identity.
        assert!(
            sessions
                .separate
                .newest_first(&sessions.page().root)
                .next()
                .is_none()
        );
        assert!(sessions.separate.newest_first(&here.root).next().is_some());
        assert_eq!(fs::read(&path).unwrap(), after);
        fs::write(path, "Other words").unwrap();
        sessions.refresh();
        assert!(
            sessions.separate.is_empty(),
            "Refresh ends the separation after an outside edit"
        );
    }

    #[test]
    fn integrity_d16_a_same_named_world_note_keeps_ambiguous_links() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let path = dir.path().join("Session.md");
        fs::write(
            &path,
            format!("---\nsession_id: {id}\n---\n[[Ash Pack#Members]]\n"),
        )
        .unwrap();
        fs::write(
            dir.path().join("Ash Pack.md"),
            "# Ash Pack\nA place, not the group.",
        )
        .unwrap();
        let mut sessions = Sessions {
            campaign: Some(Campaign::local(Uuid::new_v4(), "Campaign", dir.path())),
            folder: Some(dir.path().into()),
            selected: Some(id),
            draft: Some(Draft::open(&path, id).unwrap()),
            ..Default::default()
        };
        sessions.rename_links("Ash Pack", "Cinder Pack");
        assert_eq!(
            sessions.draft.as_ref().unwrap().body.as_str(),
            "[[Ash Pack#Members]]\n"
        );
        assert!(sessions.rename_problem.is_some());
        fs::remove_file(dir.path().join("Ash Pack.md")).unwrap();
        sessions.rename_links("Ash Pack", "Cinder Pack");
        assert_eq!(
            sessions.draft.as_ref().unwrap().body.as_str(),
            "[[Cinder Pack#Members]]\n"
        );
    }

    /// Round 26 FM5: a moved or gone note is a warning in the header and the rail, as its
    /// banner is. A failed write, which looks the same in words, stays an error.
    #[test]
    fn a_moved_note_warns_and_a_failed_write_stays_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Session 1.md");
        fs::write(&path, "# Session 1\n").unwrap();
        let mut draft = Draft::without_id(&path).unwrap();
        draft.state = DraftState::MISSING;
        let moved = Sessions::note_save_status(&draft);
        assert_eq!(
            (moved.icon, moved.word, moved.color),
            (icons::WARN, "Not saved", colors().document.external)
        );
        draft.state = DraftState::Failed(splat_content_ui::note_draft::Failure::Write(
            "This file is read only.".into(),
        ));
        let failed = Sessions::note_save_status(&draft);
        assert_eq!(
            (failed.icon, failed.word, failed.color),
            (icons::ERROR, "Not saved", colors().document.invalid)
        );
    }

    impl Sessions {
        // Single-event fixtures use the most recent update in this folder.
        fn link_update(&self) -> Option<&kept::LinkUpdate> {
            self.link_updates
                .newest_first(self.folder.as_deref().unwrap_or_else(|| Path::new("")))
                .next()
                .map(|shown| shown.value())
        }

        /// Tests: how many notes the page's link update would put back (`None`: no Undo).
        fn link_writes(&self) -> Option<usize> {
            let update = self.link_update()?;
            update.writes().map(|writes| writes.as_slice().len())
        }

        /// Tests: the Undo of the page's link update, pressed on its line, and the typed
        /// refusal it kept on the result.
        fn undo_links(&mut self) -> Option<LinkUndoRefused> {
            let line = self.link_updates.get(&self.link_update()?.owner)?;
            let ticket = line.ticket_for_caller_test();
            self.undo_link_update(&ticket)
        }
    }

    #[test]
    fn link_update_checks_only_the_written_note_on_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        let note = create_note(
            dir.path(),
            &NewNote {
                number: 1,
                title: "",
                date: "2026-11-03",
                campaign: "Test",
                template: &format!("Original words. [[Timeline#^{id}|Long rest]]"),
            },
        )
        .unwrap();
        let original = fs::read(&note.path).unwrap();
        book.events_mut()[0].title = "Rest at the mill".into();
        book.touch();
        // A link update holds no Undo without a note it wrote (`kept::LinkWrites`).
        assert!(kept::LinkWrites::new(Vec::new()).is_none());
        let mut sessions = Sessions {
            notes: crate::design::memo::Revised::new(
                std::iter::once(note.clone())
                    .chain((2..=1500).map(|number| Note {
                        id: Uuid::new_v4(),
                        path: dir.path().join(format!("{number}.md")),
                        number,
                        ..note.clone()
                    }))
                    .collect(),
            ),
            ..Default::default()
        };
        let draft = Draft::open(&note.path, note.id).unwrap();
        let updated = updated_event_links(&draft.body, &book).0;
        sessions.update_event_link_notes(&id, vec![(draft, updated)], "Rest at the mill".into());
        let day = book.add(Kind::Day, None);
        let second = create_note(
            dir.path(),
            &NewNote {
                number: 2,
                title: "",
                date: "2026-11-04",
                campaign: "Test",
                template: &format!("[[Timeline#^{day}|Day 1]]"),
            },
        )
        .unwrap();
        let update_day = || {
            let draft = Draft::open(&second.path, second.id).unwrap();
            let next = draft.body.as_str().replace("|Day 1]]", "|Day 2]]");
            vec![(draft, next)]
        };
        let stale = update_day();
        let mut outside = fs::read_to_string(&second.path).unwrap();
        outside.push_str("An outside edit.\n");
        fs::write(&second.path, &outside).unwrap();
        sessions.update_event_link_notes(&day, stale, "Day 2".into());
        let frame = design::outcome::PaneFrame::new();
        assert!(
            sessions.event_link_line(&id, &frame, ()).is_some(),
            "a refusal on Day keeps the rest’s Undo"
        );
        assert!(
            sessions.event_link_problem(&day).is_some(),
            "Day keeps its refusal"
        );
        sessions.update_event_link_notes(&day, update_day(), "Day 2".into());
        super::NOTE_READS.set(0);
        for _ in 0..5 {
            let frame = design::outcome::PaneFrame::new();
            let _line = sessions.event_link_line(&id, &frame, ());
            let _problem = sessions.event_link_problem(&id);
            let _offer = sessions.shown_link_offer(&book, &id);
        }
        let draws = super::NOTE_READS.get();
        let ticket = sessions
            .shown_link_update(&id)
            .expect("a second write keeps the rest’s Undo")
            .ticket_for_caller_test();
        sessions.undo_event_link_update(ticket);
        assert_eq!(
            fs::read_to_string(&second.path).unwrap(),
            outside.replace("|Day 1]]", "|Day 2]]"),
            "Undo of the rest leaves Day updated"
        );
        assert_eq!(
            (
                draws,
                super::NOTE_READS.get(),
                fs::read(&note.path).unwrap()
            ),
            (0, 1, original)
        );
    }

    #[test]
    fn event_link_updates_save_and_undo_as_one_batch_without_overwriting_external_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        let body = format!(
            "## What happened\n\n[[Timeline#^{id}|Long rest]] and [[Timeline#^{id}|our rest]].\n"
        );
        let notes: Vec<_> = (1..=2)
            .map(|number| {
                create_note(
                    dir.path(),
                    &NewNote {
                        number,
                        title: "",
                        date: "2026-01-01",
                        campaign: "Test",
                        template: &body,
                    },
                )
                .unwrap()
            })
            .collect();
        let original: Vec<_> = notes
            .iter()
            .map(|note| fs::read(&note.path).unwrap())
            .collect();
        book.events_mut()[0].title = "Rest at the mill".into();
        book.touch();
        assert_eq!(
            updated_event_links(&format!("| [[Timeline#^{id}\\|Long rest]] |\n"), &book).0,
            format!("| [[Timeline#^{id}\\|Rest at the mill]] |\n"),
            "a link in a table keeps its escaped bar"
        );
        // Merely renaming never writes a note.
        for (note, before) in notes.iter().zip(&original) {
            assert_eq!(fs::read(&note.path).unwrap(), *before);
        }
        let changes = notes
            .iter()
            .map(|note| {
                let draft = Draft::open(&note.path, note.id).unwrap();
                let (updated, count) = updated_event_links(&draft.body, &book);
                assert_eq!(count, 1);
                (draft, updated)
            })
            .collect();
        let title = || "Rest at the mill".to_owned();
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, changes, title());
        assert_eq!(sessions.link_writes(), Some(2));
        for note in &notes {
            let saved = fs::read_to_string(&note.path).unwrap();
            assert!(saved.contains("|Rest at the mill]]") && saved.contains("|our rest]]"));
        }
        assert_eq!(sessions.undo_links(), None);
        assert!(sessions.link_update().is_none());
        for (note, before) in notes.iter().zip(&original) {
            assert_eq!(fs::read(&note.path).unwrap(), *before);
        }
        // An external edit after the preview cannot be overwritten by accepting it.
        let draft = Draft::open(&notes[0].path, notes[0].id).unwrap();
        let updated = updated_event_links(&draft.body, &book).0;
        let outside = format!(
            "{}External edit.\n",
            fs::read_to_string(&notes[0].path).unwrap()
        );
        fs::write(&notes[0].path, &outside).unwrap();
        sessions.update_event_link_notes(&id, vec![(draft, updated)], title());
        assert_eq!(fs::read_to_string(&notes[0].path).unwrap(), outside);
        assert_eq!(sessions.link_writes(), None);
        // Review of PR 255, item 4: a blocked second target stops the whole update. First the
        // second note's open draft is in conflict, then its file changed after the preview.
        for (note, before) in notes.iter().zip(&original) {
            fs::write(&note.path, before).unwrap();
        }
        let prepare = || -> Vec<(Draft, String)> {
            notes
                .iter()
                .map(|note| {
                    let draft = Draft::open(&note.path, note.id).unwrap();
                    let updated = updated_event_links(&draft.body, &book).0;
                    (draft, updated)
                })
                .collect()
        };
        // The first write was published even if its folder could not be
        // confirmed. Keep the warning and the exact Undo for every publication.
        splat_campaign::file_batch::fail_folder_sync(true);
        sessions.update_event_link_notes(&id, prepare(), title());
        splat_campaign::file_batch::fail_folder_sync(false);
        let receipt = (
            sessions.link_writes(),
            sessions
                .event_link_problem(&id)
                .is_some_and(|why| why.contains("did not confirm")),
        );
        sessions.undo_links();
        assert_eq!(
            (
                receipt,
                fs::read(&notes[0].path).unwrap(),
                fs::read(&notes[1].path).unwrap()
            ),
            ((Some(2), true), original[0].clone(), original[1].clone()),
            "folder warnings keep the link update and its Undo"
        );
        let mut changes = prepare();
        changes[1].0.conflict_with_followed();
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, changes, title());
        for (note, before) in notes.iter().zip(&original) {
            assert_eq!(fs::read(&note.path).unwrap(), *before);
        }
        let blocked = |sessions: &Sessions| {
            sessions
                .link_update()
                .is_some_and(|update| matches!(update.state, kept::LinkState::Blocked(_)))
        };
        assert!(blocked(&sessions));
        let changes = prepare();
        let outside = format!(
            "{}External edit.\n",
            fs::read_to_string(&notes[1].path).unwrap()
        );
        fs::write(&notes[1].path, &outside).unwrap();
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, changes, title());
        assert_eq!(fs::read(&notes[0].path).unwrap(), original[0]);
        assert_eq!(fs::read_to_string(&notes[1].path).unwrap(), outside);
        assert!(blocked(&sessions));
        // Re-check 2 of PR 255. Note A sits beside the others, note B in its own folder.
        use std::os::unix::fs::PermissionsExt;
        for (note, before) in notes.iter().zip(&original) {
            fs::write(&note.path, before).unwrap();
        }
        let folder_b = dir.path().join("Folder B");
        fs::create_dir(&folder_b).unwrap();
        let note_a = notes[0].path.clone();
        let note_b = folder_b.join(notes[1].path.file_name().unwrap());
        fs::rename(&notes[1].path, &note_b).unwrap();
        let open = |path: &std::path::Path| {
            let text = fs::read_to_string(path).unwrap();
            let id = crate::sessions::parse_note(path, &text).unwrap().id;
            let draft = Draft::open(path, id).unwrap();
            let updated = updated_event_links(&draft.body, &book).0;
            (draft, updated)
        };
        let temporary_files = || -> Vec<String> {
            [dir.path(), folder_b.as_path()]
                .iter()
                .flat_map(|folder| fs::read_dir(folder).unwrap().flatten())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".tmp"))
                .collect()
        };
        // (a) After A is written, B is written outside. B is refused; A's result, error and
        // Undo stay, also through the expiry.
        let b_outside = format!(
            "{}Written outside.\n",
            String::from_utf8_lossy(&original[1])
        );
        let b_path = note_b.clone();
        let b_text = b_outside.clone();
        super::AFTER_LINK_WRITE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |written: &std::path::Path| {
                if written.file_name() != b_path.file_name() {
                    fs::write(&b_path, &b_text).unwrap();
                }
            }));
        });
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, vec![open(&note_a), open(&note_b)], title());
        super::AFTER_LINK_WRITE.with(|hook| *hook.borrow_mut() = None);
        assert_eq!(fs::read_to_string(&note_b).unwrap(), b_outside);
        let a_written = fs::read_to_string(&note_a).unwrap();
        assert!(a_written.contains("|Rest at the mill]]"));
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        assert_eq!(sessions.link_writes(), Some(1));
        let problem = sessions
            .event_link_problem(&id)
            .unwrap_or_default()
            .to_owned();
        let a_name = note_a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(problem.contains(&a_name), "{problem}");
        // (d) While that result is held, with the notes listed, a frame away from Timeline
        // reads no note.
        sessions.notes = crate::design::memo::Revised::new(crate::sessions::list_notes(dir.path()));
        assert!(!sessions.notes.is_empty());
        super::NOTE_READS.with(|reads| reads.set(0));
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        assert_eq!(super::NOTE_READS.get(), 0);
        // (b) A is replaced by a note with another session id and the same words. Undo refuses
        // it, names it, and leaves it byte for byte.
        let replaced = a_written.replace(&notes[0].id.to_string(), &Uuid::new_v4().to_string());
        assert_ne!(replaced, a_written);
        fs::write(&note_a, &replaced).unwrap();
        let refused = sessions.undo_links();
        assert_eq!(fs::read_to_string(&note_a).unwrap(), replaced);
        // Lane N0: the typed cause of each refusal, which also gives its tone (R41).
        use design::results::{Cause, File, Name, Recovery, Step};
        let replaced_in_a = |refused: Option<LinkUndoRefused>| {
            refused.is_some_and(|refused| {
                refused.cause == Cause::Replaced(File::SessionNote)
                    && refused.within.as_str() == "Session 1"
            })
        };
        assert!(replaced_in_a(refused.clone()), "{refused:?}");
        // (e) Re-check 3: A holds the written bytes again, and is replaced right before Undo
        // reads it. Undo refuses the replacement and names A.
        fs::write(&note_a, &a_written).unwrap();
        let a_path = note_a.clone();
        let swap = replaced.clone();
        super::BEFORE_UNDO_READ.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |_: &std::path::Path| {
                fs::write(&a_path, &swap).unwrap();
            }));
        });
        let refused = sessions.undo_links();
        super::BEFORE_UNDO_READ.with(|hook| *hook.borrow_mut() = None);
        assert_eq!(fs::read_to_string(&note_a).unwrap(), replaced);
        assert!(replaced_in_a(refused.clone()), "{refused:?}");
        // (c) After A is written, B's folder takes no new file. B is not written, A's result
        // stays, and no temporary file is left in either folder.
        fs::write(&note_a, &original[0]).unwrap();
        fs::write(&note_b, &original[1]).unwrap();
        let locked = folder_b.clone();
        super::AFTER_LINK_WRITE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |_: &std::path::Path| {
                fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
            }));
        });
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, vec![open(&note_a), open(&note_b)], title());
        super::AFTER_LINK_WRITE.with(|hook| *hook.borrow_mut() = None);
        let left = temporary_files();
        fs::set_permissions(&folder_b, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(left, Vec::<String>::new());
        assert_eq!(fs::read(&note_b).unwrap(), original[1]);
        assert!(
            fs::read_to_string(&note_a)
                .unwrap()
                .contains("|Rest at the mill]]")
        );
        assert_eq!(sessions.link_writes(), Some(1));
        // Re-check 3: the retry writes B. The old "only A" warning ends, and Undo now puts back
        // only B; A keeps its links.
        let a_linked = fs::read(&note_a).unwrap();
        sessions.update_event_link_notes(&id, vec![open(&note_b)], title());
        assert!(
            sessions.event_link_problem(&id).is_none(),
            "{:?}",
            sessions.event_link_problem(&id)
        );
        assert!(
            fs::read_to_string(&note_b)
                .unwrap()
                .contains("|Rest at the mill]]")
        );
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        assert_eq!(sessions.link_writes(), Some(1));
        assert_eq!(sessions.undo_links(), None);
        assert_eq!(fs::read(&note_b).unwrap(), original[1]);
        assert_eq!(fs::read(&note_a).unwrap(), a_linked);
        assert!(sessions.link_update().is_none());
        // (f) Review of PR 459, item 4 (the M7 caller map): a partial Undo whose failure is a
        // save, not an edit. A and B are written; then B's folder takes no new file, and B
        // itself does not change. Undo puts A back; B's save fails, so B stays byte for byte as
        // the update wrote it, and only B's Undo waits. B was not edited: its typed cause is
        // `Cause::NotSaved(File::SessionNote)`, an error, never `Cause::EditedSince` (lane N0).
        fs::write(&note_a, &original[0]).unwrap();
        fs::write(&note_b, &original[1]).unwrap();
        let mut sessions = Sessions {
            folder: Some(dir.path().to_path_buf()),
            notes: crate::design::memo::Revised::new(vec![
                notes[0].clone(),
                Note {
                    path: note_b.clone(),
                    ..notes[1].clone()
                },
            ]),
            ..Default::default()
        };
        let offer = sessions.event_link_offer(&book, &id).expect("link offer");
        sessions.accept_event_link_offer(offer);
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        assert_eq!(sessions.link_writes(), Some(2));
        let owner = sessions.linked_event(&id);
        let result = sessions.link_updates.get(&owner).unwrap();
        let ticket = result.ticket_for_caller_test();
        let stale_ticket = result.ticket_for_caller_test();
        let b_written = fs::read(&note_b).unwrap();
        assert_ne!(b_written, original[1], "the update wrote B");
        fs::set_permissions(&folder_b, fs::Permissions::from_mode(0o555)).unwrap();
        sessions.undo_event_link_update(ticket);
        let left = temporary_files();
        let refusal = sessions
            .link_updates
            .get(&owner)
            .and_then(|shown| shown.refusal().cloned());
        let _ = sessions.event_link_line(&id, &design::outcome::PaneFrame::new(), ());
        fs::set_permissions(&folder_b, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(left, Vec::<String>::new());
        assert_eq!(fs::read(&note_a).unwrap(), original[0], "A is put back");
        assert_eq!(
            fs::read(&note_b).unwrap(),
            b_written,
            "B did not change: no edit is the cause"
        );
        let waiting: Option<Vec<_>> = sessions
            .link_update()
            .and_then(kept::LinkUpdate::writes)
            .map(|writes| {
                writes
                    .as_slice()
                    .iter()
                    .map(|write| write.before.path.clone())
                    .collect()
            });
        assert_eq!(
            waiting,
            Some(vec![note_b.clone()]),
            "only B's Undo waits after the next expiry check"
        );
        // Lane N0 (n0-link-undo-cause): B's folder took no file, an error with its own cause,
        // words and tone, never `EditedSince`.
        let refusal = refusal.expect("B's Undo is refused");
        let expected = LinkUndoRefused {
            within: Name::new("Session 2").unwrap(),
            cause: Cause::NotSaved(File::SessionNote),
            recovery: Recovery::First(Step::Check(File::SessionNote)),
        }
        .refusal("Rest at the mill");
        assert_eq!(refusal, expected);
        assert_eq!(
            (refusal.words().as_str(), refusal.tone()),
            (
                "The links to Rest at the mill were not put back in Session 2. The session note \
                 could not be saved. Check the session note first.",
                Tone::Error
            ),
            "n0-link-undo-cause: a locked folder"
        );
        let result = sessions.link_updates.get(&owner).unwrap();
        assert_eq!(result.refusal(), Some(&refusal));
        sessions.undo_event_link_update(result.ticket_for_caller_test());
        assert_eq!(fs::read(&note_a).unwrap(), original[0]);
        assert_eq!(fs::read(&note_b).unwrap(), original[1], "retry restores B");
        assert!(sessions.link_updates.get(&owner).is_none());

        let offer = sessions
            .event_link_offer(&book, &id)
            .expect("new link offer");
        sessions.accept_event_link_offer(offer);
        sessions.undo_event_link_update(stale_ticket);
        assert_eq!(
            fs::read(&note_b).unwrap(),
            b_written,
            "stale Undo leaves B alone"
        );
        assert_eq!(sessions.link_writes(), Some(2));
        // Review A item 3: the update is this folder's (A). The DM changes the session folder to
        // B, then switches campaign: the switch ends every link update, so A shows none.
        let a = sessions.folder.clone();
        sessions.folder = Some(dir.path().join("B"));
        sessions.open_campaign(None);
        sessions.folder = a;
        assert!(sessions.link_updates.get(&owner).is_none());
        // (g) Lane N0: B is the open note, and its file changes outside Splat after the update.
        // Undo puts A back; B's save finds the outside change and keeps it: a conflict, a
        // warning, never `EditedSince`.
        fs::write(&note_a, &original[0]).unwrap();
        fs::write(&note_b, &original[1]).unwrap();
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, vec![open(&note_a), open(&note_b)], title());
        assert_eq!(sessions.link_writes(), Some(2));
        sessions.draft = Some(Draft::open(&note_b, notes[1].id).unwrap());
        let b_outside = format!("{}Written outside.\n", fs::read_to_string(&note_b).unwrap());
        fs::write(&note_b, &b_outside).unwrap();
        let refused = sessions.undo_links().expect("B's Undo is refused");
        assert_eq!(fs::read(&note_a).unwrap(), original[0], "A is put back");
        assert_eq!(fs::read_to_string(&note_b).unwrap(), b_outside);
        assert_eq!(refused.cause, Cause::Conflict(File::SessionNote));
        let refusal = refused.refusal("Rest at the mill");
        assert_eq!(
            (refusal.words().as_str(), refusal.tone()),
            (
                "The links to Rest at the mill were not put back in Session 2. The session note \
                 has unsaved words, and its file changed on disk. Choose which words to keep in \
                 the session note first.",
                Tone::Warning
            ),
            "n0-link-undo-cause: an outside change of the open B"
        );
        // Issue #569: renamed to a blank title, the offer (and so its result, `Links now say …`,
        // and a refused Undo) names the links' own words, the reference label, never “”.
        fs::write(
            &note_a,
            format!(
                "---\nsession_id: {}\n---\n## What happened\n\n[[Timeline#^{id}|Rest at the mill]]\n",
                notes[0].id
            ),
        )
        .unwrap();
        book.events_mut()[0].title = String::new();
        book.touch();
        let sessions = Sessions {
            notes: crate::design::memo::Revised::new(vec![Note {
                path: note_a.clone(),
                ..notes[0].clone()
            }]),
            ..Default::default()
        };
        let offer = sessions
            .event_link_offer(&book, &id)
            .expect("a blank title still offers to update the links");
        let label = timeline::reference_label(&book.events()[0], 0);
        assert!(!label.is_empty(), "the reference label is never blank");
        assert_eq!(offer.title, label, "the offer names the links' words");
    }

    /// #597: the page's notice is one entry of its store. A newer notice replaces the older one
    /// (also its arrived flag), and a success about one session ends when the DM moves on in
    /// that session, never in another.
    #[test]
    fn the_page_notice_is_one_entry_of_its_store() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut sessions = Sessions {
            folder: Some(folder.path().to_path_buf()),
            ..Sessions::default()
        };
        let notice = |sessions: &Sessions| {
            sessions
                .notice()
                .map(|notice| (notice.tone, notice.words.clone(), notice.session))
        };
        sessions.say_arrived(Tone::Success, "“Session 1” is processed.".into(), Some(a));
        assert!(
            sessions.notice_arrived(),
            "a job's notice arrived by itself"
        );
        sessions.say(Tone::Error, "Not saved.".into(), None);
        assert_eq!(
            notice(&sessions),
            Some((Tone::Error, "Not saved.".to_owned(), None)),
            "n0-notice-one-entry: the newer notice replaces the older"
        );
        assert!(
            !sessions.notice_arrived(),
            "n0-notice-one-entry: the newer notice is the page's, not the job's"
        );
        sessions.say(Tone::Success, "Recording deleted.".into(), Some(a));
        sessions.selected = Some(b);
        sessions.clear_success();
        assert!(notice(&sessions).is_some(), "another session keeps it");
        sessions.selected = Some(a);
        sessions.clear_success();
        assert_eq!(notice(&sessions), None, "its own session ends it");
    }

    #[test]
    fn event_link_update_changes_old_titles_and_keeps_custom_aliases() {
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        book.events_mut()[0].title = "Rest at the mill".into();
        book.renamed_links
            .insert(id.clone(), vec!["Long rest".into()]);
        let original = format!(
            "## What happened\n\n[[Timeline#^{id}|Long rest]] and [[Timeline#^{id}|Long rest]].\n[[Timeline#^{id}|our rest]]\n"
        );
        let (updated, count) = updated_event_links(&original, &book);
        assert_eq!(count, 2);
        assert_eq!(updated.matches("|Rest at the mill]]").count(), 2);
        assert!(updated.contains("|our rest]]"));
        assert_eq!(updated_event_links(&updated, &book).1, 0);
    }

    #[test]
    fn recap_uses_prose_and_skips_link_only_lines() {
        // The recap's list of recorded events keeps a fight that went on in the session.
        let (first, later) = (Uuid::new_v4(), Uuid::new_v4());
        let mut book = Book::default();
        let id = book.add(Kind::Encounter, Some(first));
        let fight = book.events_mut().iter_mut().find(|e| e.id == id).unwrap();
        fight.title = "Bridge Ambush".to_owned();
        let run = Uuid::new_v4();
        fight.run = Some(run);
        fight.record_play(Some(later), 1);
        assert_eq!(recorded_events(&book, first), ["- Bridge Ambush"]);
        assert_eq!(
            recorded_events(&book, later),
            ["- Bridge Ambush"],
            "a fight that went on in the later session is in its recap input"
        );
        // While the fight is open, a delete refuses each session its event is in: the one it
        // started in and the one it went on in (the same `Event::is_in` as the recap's).
        let sessions = Sessions {
            open_run_id: Some(run),
            ..Sessions::default()
        };
        for session in [first, later] {
            assert!(
                sessions.delete_blocked(&book, session).is_some(),
                "an open fight's session is not deleted"
            );
        }
        assert_eq!(sessions.delete_blocked(&book, Uuid::new_v4()), None);
        let body = "## Recap of last time\n\n## What happened\n\n- [[Timeline#^t-rest|Long rest]]\n\nWe reached the mill.\n";
        let none = || None;
        assert_eq!(
            recap_preview(body, none).as_deref(),
            Some("We reached the mill.")
        );
        assert_eq!(
            recap_preview("## What happened\n- [[Bridge]]\n", none),
            None
        );
        let marked = "**The last boat** left [port](gate.md) with [[Mara Vale|Mara]] and a *key*.";
        let expected = Some("The last boat left port with Mara and a key.");
        assert_eq!(recap_preview(marked, none).as_deref(), expected);
        assert_eq!(
            recap_preview("", || Some(marked.to_owned())).as_deref(),
            expected
        );
        let notes = format!("## What happened\n{marked}");
        assert_eq!(recap_preview(&notes, none).as_deref(), expected);
        assert_eq!(
            written_prose(&crate::sessions::headings(&notes)),
            Some(plain_links(marked))
        );
        // A secret is the DM's: not the next session's `Last time`, not the outside service's.
        let secret = "## Secrets and clues\n\nThe miller hid the key.\n\n## What happened\n\n";
        assert_eq!(recap_preview(secret, none), None, "a secret is no recap");
        let context = recording_context("Session 1", secret, &["- Bridge Ambush".into()]);
        assert!(
            !context.contains("miller") && context.contains("- Bridge Ambush"),
            "a secret is not sent out: {context}"
        );
        // One rule for the heading: a blank after its text is the same heading, so the Notes
        // panel and the recap both take the first.
        let doubled = "## What happened \nThe heron slept.\n\n## What happened\nThe kite flew.\n";
        let start = crate::sessions::notes_part_start(doubled);
        assert_eq!(start, 0);
        assert_eq!(
            recap_preview(doubled, none).as_deref(),
            Some("The heron slept.")
        );
        let deeper =
            "Plan.\n\n### What happened ###\nThe heron slept.\n\n## What happened later\nNo.\n";
        assert_eq!(crate::sessions::notes_part_start(deeper), "Plan.\n\n".len());
        assert_eq!(
            recap_preview(deeper, none).as_deref(),
            Some("The heron slept."),
            "the recap finds the heading by the one rule"
        );
        // A `#` line in a code block is no heading, so the section goes on past it; a setext
        // heading is one.
        let fenced = "## What happened\n\nA puzzle read:\n\n```\n# Read the dial\n```\n\nThe dial broke.\n\n## Open threads\nWho?\n";
        let read = recap_preview(fenced, none).unwrap();
        assert!(
            read.contains("The dial broke.") && !read.contains("Who?"),
            "{read}"
        );
        assert_eq!(
            recap_preview("What happened\n---\nThe heron slept.\n", none).as_deref(),
            Some("The heron slept.")
        );
        // #990: the heading as the Reader shows it, inline marks or a no-break space and all.
        for heading in ["## **What happened**", "## What\u{a0}happened"] {
            let marked = format!("Plan.\n\n{heading}\nThe heron slept.\n\n## Open threads\nWho?\n");
            assert_eq!(
                recap_preview(&marked, none).as_deref(),
                Some("The heron slept."),
                "{heading:?}"
            );
        }
        // A line in a code block is never the line: not under `What happened`, not after it.
        assert_eq!(
            recap_preview("## What happened\n\n```\nNorth signal\n```\n", none),
            None
        );
        assert_eq!(
            recap_preview("```\nNorth signal\n```\n\nWe rode.\n", none).as_deref(),
            Some("We rode.")
        );
        // Every plan and every older recap is left out, not only the first.
        let twice = "## Plan for tonight\n\n- [ ] Meet Wren\n\n## What happened\n\n\
                     ## Plan for tonight\n\n- [ ] Ring the bell\n\n## Recap of last time\n\nWe won.\n\n\
                     ## Recap of last time\n\nWe lost.\n\n## Open threads\n\nThe ferry is gone.\n";
        assert_eq!(
            recap_preview(twice, none).as_deref(),
            Some("The ferry is gone."),
            "an unplayed plan is never the Last time line"
        );
        // Row 16: `What happened` first, as carry-over reads it, then the processed recap.
        let both = "## Recap of last time\nWe won.\n\n## What happened\nWe ran.";
        assert_eq!(recap_preview(both, none).as_deref(), Some("We ran."));
        let processed = || Some("The wolves came.".to_owned());
        assert_eq!(recap_preview(both, processed).as_deref(), Some("We ran."));
        let recap_only = "## Recap of last time\nWe won.\n\n## What happened\n";
        assert_eq!(
            recap_preview(recap_only, processed).as_deref(),
            Some("The wolves came.")
        );
        // With neither, the note's first written line, never its title, date, older recap or plan.
        let template = "# Session 1: The Road\n\n2026-01-01, Emberfall\n\n## Recap of last time\n\nWe won.\n\n\
                        ## Plan for tonight\n\n- [ ] Meet [[Hobb]]\n\n## What happened\n\n## Open threads\n\n\
                        - [ ] The miller Hobb told the party about the toll.\n";
        // The Last time line reads the note without its own title and date, as the editor does.
        let note = Note {
            id: uuid::Uuid::nil(),
            number: 1,
            title: "The Road".into(),
            date: "2026-01-01".into(),
            path: PathBuf::from("Session 1.md"),
            also: Vec::new(),
        };
        let preview = |text: &str, campaign: &str| {
            recap_preview(without_own_heading(text, &note, campaign), none)
        };
        assert_eq!(
            preview(template, "Emberfall").as_deref(),
            Some("The miller Hobb told the party about the toll.")
        );
        assert_eq!(recap_preview(recap_only, none), None);
        // Words before any section are written words too (review of PR 277, finding 4).
        assert_eq!(
            preview(
                "# Session 1: The Road\n\n2026-01-01, Marches\n\nWe found the missing ferry.\n",
                "Marches"
            )
            .as_deref(),
            Some("We found the missing ferry.")
        );
    }

    fn bridge_ambush() -> PlanFight {
        PlanFight::unprepared(uuid::Uuid::nil(), "Bridge Ambush".into(), String::new())
    }

    fn read_plan(
        body: &str,
        fights: &[PlanFight],
        groups: &[std::sync::Arc<crate::encounter_run::RunGroup>],
        beside: bool,
    ) -> String {
        let model = plan::PlanModel::build(body, fights, groups, None);
        compact_plan_for_reading(body, fights, groups, &model.scene_lines(), beside)
    }

    #[test]
    fn read_plan_summary_compacts_repeated_fights_and_keeps_surrounding_text() {
        let fights = [bridge_ambush()];
        let source = "## Plan for tonight\n\n- [[Bridge Ambush]]\n- [[Bridge Ambush]]\n\n## What happened\n\nWe crossed the bridge.\n";
        let compact = read_plan(source, &fights, &[], true);
        assert!(!compact.contains("Plan for tonight"));
        assert!(!compact.contains("[[Bridge Ambush]]"));
        assert!(compact.contains("We crossed the bridge."));
        let tab = read_plan(source, &fights, &[], false);
        assert!(tab.contains("2 fights, in the plan"));
        assert!(!tab.contains("at left"));
        let empty = source.replace("We crossed the bridge.", "");
        let read = read_plan(&empty, &fights, &[], true);
        assert!(!has_written_text(
            &super::super::headings(&read),
            0..read.len()
        ));
        let repeated = format!(
            "## Recap of last time\n\n- [[Bridge Ambush]]\n- [[Bridge Ambush]]\n\n{source}"
        );
        let compact = read_plan(&repeated, &fights, &[], true);
        assert_eq!(compact.matches("[[Bridge Ambush]]").count(), 2);
        assert!(compact.starts_with("## Recap of last time\n\n- [[Bridge Ambush]]"));
        // Reading a repeated plan heading must keep the surrounding prose and find
        // the same section that provided the links.
        let headings = "Keep the ferry.\n\n### Plan for tonight\n- [[Bridge Ambush]]\n\n## Plan for tonight\nAsk the guard.\n";
        let reading = read_plan(headings, &fights, &[], true);
        assert!(reading.contains("Keep the ferry.") && reading.contains("Ask the guard."));
        let mixed = source.replace("- [[Bridge Ambush]]\n\n##", "- Ask the ferryman.\n\n##");
        assert_eq!(read_plan(&mixed, &fights, &[], true), mixed);
    }

    #[test]
    fn iter_2_c_read_plan_compacts_groups_and_keeps_prose_and_unknown_links() {
        let group = crate::encounter_run::RunGroup::empty(
            Uuid::new_v4(),
            "Group.md".into(),
            "Ash Pack".into(),
        );
        let groups = [std::sync::Arc::new(crate::encounter_run::RunGroup {
            side: "enemies".into(),
            ..group
        })];
        let fights = [bridge_ambush()];
        for (links, count) in [
            ("- [[ash pack|The wolves]]", "1 group"),
            ("- [[Ash Pack]]\n- [[Bridge Ambush]]", "1 fight and 1 group"),
            ("- [[Ash Pack]]\n- [[Ash Pack]]", "1 group"),
            // A scene is a row beside the note too (T12.10).
            (
                "- [[Bridge Ambush]]\n- [ ] [[Captain Varra]]\n- [x] The miller is the informer\n- [[Ash Pack]]",
                "1 fight, 1 group and 2 scenes",
            ),
            ("- [ ] Meet Hobb", "1 scene"),
        ] {
            let source = format!(
                "## Plan for tonight\n\n{links}\n\n## What happened\n\nWe reached the mill.\n"
            );
            let compact = read_plan(&source, &fights, &groups, true);
            assert!(!compact.contains("Plan for tonight"));
            assert!(compact.contains("We reached the mill."));
            assert!(
                read_plan(&source, &fights, &groups, false)
                    .contains(&format!("{count}, in the plan"))
            );
        }
        for lines in [
            "- [[Ash Pack]]\nAsk the ferryman.",
            "- [[Unknown group]]",
            "- [[Ash Pack]] extra words",
            // A nested task line is not a scene, and a task line with a fight is not hidden.
            "- [ ] Meet Hobb\n  - [ ] Bring the coin",
            "- [ ] Meet Hobb\n  - [ ] Meet Hobb",
            "- [ ] [[Bridge Ambush]]",
        ] {
            let source = format!("## Plan for tonight\n\n{lines}\n");
            assert_eq!(read_plan(&source, &fights, &groups, true), source);
        }
    }

    #[test]
    fn read_view_keeps_inline_note_and_event_links() {
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        book.events_mut()[0].title = "Rest at the mill".into();
        let source =
            format!("A [[Bridge Ambush]] before [[Timeline#^{id}|Old name]].\n\n![[map.png]]");
        let raw = words_to_read(&source);
        assert_eq!(
            raw.trim(),
            source,
            "the reader resolves links in the source note"
        );
        let rendered = crate::world::with_links(&raw, &Default::default());
        assert!(rendered.contains("[Bridge Ambush](<splat-note:Bridge Ambush>)"));
        assert!(rendered.contains(&format!("[Old name](<splat-note:Timeline#^{id}>)")));

        let body = "## Ambush\n\n## Ambush\n\nWait at the ford.\n";
        let excerpt = crate::lookup::panel_view::Excerpt {
            text: words_to_read(body).into(),
            at: "## ".len(),
        };
        assert_eq!(
            excerpt_source(body, &excerpt),
            body.rfind("Ambush"),
            "the jump skips the empty heading with the same name"
        );
        assert_eq!(
            excerpt_source("## Ambush\n\nA new plan.\n", &excerpt),
            None,
            "a changed passage cannot receive the old jump"
        );
    }

    /// W14's one test for the session being played. Its callers are the Log stamp
    /// (`current_link`) and the party bar, and each gives the same answer in each case.
    #[test]
    fn the_session_being_played_is_one_test_for_the_log_stamp_and_the_party_bar() {
        let dir = tempfile::tempdir().unwrap();
        let note = |date: &str| Note {
            id: Uuid::new_v4(),
            number: 3,
            title: String::new(),
            date: date.to_owned(),
            path: dir.path().join("Session 3.md"),
            also: Vec::new(),
        };
        let link = Some("[[Session 3]]".to_owned());
        // (case, the current note's date, a fight open, a recording live, played)
        let cases = [
            ("dated today", Some("2026-05-10"), false, false, false),
            (
                "dated before today",
                Some("2026-05-09"),
                false,
                false,
                false,
            ),
            (
                "prep for a later date",
                Some("2026-05-17"),
                false,
                false,
                false,
            ),
            (
                "a fight on an older note",
                Some("2026-05-09"),
                true,
                false,
                true,
            ),
            (
                "a recording on an older note",
                Some("2026-05-09"),
                false,
                true,
                true,
            ),
            ("a fight with no session note", None, true, false, true),
        ];
        for (case, date, fight, recording, played) in cases {
            let mut sessions = Sessions {
                today: Some("2026-05-10".to_owned()),
                notes: crate::design::memo::Revised::new(date.map(note).into_iter().collect()),
                run_open: fight,
                ..Sessions::default()
            };
            let current = sessions.current();
            let expected = match (played, current) {
                (false, _) => Played::No,
                (true, None) => Played::NoNote,
                (true, Some(id)) => Played::Session(id),
            };
            sessions.follow_fight(&Book::default());
            if recording {
                sessions.folder = Some(dir.path().to_owned());
                sessions
                    .begin_recording(current.unwrap(), crate::recording::Tool::Simulated, None)
                    .unwrap();
            }
            assert_eq!(sessions.played_session(), expected, "{case}");
            assert_eq!(sessions.party_bar_shows(), played, "{case}: the party bar");
            assert_eq!(
                sessions.current_link(),
                if played && current.is_some() {
                    link.clone()
                } else {
                    None
                },
                "{case}: the Log stamp"
            );
            // The DM's own choice moves only the bar.
            sessions.party_bar = Some(!played);
            assert_eq!(
                sessions.party_bar_shows(),
                !played,
                "{case}: the DM's choice"
            );
            assert_eq!(sessions.played_session(), expected, "{case}");
            sessions.party_bar = None;
            if current.is_some() && played {
                // Start with a cold index. Repeated draws share the first lookup.
                sessions.ids.forget();
                let scans = NOTE_SCANS.get();
                for _ in 0..3 {
                    assert_eq!(sessions.current_link(), link, "{case}: repeated Log stamp");
                }
                assert_eq!(
                    NOTE_SCANS.get() - scans,
                    1,
                    "{case}: repeated Log stamps share one session index"
                );
                sessions.run_open = false;
                sessions.follow_fight(&Book::default());
                sessions.gv_stop_recording(&StateContext::new());
                assert_eq!(sessions.current_link(), link, "{case}: between activities");
                assert!(sessions.gv_end_play());
                assert_eq!(sessions.current_link(), None, "{case}: End play");
                assert!(!sessions.party_bar_shows());
            }
        }
    }

    /// The list is the fallback when no note is open. Showing it then must keep the
    /// panel choice and visibility the DM made while working on a note.
    #[test]
    fn a_hidden_list_stays_out_only_while_a_session_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let note = Note {
            id: Uuid::new_v4(),
            number: 1,
            title: String::new(),
            date: "2026-05-10".to_owned(),
            path: dir.path().join("Session 1.md"),
            also: Vec::new(),
        };
        let mut sessions = Sessions {
            folder: Some(dir.path().to_path_buf()),
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            selected: Some(note.id),
            ..Sessions::default()
        };
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
        // Sync can remove the comparison after it was explicitly selected.
        sessions.gv_choose_panel(Panel::Compare);
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, true));
        assert!(
            sessions.list_toggle_key(),
            "the shortcut works at any width"
        );
        sessions.toggle_list();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, true));
        assert!(sessions.list_open());
        sessions.toggle_list();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, false));
        assert!(!sessions.list_open());
        sessions.gv_toggle_panel();
        assert!(sessions.list_open());
        sessions.toggle_agenda();
        assert!(sessions.agenda_open());
        assert!(sessions.list_open(), "expanding the draft keeps the list");
        sessions.gv_choose_panel(Panel::Outline);
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, true));
        assert!(!sessions.list_open());
        sessions.gv_toggle_panel();
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
        // No session open: the list is all there is to show, and the choice stays.
        for (case, selected) in [
            ("none chosen", None),
            ("its file went", Some(Uuid::new_v4())),
        ] {
            sessions.selected = selected;
            assert_eq!(sessions.gv_left_panel(), (Panel::List, true), "{case}");
            assert!(!sessions.list_toggle_key(), "{case}");
            assert!(!sessions.list_open(), "{case}");
        }
        sessions.selected = Some(note.id);
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
        sessions.view = View::Templates;
        assert!(!sessions.list_toggle_key(), "Templates has its own list");
        sessions.view = View::Notes;
        sessions.folder = Some(dir.path().join("gone"));
        assert!(
            !sessions.list_toggle_key(),
            "a missing folder shows its fault alone"
        );
        sessions.folder = Some(dir.path().to_path_buf());
        sessions.toggle_list();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, true));
    }

    fn two_campaigns_with_sessions(
        first_template: &str,
    ) -> ([tempfile::TempDir; 2], [Campaign; 2]) {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let campaigns = [0, 1].map(|at| {
            let campaign = Campaign::local(
                Uuid::from_u128(at as u128 + 1),
                format!("Campaign {at}"),
                dirs[at].path(),
            );
            crate::content_workspace::CampaignDocument::new(&campaign)
                .unwrap()
                .save()
                .unwrap();
            let folder = super::super::open_folder(&campaign).unwrap();
            if at == 0 {
                let templates = folder.join(super::super::TEMPLATES);
                fs::create_dir_all(&templates).unwrap();
                fs::write(
                    templates.join(format!("{first_template}.md")),
                    first_template,
                )
                .unwrap();
            }
            create_note(
                &folder,
                &NewNote {
                    number: 1,
                    title: "One",
                    date: "2026-11-01",
                    campaign: &campaign.name,
                    template: "",
                },
            )
            .unwrap();
            campaign
        });
        (dirs, campaigns)
    }

    #[test]
    fn recovered_conflicts_leave_the_forms_behind_them_intact() {
        let (_dirs, [a, _]) = two_campaigns_with_sessions("Mine");
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.select_template("Mine");
        sessions.gv_new_template();
        sessions.gv_set_new_template_name("New template");
        sessions.gv_open_form();
        sessions.gv_form_set(gpui_facade::FormField::Title, "New session");
        sessions.gv_note_set("At the inn");
        let note = sessions.gv_selected_note().unwrap().path.clone();
        let template = sessions.template_draft.as_mut().unwrap();
        template.body.own_words("My template", None);
        template.edited();
        let path = template.path.clone();
        fs::write(&path, "Their template").unwrap();
        let outside = format!("{}Elsewhere", fs::read_to_string(&note).unwrap());
        fs::write(&note, &outside).unwrap();
        sessions.flush();
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        drafts.restart();

        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        sessions.keep_editing(CloseWork::Note);
        assert!(!sessions.gv_form_open());
        let draft = sessions.draft.as_mut().unwrap();
        assert!(draft.state.is_conflict());
        assert_eq!(draft.body.as_str(), "At the inn");
        draft.reload().unwrap();
        sessions.keep_editing(CloseWork::Template);
        assert_eq!(sessions.gv_new_template_name(), None);
        let template = sessions.template_draft.as_mut().unwrap();
        assert!(template.state.is_conflict());
        assert_eq!(template.body.as_str(), "My template");
        template.reload().unwrap();

        assert!(sessions.save_for_close(false));
        assert_eq!(sessions.gv_form().unwrap().title, "New session");
        assert_eq!(sessions.gv_new_template_name(), Some("New template"));
        assert_eq!(fs::read_to_string(note).unwrap(), outside);
        assert_eq!(fs::read_to_string(path).unwrap(), "Their template");
        sessions.recover(&mut drafts);
        assert!(
            !drafts.is_open(draft_key::SESSION_NOTE) && !drafts.is_open(draft_key::TEMPLATE_BODY)
        );
        // One capture for each changed draft, even when both editors are open.
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.select_template("Mine");
        sessions.gv_note_set("At the inn");
        let template = sessions.template_draft.as_mut().unwrap();
        template.body.own_words("My template", None);
        template.edited();
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        let counts = |copies: &splat_content::recovery::Drafts| {
            [DraftKind::SESSION_NOTE, DraftKind::TEMPLATE_BODY].map(|kind| copies.encodings(kind))
        };
        for _ in 0..2 {
            drafts.finish();
            sessions.recover(&mut drafts);
        }
        assert_eq!(counts(&drafts), [1, 1], "idle note and template");
        let draft = sessions.draft.as_mut().unwrap();
        let header = format!("{}\n", draft.header());
        draft.propose_header(header);
        sessions.recover(&mut drafts);
        assert_eq!(counts(&drafts), [2, 1], "only the changed header");
        let template = sessions.template_draft.as_mut().unwrap();
        template.body.own_words("Changed template", None);
        sessions.recover(&mut drafts);
        assert_eq!(
            counts(&drafts),
            [2, 2],
            "only the new template body revision"
        );
        let draft = sessions.draft.as_mut().unwrap();
        let other = outside.replace(
            &draft.owner().unwrap().to_string(),
            &Uuid::new_v4().to_string(),
        );
        fs::write(&draft.path, other).unwrap();
        drop(draft.meet_file());
        sessions.recover(&mut drafts);
        assert_eq!(counts(&drafts), [3, 2], "only the displaced baseline");
    }

    #[cfg(unix)]
    #[test]
    fn a_cancelled_session_form_waits_for_its_source() {
        let (_dirs, [campaign, _]) = two_campaigns_with_sessions("Mine");
        let mut sessions = Sessions::default();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut Book::default());
        let path = sessions.gv_selected_note().unwrap().path.clone();
        let owner = sessions.of_session(sessions.selected);
        sessions.gv_edit_details();
        sessions.gv_form_set(gpui_facade::FormField::Date, "2026-");
        sessions.gv_form_cancel();
        let ticket = |sessions: &Sessions| {
            sessions.discarded_forms[&owner]
                .get(&owner)
                .unwrap()
                .ticket_for_caller_test()
        };
        let press = ticket(&sessions);
        let aside = path.with_extension("aside");
        fs::rename(&path, &aside).unwrap();
        std::os::unix::fs::symlink(&path, &path).unwrap();
        sessions.refresh();
        sessions.undo_discard_form(owner.session, press);
        fs::remove_file(&path).unwrap();
        fs::rename(&aside, &path).unwrap();
        assert!(
            sessions.form.is_none() && sessions.discarded_forms.contains_key(&owner),
            "an unreadable source keeps the cancelled form for retry"
        );
        sessions.refresh();
        sessions.undo_discard_form(owner.session, ticket(&sessions));
        assert_eq!(
            sessions.gv_form().unwrap().date,
            "2026-",
            "retry restores the incomplete date"
        );
    }

    #[test]
    fn recovered_session_work_keeps_its_owner_and_the_details_it_opened_with() {
        use gpui_facade::FormField;
        let (_dirs, [a, b]) = two_campaigns_with_sessions("Mine");
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        let first = sessions.gv_selected_note().unwrap().clone();
        sessions.scene_drafts.open(first.id);
        sessions.scene_drafts.set_words("Meet the guide".into());
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "Second");
        sessions.gv_form_create();
        let second = sessions.gv_selected_note().unwrap().clone();
        assert_ne!(first.id, second.id);
        sessions.scene_drafts.open(second.id);
        sessions.scene_drafts.set_words("Cross the pass".into());
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Date, "2026-");
        sessions.gv_choose(first.id);
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "Third");
        sessions.gv_choose(second.id);
        sessions.gv_edit_details();
        assert_eq!(sessions.gv_form().unwrap().date, "2026-");
        sessions.gv_new_template();
        sessions.gv_set_new_template_name("Riddles");
        sessions.gv_choose_template("Mine");
        assert_eq!(sessions.gv_new_template_name(), None);
        sessions.set_folder_text("Elsewhere");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);

        update_details(
            &second,
            "Changed elsewhere",
            &second.date,
            second.number,
            &a.name,
        )
        .unwrap();
        let outside = fs::read(&second.path).unwrap();
        drafts.restart();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&b), &mut book);
        sessions.recover(&mut drafts);
        assert!(!sessions.has_unsent_forms());
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        // The editor can be rebuilt between two polls, without a pass that sees it absent.
        drafts.finish();
        sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        assert_eq!(sessions.folder_text(), "Elsewhere");
        assert_eq!(sessions.gv_new_template_name(), Some("Riddles"));
        assert_eq!(
            sessions.scene_drafts.line(),
            Some((second.id, "Cross the pass"))
        );
        assert_eq!(sessions.gv_form().unwrap().date, "2026-");
        sessions.gv_form_set(FormField::Date, "2026-12-12");
        sessions.gv_form_create();
        assert!(sessions.gv_form().unwrap().error.is_some());
        assert_eq!(fs::read(&second.path).unwrap(), outside);

        sessions.gv_form_cancel();
        sessions.discard_folder();
        sessions.gv_cancel_new_template();
        sessions.select(Some(first.id));
        assert_eq!(
            sessions.scene_drafts.line(),
            Some((first.id, "Meet the guide"))
        );
        sessions.scene_drafts.set_words(String::new());
        sessions.recover(&mut drafts);
        drafts.restart();
        fs::remove_file(&second.path).unwrap();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        assert!(!sessions.gv_form_open());
        sessions.gv_open_form();
        assert_eq!(sessions.gv_form().unwrap().title, "Third");
        sessions.gv_form_cancel();
        assert!(!sessions.gv_new_template_open() && !sessions.folder_unsaved());
        assert!(
            !sessions.holds_campaign(),
            "the missing session blocks no switch"
        );
        fs::write(&second.path, outside).unwrap();
        sessions.refresh();
        sessions.select(Some(second.id));
        assert_eq!(
            sessions.scene_drafts.line(),
            Some((second.id, "Cross the pass"))
        );
        // A copy that survives a partial delete keeps the words without an Undo.
        let scenes = &mut sessions.scene_drafts;
        assert!(scenes.delete(second.id, false).is_none());
        scenes.select(Some(second.id));
        assert_eq!(scenes.line(), Some((second.id, "Cross the pass")));
        let removed = scenes.delete(second.id, true).expect("the last copy went");
        assert!(scenes.backup().is_none());
        // If the first file came back before Undo finished, words typed there win.
        scenes.open(second.id);
        scenes.set_words("Return by boat".into());
        scenes.undo(removed);
        assert_eq!(scenes.line(), Some((second.id, "Return by boat")));
        sessions.scene_drafts.set_words(String::new());
        sessions.recover(&mut drafts);
        assert!(drafts.is_empty());

        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Title, "After the move");
        sessions.gv_choose(first.id);
        sessions.recover(&mut drafts);
        let moved = second.path.with_file_name("Moved.md");
        fs::rename(&second.path, &moved).unwrap();
        drafts.restart();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        sessions.gv_choose(second.id);
        sessions.gv_choose_panel(Panel::Outline);
        sessions.gv_edit_details();
        assert!(sessions.gv_editing_details());
        assert!(sessions.gv_form().unwrap().focus_title);
        sessions.gv_form_create();
        assert!(!sessions.gv_editing_details());
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, true));
        assert!(
            fs::read_to_string(moved)
                .unwrap()
                .contains("After the move")
        );

        // Save again creates a fresh ID. A parked scene follows the replacement
        // only if the original session no longer exists anywhere in the folder.
        for renamed in [true, false] {
            let before = sessions.gv_selected_note().unwrap().clone();
            sessions.scene_drafts.open(before.id);
            sessions.scene_drafts.set_words("Find the ford".into());
            sessions.scene_drafts.park();
            if renamed {
                fs::rename(&before.path, before.path.with_file_name("Still here.md")).unwrap();
            } else {
                fs::remove_file(&before.path).unwrap();
            }
            let draft = sessions.draft.as_mut().unwrap();
            draft.body.own(|body| body.push_str("New words.\n"));
            draft.edited();
            draft.save();
            assert!(draft.state.is_missing());
            draft.save_again();
            sessions.poll(&ctx, Some(&a), &mut book);
            let replacement = sessions.selected.unwrap();
            assert_ne!(before.id, replacement);
            if renamed {
                sessions.scene_drafts.open(replacement);
                assert!(sessions.scene_drafts.line().is_none());
                sessions.select(Some(before.id));
            }
            let owner = sessions.selected.unwrap();
            sessions.scene_drafts.open(owner);
            assert_eq!(sessions.scene_drafts.line(), Some((owner, "Find the ford")));
        }
    }

    /// Round 28 K4a, the New session form's facts: the chosen template is read from the folder
    /// at the press (changed or removed outside Splat since the form opened), a refused press
    /// keeps the form and its words, and the form belongs to its campaign (a switch ends it, and
    /// B's form never offers A's template).
    #[test]
    fn the_new_session_form_reads_its_template_at_the_press_and_keeps_to_its_campaign() {
        let (_dirs, [a, b]) = two_campaigns_with_sessions("Mine");
        let mine = a
            .path
            .join("Sessions")
            .join(super::super::TEMPLATES)
            .join("Mine.md");
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        let open = |sessions: &mut Sessions, title: &str| {
            sessions.gv_open_form();
            sessions.gv_form_set(gpui_facade::FormField::Template, "Mine");
            sessions.gv_form_set(gpui_facade::FormField::Title, title);
        };
        // Changed outside before Create: the note holds the template as the folder has it.
        open(&mut sessions, "Unsent");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        drafts.restart();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        assert_eq!(sessions.gv_form().unwrap().title, "Unsent");
        assert_eq!(
            sessions.notes.len(),
            1,
            "recovery does not create the session"
        );
        let folder = sessions.folder.clone();
        sessions.set_folder_text("Other");
        let files = sessions.folder_files();
        let waits = sessions.folder_wait(&book, true, &files).is_some();
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert!(
            waits && sessions.folder == folder,
            "both the warning and the press wait for the new session"
        );
        sessions.discard_folder();
        assert_eq!(
            sessions.gv_form().map(|form| form.template),
            Some("Mine".to_owned())
        );
        fs::write(&mine, "Changed outside").unwrap();
        sessions.gv_form_set(gpui_facade::FormField::Number, " 2 ");
        let preview = sessions.gv_form().unwrap().creation.preview().unwrap();
        assert_eq!(preview, "Session 2 - Unsent.md");
        sessions.gv_choose_panel(Panel::List);
        sessions.gv_form_create();
        assert!(sessions.form.is_none(), "the session is made");
        sessions.recover(&mut drafts);
        assert!(drafts.is_empty(), "the submitted form is gone");
        let made = sessions
            .notes
            .iter()
            .find(|note| note.title == "Unsent")
            .expect("created session");
        assert_eq!(made.number, 2);
        assert_eq!(made.path.file_name().unwrap(), "Session 2 - Unsent.md");
        let made = fs::read_to_string(&made.path).unwrap();
        assert!(
            made.contains("Changed outside"),
            "made from the folder's template: {made:?}"
        );
        assert!(sessions.gv_wants_focus());
        let line = sessions
            .gv_take_focus()
            .expect("the custom template's prose");
        assert_eq!((line.at, line.before, line.then), (0, "", ""));
        sessions.gv_init_panel(false);
        assert_eq!(
            sessions.gv_left_panel(),
            (Panel::List, true),
            "Create keeps the open list"
        );
        sessions.gv_hide_panel();
        let kept = serde_json::to_vec(&sessions.notebooks).unwrap();
        let mut sessions = Sessions {
            notebooks: serde_json::from_slice(&kept).unwrap(),
            ..Sessions::default()
        };
        sessions.poll(&ctx, Some(&a), &mut book);
        assert_eq!(
            sessions.gv_left_panel(),
            (Panel::List, false),
            "restart keeps a closed list"
        );
        sessions.gv_toggle_panel();
        assert!(sessions.list_open());
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(
            !sessions.list_open(),
            "another campaign chooses its own panel"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.list_open());
        // With no explicit choice the first layout still follows available space.
        sessions.set_panel(PanelState::Auto);
        sessions.gv_init_panel(false);
        assert_eq!(sessions.gv_left_panel(), (Panel::Compare, false));
        sessions.initial_panel = PanelState::Auto;
        sessions.gv_init_panel(true);
        sessions.gv_init_panel(false);
        assert_eq!(sessions.gv_left_panel(), (Panel::Compare, true));
        sessions.gv_toggle_panel();
        assert_eq!(sessions.gv_left_panel(), (Panel::Compare, false));
        sessions.gv_toggle_panel();
        assert_eq!(sessions.gv_left_panel(), (Panel::Compare, true));
        // The next New session starts at the template the last one used.
        sessions.gv_open_form();
        assert_eq!(
            sessions.gv_form().map(|form| form.template),
            Some("Mine".to_owned())
        );
        // Removed outside before Create: the press is refused, the form keeps its words and
        // says why.
        open(&mut sessions, "Second");
        let before = sessions.notes.len();
        fs::remove_file(&mine).unwrap();
        sessions.gv_form_create();
        assert_eq!(
            sessions.notes.len(),
            before,
            "no session from a template that is gone"
        );
        let form = sessions.gv_form().expect("the form stays");
        assert_eq!(form.title, "Second", "the form keeps its words");
        assert!(
            form.creation.reason() == Some(FormReason::TemplateGone.words())
                || form.error.as_deref() == Some(FormReason::TemplateGone.words()),
            "the form says why: {:?} {:?}",
            form.creation.reason(),
            form.error
        );
        // Another campaign and back: the switch ends A's form; B's form offers B's templates.
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(sessions.form.is_none(), "a switch ends the form");
        sessions.gv_open_form();
        assert_eq!(
            sessions.gv_form().map(|form| form.template),
            Some(super::super::BUILT_IN_TEMPLATES[0].0.to_owned())
        );
        assert!(
            sessions
                .gv_templates()
                .iter()
                .all(|template| template.name != "Mine"),
            "B's form never offers A's template"
        );
        // B gets a template of the same name: B's form still starts at the standard one, as no
        // session of B used it.
        let b_templates = super::super::open_folder(&b)
            .unwrap()
            .join(super::super::TEMPLATES);
        fs::create_dir_all(&b_templates).unwrap();
        fs::write(b_templates.join("Mine.md"), "B's own").unwrap();
        sessions.form = None;
        sessions.gv_open_form();
        assert_eq!(
            sessions.gv_form().map(|form| form.template),
            Some(super::super::BUILT_IN_TEMPLATES[0].0.to_owned()),
            "the last template is A's: B starts at the standard one"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.form.is_none(), "back in A, the form is not B's");
    }

    /// A folder move's result is its campaign's (on the block's plain lines): A → B → A shows each
    /// campaign its own result; a lost folder of A ends A's result alone and says why; the folder
    /// back, the ended result stays ended.
    #[test]
    fn a_folder_move_result_is_its_campaigns_over_a_switch_and_a_lost_folder() {
        let (_dirs, [a, b]) = two_campaigns_with_sessions("One");
        const A_MOVED: &str = "Moved 1 note and 1 template to Moved A.";
        const B_MOVED: &str = "Moved 1 note to Moved B.";
        const MISSING: &str = "Splat cannot find the session folder ";
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        let shows = |sessions: &mut Sessions, book: &Book, words: &str| {
            sessions
                .folder_lines(book, false)
                .iter()
                .any(|line| line.words.contains(words))
        };
        let move_to = |sessions: &mut Sessions, book: &Book, typed: &str| {
            sessions.set_folder_text(typed);
            sessions.folder_act(book, FolderAct::Move);
        };
        sessions.poll(&ctx, Some(&a), &mut book);
        move_to(&mut sessions, &book, "Moved A");
        assert!(
            shows(&mut sessions, &book, A_MOVED),
            "the move in A says what it moved"
        );
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(
            !shows(&mut sessions, &book, A_MOVED),
            "the page of B does not show the result of A"
        );
        move_to(&mut sessions, &book, "Moved B");
        assert!(
            shows(&mut sessions, &book, B_MOVED),
            "the move in B says what it moved"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(
            shows(&mut sessions, &book, A_MOVED) && !shows(&mut sessions, &book, B_MOVED),
            "the result of A came back with A, and the result of B stays with B"
        );
        // The folder of A is moved away outside Splat: the disk scan ends the result of A and
        // says why; the folder back, the next scan ends the fault, and the result stays ended.
        let moved_a = a.path.join("Moved A");
        let aside = a.path.join("Kept aside");
        fs::rename(&moved_a, &aside).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&moved_a, &moved_a).unwrap();
            sessions.refresh();
            fs::remove_file(&moved_a).unwrap();
            assert!(
                shows(&mut sessions, &book, A_MOVED),
                "a failed lookup keeps the move"
            );
        }
        sessions.refresh();
        assert!(
            !shows(&mut sessions, &book, A_MOVED),
            "the result of A ends with its folder"
        );
        assert!(
            shows(&mut sessions, &book, MISSING),
            "the missing folder is a sentence"
        );
        assert!(sessions.folder_missing());
        fs::rename(&aside, &moved_a).unwrap();
        sessions.refresh();
        assert!(
            !shows(&mut sessions, &book, MISSING) && !shows(&mut sessions, &book, A_MOVED),
            "the folder is back by the scan, and the ended result stays ended"
        );
        // Gone again, then a switch to B and back: the result of B stays, and the folder of A,
        // back before the return, opens with no fault.
        move_to(&mut sessions, &book, "Moved A2");
        const A2_MOVED: &str = "Moved 1 note and 1 template to Moved A2.";
        assert!(shows(&mut sessions, &book, A2_MOVED));
        let moved_a2 = a.path.join("Moved A2");
        fs::rename(&moved_a2, &aside).unwrap();
        sessions.refresh();
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(
            shows(&mut sessions, &book, B_MOVED),
            "the result of B stays over the lost folder of A"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.folder.is_none());
        assert!(
            !sessions.folder_unsaved(),
            "a missing folder is not a draft"
        );
        sessions.set_folder_text("Elsewhere");
        assert!(sessions.folder_unsaved());
        sessions.discard_folder();
        sessions.poll(&ctx, Some(&b), &mut book);
        fs::rename(&aside, &moved_a2).unwrap();
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(
            !shows(&mut sessions, &book, MISSING) && !shows(&mut sessions, &book, A2_MOVED),
            "the folder is back by the switch, and the ended result stays ended"
        );
        // Issue 1057: a folder with no session lists nothing of the last folder. A switch to a
        // campaign whose session folder is empty, back, and Save without moving into an empty
        // folder.
        let dir_c = tempfile::tempdir().unwrap();
        let c = Campaign::local(Uuid::from_u128(3), "Campaign 2", dir_c.path());
        crate::content_workspace::CampaignDocument::new(&c)
            .unwrap()
            .save()
            .unwrap();
        super::super::open_folder(&c).unwrap();
        let opened = |sessions: &Sessions| {
            (
                sessions.notes.len(),
                sessions.selected.is_some(),
                sessions.draft.is_some(),
                sessions.links().len(),
            )
        };
        assert_eq!(opened(&sessions), (1, true, true, 1), "A lists its note");
        sessions.poll(&ctx, Some(&c), &mut book);
        assert_eq!(
            opened(&sessions),
            (0, false, false, 0),
            "the empty folder of C lists no note of A"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert_eq!(opened(&sessions), (1, true, true, 1), "A's note is back");
        // One source of a note's links: the open draft's words over its own note, and once the
        // draft closes, its file as saved.
        let id = sessions.selected.unwrap();
        let draft = sessions.draft.as_mut().unwrap();
        let words = format!("{}\n[[Timeline#^ford]]\n", draft.body.as_str());
        assert!(draft.body.own_words(words, None));
        draft.edited();
        let links_of = |sessions: &Sessions| {
            sessions
                .links()
                .into_iter()
                .find(|link| link.id == id)
                .map(|link| link.mentions)
        };
        let ford = Some(vec!["ford".to_owned()]);
        assert_eq!(links_of(&sessions), ford, "the open draft's links");
        sessions.select(None);
        assert_eq!(links_of(&sessions), ford, "the saved file's links");
        sessions.select(Some(id));
        fs::create_dir_all(a.path.join("Empty")).unwrap();
        sessions.set_folder_text("Empty");
        // A template can fail its first save at the folder change itself.
        sessions.select_template("One");
        use splat_content_ui::note_editor::history::{Edit, Exact, selection_in};
        let (path, now, ..) = sessions.gv_template().unwrap().file.unwrap();
        let range = 0..now.words.len();
        let edit = Edit::Exact(Exact::Replace {
            before: selection_in(&now.words, range.clone(), false),
            range,
            text: "The party reached the river.".to_owned(),
        });
        sessions
            .gv_template_edit(&path, now.revision, edit)
            .unwrap();
        sessions.template_draft.as_mut().unwrap().failing_write = Some(28);
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert!(
            sessions.folder.as_ref() == Some(&moved_a2) && sessions.busy_with_edit(),
            "a failed template must stay with its folder"
        );
        sessions.template_draft.as_mut().unwrap().failing_write = None;
        sessions.flush();
        assert_eq!(
            fs::read_to_string(moved_a2.join(super::super::TEMPLATES).join("One.md")).unwrap(),
            "The party reached the river."
        );
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert_eq!(
            sessions.folder.as_deref(),
            Some(a.path.join("Empty").as_path())
        );
        assert_eq!(
            opened(&sessions),
            (0, false, false, 0),
            "Save without moving into an empty folder lists no note of the last folder"
        );
    }

    /// The run moved to this session keeps `Undo move <run>` in the page's footer, owned by this
    /// campaign's page: its Undo puts the event back, and an edit of the note or a change to the
    /// Timeline ends it, in the plain footer lines.
    #[test]
    fn move_run_undo_restores_the_event_and_expires_after_an_edit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("note.md");
        fs::write(&path, "## What happened\n").unwrap();
        let old = Uuid::from_u128(1);
        let new = Uuid::from_u128(2);
        let run = Uuid::from_u128(3);
        let mut page = Sessions {
            folder: Some(folder.path().into()),
            draft: Some(Draft::without_id(&path).unwrap()),
            open_run: Some(("Bridge Ambush".into(), old)),
            open_run_id: Some(run),
            selected: Some(new),
            ..Default::default()
        };
        let mut book = Book::default();
        book.open(Some(folder.path()));
        let fight = book.add(Kind::Encounter, Some(old));
        book.events_mut()[0].run = Some(run);
        book.events_mut()[0].record_play(Some(new), 1);
        book.events_mut()[0].record_play(Some(Uuid::from_u128(4)), 2);
        let before = book.events().to_vec();
        page.move_run_to_session(&mut book, run, new);
        assert_eq!(book.events()[0].own_session(), Some(new));
        assert!(book.events()[0].sessions().eq([Some(new)]));
        // This campaign's page holds the book's ticket.
        assert!(page.moves.contains_key(&page.page()));
        // The footer's own Undo, by its ticket. M0483: the Undo names the run it moves back.
        let press = |page: &Sessions, book: &Book| {
            let frame = PaneFrame::new();
            let mut messages = Messages::new();
            page.kept_lines(&frame, book, &mut messages);
            messages
                .into_plain()
                .iter()
                .find(|line| {
                    line.undo
                        .as_ref()
                        .is_some_and(|undo| undo.label == "Undo move Bridge Ambush")
                })
                .and_then(gpui_facade::FooterLine::press_undo)
                .expect("the footer offers Undo move Bridge Ambush")
        };
        let undo = press(&page, &book);
        let _ = page.kept_press(undo, &mut book);
        assert_eq!(book.events(), before);
        assert_eq!(page.open_run.as_ref().unwrap().1, old);
        assert!(page.moves.is_empty());
        // An edit of the note ends a kept move.
        page.move_run_to_session(&mut book, run, new);
        assert!(!page.moves.is_empty());
        page.draft
            .as_mut()
            .unwrap()
            .body
            .own(|body| body.push_str("A note."));
        page.expire_move(&book);
        assert!(page.moves.is_empty());
        // So does a change to the Timeline.
        page.move_run_to_session(&mut book, run, old);
        assert!(!page.moves.is_empty());
        let road = book.add(Kind::Travel, Some(new));
        page.expire_move(&book);
        assert!(page.moves.is_empty());

        // A new move has a new ticket. Saving it and typing in another event keep it.
        book.edit_event(&fight, |event| event.place = "Market".into());
        book.save();
        let file = folder.path().join(timeline::FILE);
        let original = fs::read_to_string(&file).unwrap();
        page.move_run_to_session(&mut book, run, new);
        let previous = press(&page, &book);
        book.save();
        let saved = fs::read_to_string(&file).unwrap();
        assert_ne!(saved, original);
        book.edit_event(&road, |event| event.place = "North ford".into());
        page.expire_move(&book);
        assert!(!page.moves.is_empty());

        // The pending edit blocks a poll. A sync of the fight still stops Undo.
        let changed = saved.replace("Market", "Old town");
        assert_ne!(changed, saved);
        fs::write(&file, &changed).unwrap();
        let _ = page.kept_press(previous, &mut book);
        let moved = &page.moves[&page.page()];
        assert!(
            book.run_move_view(&moved.ticket)
                .unwrap()
                .refusal()
                .is_some()
        );
        assert_eq!(book.events()[0].own_session(), Some(new));
        assert_eq!(page.open_run.as_ref().unwrap().1, new);
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);

        // A retry after the sync is resolved puts back only the fight's memberships.
        fs::write(&file, saved).unwrap();
        let retry = press(&page, &book);
        let _ = page.kept_press(retry, &mut book);
        assert!(page.moves.is_empty());
        assert_eq!(page.open_run.as_ref().unwrap().1, old);
        book.save();
        let disk = book.on_disk().unwrap();
        assert_eq!(disk[0].own_session(), Some(old));
        assert_eq!(disk[1].place, "North ford");
        let row = |text: &str| timeline::formats::original_row(text, &fight).unwrap();
        assert_eq!(row(&fs::read_to_string(&file).unwrap()), row(&original));
    }
}
