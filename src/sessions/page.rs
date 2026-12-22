//! The state of the Sessions page: notes, templates and recordings, one campaign at a time.
//! The recorder and the processing job keep going while the DM uses other pages.
use super::{
    ActFault, Apply, DEFAULT_FOLDER, Draft, DraftState, NewNote, Note, Recording, Template,
    body_of, create_note, folder_setting, insert_in_note, insert_in_plan, list_templates,
    new_recording_path, parts_of, plain_links, recording_title, update_details,
    without_own_heading,
};
use crate::design::save_row::SaveWord;
use crate::design::{self, Color, Status, colors, icons, memo::Changed};
use crate::processing::settings::{ProcessingSettings, RecordingDestination, SettingsLink};
use crate::processing::{self, Job, Request};
use crate::recording::{Health, Recorder};
use crate::state_context::StateContext;
use crate::timeline::{self, Book};
use crate::{encounters::PlanFight, persistence::Campaign};
use splat::content::links::same_name;
use splat_campaign::file_batch::owned::{self, Owned};
#[cfg(test)]
use splat_content::recovery::key as draft_key;
use splat_content::recovery::{Checkpoint, Kind as DraftKind};
use splat_content_ui::note_draft::BackupRevision;
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Joining, Snapshot};
pub use splat_content_ui::session_notes::FolderFault;
use splat_session_records::encounters::PlannedGroups;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

#[path = "carry.rs"]
mod carry;
#[path = "files.rs"]
mod files;
#[path = "forms.rs"]
mod forms;
#[path = "links.rs"]
mod links;
#[path = "list.rs"]
mod list;
#[path = "note.rs"]
mod note;
#[path = "panel.rs"]
mod panel;
#[path = "plan.rs"]
mod plan;
#[path = "plan_order.rs"]
mod plan_order;
#[path = "plan_view.rs"]
mod plan_view;
#[path = "play.rs"]
pub mod play;
#[path = "recap.rs"]
mod recap;
#[path = "recordings.rs"]
mod recordings;
#[path = "threads.rs"]
pub mod threads;
pub use files::{DraftAct, FolderAct, SessionRemoval};
pub use forms::{CampaignForm, CloseWork, Form, FormField};
pub use links::{LinkOffer, WrittenRead, event_key};
pub use list::{ListModel, Titles};
pub use note::{EmbedFrom, NotePreview, NotePreviews, PreviewContent};
use panel::PanelState;
pub use panel::{Notebook, NotesPanel, Panel};
pub use plan::{
    FIGHT_SEARCH_FROM, RewardOffer, RewardRow, RewardStatus, RoadFight, RunRewards, SessionAct,
};
pub use plan_order::{Mover, PlanMove, RowId, RowOrder};
pub use plan_view::*;
#[cfg(test)]
pub(super) use recap::compact_plan_for_reading;
pub use recap::{Comparison, LastTimeView};
use recap::{
    compact_plan, excerpt_source, has_written_text, recorded_events, words_to_read, written_prose,
};
pub use recordings::{
    Alert, AlertKind, Live, Made, ProcessBlock, ReadMarker, Reading, RecordRequest,
    RecordingStatus, clock, processing_llm, recording_destination,
};

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);
const SCAN_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Notes,
    Templates,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Agenda {
    #[default]
    Closed,
    FocusAdd,
    Open,
}

pub type GroupDiscardLine<'a> = dyn for<'f> Fn(&'f design::outcome::PaneFrame) -> Option<design::outcome::KeptLine<'f, ()>>
    + 'a;

/// What the plan of a session shows from the rest of the app.
pub struct Plan<'a> {
    pub targets: Arc<plan::Targets>,
    pub fights: &'a [PlanFight],
    pub fight_of_run: &'a std::collections::HashMap<Uuid, usize>,
    pub saved_runs: &'a crate::saved_runs::SavedRuns,
    pub saved_runs_revision: design::memo::Revision,
    pub fights_revision: design::memo::Revision,
    pub groups: &'a [Arc<crate::encounter_run::RunGroup>],
    pub group_blocked: Option<&'a str>,
    pub group_open: bool,
    pub group_discard: &'a GroupDiscardLine<'a>,
    pub arrivals_open: bool,
    pub arrivals_source: Option<Uuid>,
    pub blocked: Option<&'a str>,
    pub run_directory: Option<PathBuf>,
    pub open_encounter: Option<Uuid>,
    pub party: &'a [Uuid],
    pub tables: &'a [crate::roll_table::Table],
}

#[cfg(test)]
impl Plan<'_> {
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
            open_encounter: None,
            party: &[],
            tables: &[],
        }
    }
}

/// The session that events from play go to.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum EventTarget {
    #[default]
    Latest,
    Interrupted(Option<Uuid>),
    Unassigned,
    Chosen(Option<Uuid>),
    Playing(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    No,
    NoNote,
    Session(Uuid),
}

/// The last processing that ended well, until the next one.
struct Processed {
    session: Uuid,
    recording: PathBuf,
    warned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneLog {
    pub entry: Uuid,
    pub name: String,
    pub words: String,
    pub session: Option<crate::world::SceneSession>,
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

#[derive(Default)]
pub struct Sessions {
    /// Results of acts on a session, a form, a template, an event's links or the folder.
    pub acts: design::acts::Acts<Sessions>,
    /// Results of acts on the open threads of a story, by the story's id.
    pub thread_acts: design::acts::Acts<Sessions>,
    left: std::collections::HashMap<String, (files::Left, u64)>,

    campaign: Option<Campaign>,
    folder: Option<PathBuf>,
    folder_error: Option<FolderFault>,
    folder_text: String,
    saved_folder_text: String,
    folder_files: Option<files::FolderFiles>,
    folder_read: super::folder_read::SessionFolder,
    notes: design::memo::Revised<Vec<Note>>,
    notes_revision: u64,
    ids: design::memo::Memo<design::memo::Revision, Arc<std::collections::HashMap<Uuid, usize>>>,
    unreadable: Vec<String>,
    disk_checks: u64,
    last_check: Option<f64>,
    last_scan: Option<f64>,
    followed_write: Option<(PathBuf, u64)>,

    view: View,
    initial_panel: PanelState,
    pub notebooks: BTreeMap<Uuid, Notebook>,
    pub notes_open: bool,
    before_panel: Option<Uuid>,
    shown_context: Option<(Option<Uuid>, View)>,
    pub on_page: bool,
    pub modal: bool,

    pub list_search: String,
    list_model: Option<std::rc::Rc<ListModel>>,
    list_builds: u64,
    list_twins: design::memo::Memo<design::memo::Revision, Arc<std::collections::HashSet<Uuid>>>,

    selected: Option<Uuid>,
    draft: Option<Draft>,
    draft_editor: splat_content::recovery::Editor,
    note_copy: Checkpoint<(Uuid, PathBuf, BackupRevision)>,
    focus_notes: Option<note::NoteLine>,
    refocus_note: bool,
    note_had_focus: bool,
    composing_view: Option<Uuid>,
    waiting_words: Option<note::WaitingWords>,
    break_before_words: Option<(Uuid, BodyRevision)>,
    caret_to_show: Option<(Uuid, splat_content_ui::note_editor::history::Place)>,
    pub deleting: Option<SessionRemoval>,

    pub form: Option<Form>,
    pub other_forms: Vec<Form>,
    pub focus_form: Option<FormField>,

    pub templates: Vec<Template>,
    pub template: Option<String>,
    template_draft: Option<Draft>,
    template_copy: Checkpoint<(String, PathBuf, BackupRevision)>,
    new_template: Option<String>,
    other_template: Option<String>,
    pub templates_list_only: bool,

    today: Option<String>,
    today_note: Option<Uuid>,
    pub running: Option<Uuid>,
    next_event: Option<Option<Uuid>>,
    events_to: EventTarget,
    pub places: BTreeMap<Uuid, play::SessionPlace>,
    reopened_run: Option<play::ReopenedRun>,
    pub party_bar: Option<bool>,
    pub party_hidden: bool,

    last_time: Option<(Uuid, Option<recap::LastTime>)>,
    previews: carry::Previews,
    threads: threads::State,
    links_of: Option<design::memo::Revision>,
    timeline_links: Option<links::TimelineLinks>,

    pub recordings: Vec<Recording>,
    pub recordings_error: Option<String>,
    pub live: Option<Live>,
    pub asks_to_record: bool,
    job: Option<(Job, Uuid)>,
    processed: Option<Processed>,
    pub alerts: Vec<Alert>,
    saved_at: Option<(Uuid, PathBuf, f64)>,
    /// The Timeline's result of an act on this page.
    pub event_act: Option<design::ResultOrder>,
    pub reading: Option<Reading>,
    pub reveal_recording: Option<PathBuf>,
    pub confirm_delete: Option<super::RecordingShown>,
    pub confirm_again: Option<processing::Replace>,

    agenda: Agenda,
    row_reveal: Option<(String, u8, u64)>,
    pub deleted_run: crate::encounter_run::RunDeletions,
    open_event: Option<String>,
    reveal_event: bool,
    open_planned: std::collections::HashMap<Uuid, (usize, String)>,
    show_fight_log: bool,
    travel: plan::Travel,
    deletion_folder: Option<PathBuf>,
    scenes: plan::Scenes,
    scene_drafts: plan::SceneDrafts,
    rewards: plan::Rewards,
    plan_model: plan::PlanModelCache,
    plan_projection: plan::ProjectionCache,
    played_plan: Option<plan::PlayedPlan>,
    played_reads: u64,
    coming: Option<(ComingKey, design::memo::Revised<Arc<Coming>>)>,
    fight: Option<plan::KeptFight>,
    add_names: design::memo::Memo<design::memo::Revision, Arc<plan::AddNames>>,
    plan_row_focus: Option<plan_order::RowId>,
    group_session: Option<Uuid>,
    pub plan_group_refused: Option<(Option<Uuid>, Uuid)>,
    rename_problem: Option<String>,
    tonight_links: Option<TonightLinks>,
    no_groups: PlannedGroups,

    wants_move_run: Option<(Uuid, Uuid)>,
    pub manifest_changed: Option<PathBuf>,
    pub wants_recording_settings: Option<RecordingDestination>,
    pub wants_sessions_page: bool,
    pub wants_event: Option<String>,
    pub wants_fight: Option<String>,
    pub wants_edit_encounter: Option<Uuid>,
    pub wants_campaign_link: bool,
    pub wants_runs_refresh: bool,
    pub wants_new_fight: bool,
    pub wants_encounters: bool,
    pub wants_new_group: bool,
    pub wants_group_undo: Option<design::results::Ticket>,
    pub wants_arrivals: Option<Uuid>,
    pub wants_group: Option<String>,
    pub wants_back_to_run: bool,
    pub wants_saved_run: Option<PathBuf>,
    pub wants_resume: Option<crate::encounter_run::RunTarget>,
    pub wants_continue: Option<crate::encounter_run::RunTarget>,
    pub wants_lookup_id: Option<Uuid>,
    pub wants_destination: Option<crate::lookup::card::Destination>,
    pub wants_start_fight: Option<crate::world::StartFight>,
    pub wants_log: Option<SceneLog>,
    pub wants_content_refresh: bool,
    pub wants_index_refresh: bool,
}

/// The rail's word for a session with an earlier date.
pub fn old_session() -> Status<'static> {
    Status {
        icon: icons::WARN,
        word: "Old session",
        color: colors().result.warning,
    }
}

/// The names of two sessions in one sentence. Sessions with one number go by their files.
fn two_names(open: &Note, other: &Note) -> (String, String) {
    let name = |note: &Note| match open.number == other.number {
        true => super::path_name(&note.path),
        false => note.label(),
    };
    (name(open), name(other))
}

impl Sessions {
    pub(crate) fn campaign_root(&self) -> Option<PathBuf> {
        self.campaign.as_ref().map(|campaign| campaign.path.clone())
    }

    fn campaign_id(&self) -> Option<Uuid> {
        Some(self.campaign.as_ref()?.id)
    }

    fn campaign_name(&self) -> &str {
        self.campaign.as_ref().map_or("", |campaign| &campaign.name)
    }

    pub fn poll(&mut self, ctx: &StateContext, active: Option<&Campaign>, book: &mut Book) {
        if self.campaign.as_ref().map(|c| (c.id, &c.path)) != active.map(|c| (c.id, &c.path)) {
            self.open_campaign(active);
        }
        self.link_book(book);
        book.open(self.folder.as_deref());
        self.follow_fight(book);
        self.move_run_here(book);
        self.follow_left();
        self.poll_recordings(ctx);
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
        let now = crate::frame_clock::now();
        let due = |last: Option<f64>, every: Duration| {
            last.is_none_or(|last| now - last >= every.as_secs_f64())
        };
        if due(self.last_check, CHECK_DISK_EVERY) {
            self.last_check = Some(now);
            self.disk_checks += 1;
            self.follow_recordings();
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
        if let Some(id) = self.draft.as_mut().and_then(|draft| draft.restored.take()) {
            self.refresh();
            let missing = self.selected.filter(|old| self.gv_note_of(*old).is_none());
            self.scene_drafts.recreated(missing, id);
            self.selected = Some(id);
            self.refresh_recordings();
        }
        self.follow_own_write();
        if due(self.last_scan, SCAN_EVERY) {
            self.last_scan = Some(now);
            self.scan_folder();
        }
        self.link_book(book);
        self.follow_plan_line();
        self.end_plan_answers_of_lost_journeys(book);
        book.poll(ctx);
    }

    fn scan_folder(&mut self) {
        self.folder_files = None;
        if self.form.is_some() {
            if let Some(folder) = &self.folder {
                self.templates = list_templates(folder);
            }
            return;
        }
        self.refresh();
        let (Some(id), Some(draft)) = (self.selected, &self.draft) else {
            return;
        };
        if draft.unsaved() || draft.dropped.is_some() {
            return;
        }
        let from = draft.path.clone();
        let Some(note) = self.notes.iter().find(|note| note.id == id) else {
            self.draft = None;
            self.select(self.notes.first().map(|note| note.id));
            return;
        };
        if note.path != from && !self.draft_held() {
            let to = note.also.is_empty().then(|| note.path.clone());
            if let Some(leaving) = self.draft.take() {
                self.rewards.park(id, leaving);
            }
            self.select(Some(id));
            if let Some(to) = to {
                self.left_moved(id, &from, &to);
            }
        }
    }

    fn open_campaign(&mut self, active: Option<&Campaign>) {
        self.flush();
        self.draft_editor = Default::default();
        self.draft = None;
        self.template_draft = None;
        self.acts.clear();
        self.thread_acts.clear();
        self.left.clear();
        self.deleting = None;
        self.selected = None;
        self.before_panel = None;
        self.template = None;
        self.new_template = None;
        self.other_template = None;
        self.reading = None;
        self.form = None;
        self.other_forms.clear();
        self.deletion_folder = None;
        self.scenes = plan::Scenes::default();
        self.scene_drafts = plan::SceneDrafts::default();
        self.open_planned.clear();
        self.rewards = plan::Rewards::default();
        self.deleted_run = Default::default();
        self.travel = plan::Travel::default();
        self.threads = threads::State::default();
        self.event_act = None;
        self.wants_move_run = None;
        self.saved_at = None;
        self.campaign = active.cloned();
        self.initial_panel = PanelState::Auto;
        self.folder_error = None;
        self.folder = None;
        if let Some(campaign) = active {
            self.folder_text =
                folder_setting(campaign).unwrap_or_else(|_| DEFAULT_FOLDER.to_owned());
            self.saved_folder_text.clone_from(&self.folder_text);
            match super::open_folder_typed(campaign) {
                Ok(folder) => self.folder = Some(folder),
                Err(fault) => self.folder_error = Some(fault),
            }
        }
        self.refresh();
        self.today();
        self.target(self.after_play());
        self.alerts.clear();
        self.processed = None;
        self.select(self.current().or(self.notes.first().map(|note| note.id)));
    }

    /// Read the folder again: the notes that changed since the last scan, and the templates.
    pub fn refresh(&mut self) {
        self.folder_files = None;
        let Some(folder) = self.folder.clone() else {
            if !self.notes.is_empty() {
                self.notes_revision += 1;
                self.notes.revise(|notes| {
                    notes.clear();
                    Changed::Yes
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
            self.folder_error = Some(FolderFault::Missing(folder));
            self.folder_read.forget_plans();
            return;
        }
        self.folder_error = None;
        if self.folder_read.scan(&folder, std::time::SystemTime::now()) {
            self.take_folder_read();
        }
        self.last_time = None;
        self.previews = Default::default();
        if let Err(error) = self.folder_read.remember() {
            self.folder_error = Some(FolderFault::NotSaved(error));
        }
        self.templates = list_templates(&folder);
    }

    fn take_folder_read(&mut self) {
        self.timeline_links = None;
        let notes = self.folder_read.notes().to_vec();
        let today = self.today();
        self.today_note = notes
            .iter()
            .find(|note| note.date == today)
            .map(|note| note.id);
        let named =
            |(a, b): (&Note, &Note)| a.id == b.id && a.path == b.path && a.label() == b.label();
        if notes.len() != self.notes.len() || !notes.iter().zip(self.notes.iter()).all(named) {
            self.wants_index_refresh = true;
            self.notes_revision += 1;
        }
        if *self.notes != notes {
            self.notes.revise(|kept| {
                *kept = notes;
                Changed::Yes
            });
        }
        self.unreadable = self.folder_read.unreadable().to_vec();
        if let Some(Some(id)) = self.next_event
            && self.gv_note_of(id).is_none()
        {
            self.next_event = Some(None);
        }
    }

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

    fn follow_own_write(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };
        let now = (draft.path.clone(), draft.writes());
        if self.followed_write.as_ref() == Some(&now) {
            return;
        }
        self.followed_write = Some(now.clone());
        if now.1 > 0 {
            self.read_files_again([now.0.as_path()]);
        }
    }

    fn read_file_again(&mut self, path: &Path) {
        self.read_files_again([path]);
    }

    fn read_files_again<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let now = std::time::SystemTime::now();
        if self.folder_read.read_again(paths, now) {
            self.take_folder_read();
        }
    }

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

    pub fn gv_folder_fault(&self) -> String {
        let fault = self.folder_problem();
        fault.unwrap_or_else(|| "The session folder is not available.".to_owned())
    }

    pub fn gv_notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn gv_notes_revision(&self) -> design::memo::Revision {
        self.notes.revision()
    }

    pub fn notes_revision(&self) -> u64 {
        self.notes_revision
    }

    /// The names of the files in the folder that Splat cannot read as notes.
    pub fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    pub fn planned(&self) -> &design::memo::Revised<splat_session_records::encounters::PlannedIn> {
        self.folder_read.planned()
    }

    pub fn gv_note_of(&mut self, id: Uuid) -> Option<&Note> {
        let at = *self.note_places().get(&id)?;
        self.notes.get(at)
    }

    pub fn gv_selected(&self) -> Option<Uuid> {
        self.selected
    }

    pub fn gv_selected_note(&self) -> Option<&Note> {
        self.notes.get(self.place_of(self.selected?)?)
    }

    pub fn note_name(&self) -> Option<String> {
        let draft = self.draft.as_ref()?;
        let name = || draft.path.file_stem().unwrap_or_default().to_string_lossy();
        let label = self.gv_selected_note().map(Note::label);
        Some(label.unwrap_or_else(|| name().into_owned()))
    }

    pub fn gv_locked(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::needs_attention)
    }

    pub fn gv_conflict(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.state.is_conflict())
    }

    pub fn unsaved_note(&self) -> Option<&Draft> {
        self.draft.as_ref().filter(|draft| draft.needs_attention())
    }

    pub fn has_unsaved_words(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.unsaved())
    }

    /// An input method composes in this note: the draft must stay.
    pub(super) fn draft_held(&self) -> bool {
        self.composing_view.is_some()
            && self.composing_view == self.selected
            && self.draft.is_some()
    }

    pub fn open(&mut self, session: Uuid) {
        self.view = View::Notes;
        self.leave_form();
        self.select(Some(session));
    }

    pub fn gv_open_session(&mut self, id: Uuid) {
        self.select(Some(id));
    }

    /// Open a session's note. A note that needs the DM's choice stays open.
    pub fn select(&mut self, session: Option<Uuid>) {
        self.before_panel = None;
        self.flush();
        if self.gv_locked() {
            self.gv_cancel_note_jump();
            return;
        }
        if session == self.selected && self.draft.is_some() {
            return;
        }
        if self.gv_editing_details() && self.selected != session {
            self.leave_form();
        }
        if let Some(path) = self.draft.as_ref().map(|draft| draft.path.clone()) {
            self.read_file_again(&path);
        }
        if self.notes_open && session != self.current() {
            self.notes_open = false;
        }
        if self.selected != session {
            self.scene_drafts.select(session);
            self.scenes = plan::Scenes::default();
            self.end_refusal();
        }
        self.deleting = None;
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
        self.asks_to_record = false;
        self.confirm_again = None;
        self.refresh_recordings();
    }

    fn end_refusal(&mut self) {
        let refusal = self
            .acts
            .newest_first()
            .find(|act| design::acts::Acts::is_refusal(act));
        let refusal = refusal.map(|act| act.id);
        if let Some(id) = refusal {
            self.acts.dismiss(id);
        }
    }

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

    /// The session that is played, or that would be played next.
    pub fn current(&self) -> Option<Uuid> {
        if let Some(choice) = self.destination() {
            let id = choice?;
            let present = self.place_of(id).is_some();
            if present || self.play_lock().is_some() || self.explicit_play().is_some() {
                return present.then_some(id);
            }
        }
        self.latest_destination()
    }

    fn latest_destination(&self) -> Option<Uuid> {
        let first = || self.notes.first().map(|note| note.id);
        let id = self.today_note.or_else(first)?;
        (!self.resume_offer().is_some_and(|place| place.session == id)).then_some(id)
    }

    pub fn played_session(&mut self) -> Played {
        match self.events_to {
            EventTarget::Playing(_) => self
                .gv_list_playing()
                .map_or(Played::NoNote, Played::Session),
            EventTarget::Unassigned | EventTarget::Interrupted(_) if self.running.is_some() => {
                Played::NoNote
            }
            _ => Played::No,
        }
    }

    fn today(&mut self) -> String {
        self.today
            .get_or_insert_with(crate::hermetic::today)
            .clone()
    }

    pub fn party_bar_shows(&mut self) -> bool {
        self.party_bar
            .unwrap_or_else(|| self.played_session() != Played::No)
    }

    /// The words for a session from an earlier day that the DM did not choose to play.
    pub fn dated_before_today(&mut self, id: Uuid) -> Option<String> {
        let today = self.today();
        if self.explicit_play() == Some(id) {
            return None;
        }
        let note = self.gv_note_of(id).filter(|note| note.date < today)?;
        let date = &note.date;
        Some(format!(
            "This session is dated {date}. Play it tonight, or start a new one."
        ))
    }

    pub fn set_on_page(&mut self, on_page: bool) {
        if self.on_page && !on_page {
            self.end_refusal();
        }
        self.on_page = on_page;
    }

    pub fn current_dated(&mut self) -> Option<String> {
        let id = self.gv_list_playing()?;
        self.dated_before_today(id)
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

    pub fn gv_start_new_session(&mut self) {
        self.view = View::Notes;
        self.gv_open_form();
        self.wants_sessions_page = true;
    }

    pub fn gv_play_this_one(&mut self) {
        if let Some(id) = self.selected
            && self.gv_list_playing() == Some(id)
        {
            self.gv_start_play(id);
        }
    }

    /// The session that the words of `events_go_elsewhere` name.
    pub fn events_session(&mut self, group_open: bool) -> Option<Uuid> {
        match self.group_session.filter(|_| group_open) {
            Some(id) => Some(id),
            None => self.gv_list_playing(),
        }
    }

    /// Where events from play go, when that is not the open session.
    pub fn events_go_elsewhere(&mut self, group_open: bool) -> Option<String> {
        let played = self.gv_list_playing();
        if played == self.selected {
            return None;
        }
        let note = self.gv_selected_note()?.clone();
        if group_open && let Some(group) = self.group_session.and_then(|id| self.gv_note_of(id)) {
            let (open, group) = two_names(&note, group);
            return Some(format!(
                "You are preparing {open}. A group is being assembled in {group}."
            ));
        }
        if self.explicit_play().is_none() && self.running.is_none() && !self.recording() {
            return None;
        }
        let Some(played) = played.and_then(|id| self.gv_note_of(id)) else {
            return Some("Events from play have no session.".to_owned());
        };
        let (open, to) = two_names(&note, played);
        Some(match note.number == played.number {
            true => format!("You are editing {open}. Events from play go to {to}."),
            false => format!("Events from play go to {to}."),
        })
    }

    pub fn play_lock(&self) -> Option<&'static str> {
        match (self.running.is_some(), self.recording()) {
            (false, false) => None,
            (true, false) => Some("Pause or close the fight first."),
            (false, true) => Some("Stop recording first."),
            (true, true) => Some("Pause or close the fight and stop recording first."),
        }
    }

    pub fn send_next_event_to(&mut self, session: Option<Uuid>) {
        self.next_event = Some(session);
    }

    pub fn timeline_destination(&mut self) -> Option<Uuid> {
        self.next_event.unwrap_or_else(|| self.gv_list_playing())
    }

    pub fn follow_play_for_events(&mut self) {
        self.next_event = None;
    }

    fn label_of(&self, session: Uuid) -> Option<String> {
        Some(self.notes[self.place_of(session)?].label())
    }

    pub fn added_to_name(&self, session: Option<Uuid>) -> Option<String> {
        let note = &self.notes[self.place_of(session?)?];
        Some(format!("Session {}", note.number))
    }

    pub fn show_group_plan(&mut self) {
        if let Some(session) = self.group_session {
            self.open(session);
            if self.selected == self.group_session && !self.gv_locked() {
                self.agenda = Agenda::Open;
            }
        }
    }

    pub fn gv_editing_group_here(&self, group_open: bool) -> bool {
        group_open
            && self.group_session.is_some()
            && self.group_session == self.selected
            && self.agenda_open()
    }

    pub fn gv_menu_choose(
        &mut self,
        group: bool,
        file: &plan::AddFile,
        plan: &Plan<'_>,
    ) -> Result<(), String> {
        let link = plan::plan_link_to(plan, group, file)?;
        self.add_link_to_plan(&link)
    }

    pub fn forget_fight(&mut self) {
        self.fight = None;
    }

    pub fn gv_open_destination(&mut self, to: &crate::lookup::card::Destination) {
        use crate::lookup::card::Destination;
        match to {
            Destination::Timeline(id) => self.wants_event = Some(id.clone()),
            Destination::Nothing { words } => {
                self.acts.refuse(format!("No entry is named {words}."));
            }
            to => self.wants_destination = Some(to.clone()),
        }
    }

    pub fn gv_event_open(&self) -> bool {
        self.open_event.is_some()
    }

    pub fn gv_take_plan_focus(&mut self) -> bool {
        let focus = self.agenda == Agenda::FocusAdd;
        if focus {
            self.agenda = Agenda::Open;
        }
        focus
    }

    pub fn gv_group_opened(&mut self) {
        self.plan_group_refused = None;
        self.group_session = self.selected;
        self.show_group_plan();
    }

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
            let Some((plan, Ok(body))) = self.played_plan.as_ref().map(|plan| (plan, plan.body()))
            else {
                return self.no_groups.clone();
            };
            (TonightRead::Disk(plan.revision()), body)
        };
        let kept = self.tonight_links.as_ref();
        if let Some(kept) = kept.filter(|kept| kept.read == read && kept.files == files) {
            return kept.groups.clone();
        }
        let names = super::linked_names_in(&super::headings(body));
        let targets = targets();
        let groups = names.iter().filter_map(|link| targets.one_group(link));
        let groups = PlannedGroups::new(Arc::new(groups.collect()));
        self.tonight_links = Some(TonightLinks {
            read,
            files,
            groups: groups.clone(),
        });
        groups
    }

    /// The page shows another session or view: the result of its last Timeline act ends.
    pub fn gv_follow_context(&mut self) {
        if let Some(previous) = self.before_panel.take()
            && self.gv_note_of(previous).is_some()
            && !self.gv_locked()
        {
            self.select(Some(previous));
        }
        let context = Some((self.selected, self.view));
        if self.shown_context != context {
            self.shown_context = context;
            self.clear_notice();
        }
    }

    pub fn clear_notice(&mut self) {
        self.event_act = None;
    }

    /// Read the files on the disk at the next poll.
    pub fn check_files(&mut self) {
        self.last_check = None;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Sessions {
    pub fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|(job, _)| !job.is_held())
    }

    pub fn simulate_today(&mut self, date: &str) {
        self.today = Some(date.to_owned());
        let today = self.notes.iter().find(|note| note.date == date);
        self.today_note = today.map(|note| note.id);
    }

    pub fn simulate_job_finished(&mut self) {
        let session = self.selected.expect("an open session");
        let folder = self.folder.as_deref().expect("an open session folder");
        let path = new_recording_path(folder, session);
        self.job = Some((Job::held(path, processing::Progress::Reading), session));
        self.simulate_job_end(Ok(None));
    }

    pub fn simulate_job(&mut self, progress: processing::Progress) {
        let session = self.selected.expect("an open session");
        let path = self.recordings[0].path.clone();
        let parts = match &progress {
            processing::Progress::Transcribing { part, of } => Some((*part, *of)),
            processing::Progress::Asking { .. } => Some((1, 1)),
            _ => None,
        };
        if let Some((done, of)) = parts {
            let words = format!(
                "---\ntranscript_parts_done: {done}\ntranscript_parts: {of}\n---\n\nThe party held the bridge.\n"
            );
            splat_campaign::file_batch::outside::write(processing::transcript_path(&path), words)
                .expect("a raw transcript");
        }
        self.job = Some((Job::held(path, progress), session));
        self.processed = None;
        self.refresh_recordings();
    }

    pub fn simulate_job_end_warned(&mut self, words: &str) {
        let (job, _) = self.job.as_ref().expect("a job");
        splat_campaign::file_batch::outside::write(processing::warning_path(&job.recording), words)
            .expect("the warning");
        self.simulate_job_end(Ok(Some(words.to_owned())));
    }

    pub fn simulate_job_end(&mut self, result: Result<Option<String>, String>) {
        self.finish_job(result);
    }

    pub fn simulate_conflict(&mut self) {
        self.simulate_disk_change();
        let draft = self.draft.as_mut().expect("an open note");
        draft
            .body
            .own(|body| body.push_str("\nTyped before the outside edit.\n"));
        draft.edited();
        draft.save();
    }

    pub fn scan_folder_now(&mut self) {
        self.last_scan = None;
    }

    pub fn simulate_disk_change(&mut self) {
        let draft = self.draft.as_ref().expect("an open note");
        let text = fs::read_to_string(&draft.path).expect("the note");
        let text = format!("{text}\nWritten in Obsidian.\n");
        splat_campaign::file_batch::outside::write(&draft.path, text).expect("the note");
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
    use crate::timeline::Kind;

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
        let folder = tempfile::tempdir().unwrap();
        let recordings = folder.path().join("Recordings");
        fs::create_dir(&recordings).unwrap();
        let recording = recordings.join("Evening.wav");
        let summary = processing::summary_path(&recording);
        fs::write(&recording, crate::recording::wav_bytes(&[100])).unwrap();
        fs::write(&summary, "The session summary").unwrap();
        let mut page = Sessions::default();
        let session = Uuid::new_v4();
        let rail = |page: &Sessions| {
            page.rail_recording_status().map(|status| {
                (
                    status.word,
                    status.icon,
                    status.icon_color(),
                    status.word_color(),
                )
            })
        };
        let clean = colors().result.success;
        let warned = colors().result.warning;
        for (warning, icon, color) in [
            (None, icons::OK, clean),
            (Some("Check the result"), icons::WARN, warned),
        ] {
            let job = Job::held(recording.clone(), processing::Progress::Reading);
            page.move_processing(ProcessingMove::Start(job, session));
            page.move_processing(ProcessingMove::Finish(Ok(warning.map(str::to_owned))));
            assert_eq!(rail(&page), Some(("Processed", icon, color, color)));
        }

        let delete = |page: &mut Sessions, path: &Path| {
            page.confirm_delete = Some(super::super::RecordingShown::of(path));
            page.gv_delete_recording();
        };
        let latest = rail(&page);
        let other = recordings.join("Morning.wav");
        let other_summary = processing::summary_path(&other);
        fs::write(&other_summary, "Another summary").unwrap();
        delete(&mut page, &other);
        assert!(!other_summary.exists());
        assert_eq!(
            rail(&page),
            latest,
            "another recording's delete keeps this result"
        );

        page.confirm_delete = Some(super::super::RecordingShown::of(&recording));
        let moved = folder.path().join("Moved");
        fs::rename(&recordings, &moved).unwrap();
        page.gv_delete_recording();
        assert_eq!(rail(&page), latest, "a moved folder keeps its result");
        fs::rename(&moved, &recordings).unwrap();

        let fail = |code| super::super::FAILING_REMOVES.with(|current| current.set(code));
        fail(Some(13));
        delete(&mut page, &recording);
        fail(None);
        assert_eq!(fs::read_to_string(&summary).unwrap(), "The session summary");
        assert_eq!(
            rail(&page),
            latest,
            "a refused delete keeps the completed result"
        );

        // The summary is gone even when the system refuses the WAV at the end of the delete.
        super::super::FAILING_ONLY.with(|name| *name.borrow_mut() = Some("Evening.wav".into()));
        fail(Some(13));
        delete(&mut page, &recording);
        fail(None);
        super::super::FAILING_ONLY.with(|name| *name.borrow_mut() = None);
        assert!(recording.exists() && !summary.exists());
        assert_eq!(rail(&page), None);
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

        // A sync between the footer and its press must keep the new file.
        let revision = sessions.template_draft.as_ref().unwrap().revision();
        sessions.apply_draft_act(true, revision, DraftAct::Overwrite);
        let stale = ticket(&sessions);
        fs::write(&a, "New outside edit").unwrap();
        sessions.gv_draft_press(undo(stale), true);
        assert_eq!(fs::read_to_string(&a).unwrap(), "New outside edit");
        assert_eq!(
            sessions.template_error.as_deref(),
            Some(crate::library::NOTE_CHANGED.as_str())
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
                .is_some_and(|error| error == super::super::NOTE_CHANGED),
            "Undo overwrite refuses a missing file"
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
    fn a_partial_session_restore_finishes_on_retry() {
        use splat_campaign::file_batch::trash;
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
        sessions.confirm_delete_session(&book, ask);
        let lines = sessions.gv_deleted_footer(&PaneFrame::new());
        assert!(!first.exists() && !second.exists());
        let undo = || {
            lines
                .iter()
                .find_map(|line| line.press_undo())
                .unwrap()
                .ticket
                .unwrap()
        };
        fs::write(second, "Occupied").unwrap();
        sessions.undo_delete_session(undo());
        assert!(
            sessions
                .notice()
                .is_some_and(|notice| notice.words.contains("already exists"))
                && fs::read_to_string(first).unwrap() == before
                && fs::read(second).unwrap() == b"Occupied",
            "The partial restore reports the blocked file"
        );
        fs::remove_file(second).unwrap();
        sessions.undo_delete_session(undo());
        assert!(
            fs::read_to_string(second).ok().as_ref() == Some(&before)
                && sessions.deleted_sessions.get_by(&undo()).is_none(),
            "The retry finishes"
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
                "Splat has no permission to save Copy.md. Give your user account permission to change the file and its folder."
            )
        );
        failing(None);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let (id, undo) = super::super::new_identity(dir.path(), None, &target(&path)).unwrap();
        let after = fs::read(&path).unwrap();
        failing(Some(28));
        assert_eq!(
            undo.restore_session().err().as_deref(),
            Some(
                "The disk is full, so Splat cannot save Copy.md. Free some space on the disk, then try again."
            )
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
        sessions.kept_lines(&frame, &mut messages);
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
        let _ = sessions.kept_press(Press {
            id: SessionAct::UndoIdentity,
            ticket: Some(stale),
        });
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
            sessions.kept_lines(&frame, &mut messages);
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
            let _ = sessions.kept_press(lines[0].press_undo().unwrap());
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
        let _ = sessions.kept_press(lines[0].press_undo().unwrap());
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
        let _ = sessions.kept_press(Press {
            id: SessionAct::UndoIdentity,
            ticket: Some(ticket),
        });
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

    fn linked_note(dir: &Path, number: u32, date: &str, template: &str) -> Note {
        create_note(
            dir,
            &NewNote {
                number,
                title: "",
                date,
                campaign: "Test",
                template,
            },
        )
        .unwrap()
    }

    #[test]
    fn link_update_checks_only_the_written_note_on_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        let note = linked_note(
            dir.path(),
            1,
            "2026-11-03",
            &format!("Original words. [[Timeline#^{id}|Long rest]]"),
        );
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
        let second = linked_note(
            dir.path(),
            2,
            "2026-11-04",
            &format!("[[Timeline#^{day}|Day 1]]"),
        );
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
        let notes = [1, 2].map(|number| linked_note(dir.path(), number, "2026-01-01", &body));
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
        let check_original = || {
            for (note, before) in notes.iter().zip(&original) {
                assert_eq!(fs::read(&note.path).unwrap(), *before);
            }
        };
        let restore_original = || {
            for (note, before) in notes.iter().zip(&original) {
                fs::write(&note.path, before).unwrap();
            }
        };
        // Merely renaming never writes a note.
        check_original();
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
        check_original();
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
        restore_original();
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
        let mut changes = prepare();
        changes[1].0.conflict_with_followed();
        let mut sessions = Sessions::default();
        sessions.update_event_link_notes(&id, changes, title());
        check_original();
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
        restore_original();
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
                    .map(|write| write.saved.path().to_owned())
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
        sessions.post_notice(
            Tone::Success,
            "“Session 1” is processed.".into(),
            Some(a),
            true,
        );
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

    fn bridge_fight(run: Uuid) -> timeline::RunFact {
        timeline::RunFact {
            id: run,
            copied_from: None,
            name: "Bridge Ambush".into(),
            round: 2,
            state: timeline::RunState::Running,
            steps: 1,
        }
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
        let sessions = Sessions::default();
        book.open_fight = Some(bridge_fight(run));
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
                running: fight.then(Uuid::new_v4),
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
                sessions.running = None;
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

        assert!(sessions.save_for_close(false, &Book::default()));
        assert_eq!(sessions.gv_form().unwrap().title, "New session");
        assert_eq!(sessions.gv_new_template_name(), None);
        assert_eq!(fs::read_to_string(note).unwrap(), outside);
        assert_eq!(fs::read_to_string(path).unwrap(), "Their template");
        sessions.recover(&mut drafts);
        assert!(
            !drafts.is_open(draft_key::SESSION_NOTE) && !drafts.is_open(draft_key::TEMPLATE_BODY)
        );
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
        sessions.gv_form_create(&Book::default());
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
        assert!(!sessions.folder_unsaved());
        assert_eq!(sessions.gv_new_template_name(), None);
        assert_eq!(
            sessions.scene_drafts.line(),
            Some((second.id, "Cross the pass"))
        );
        assert_eq!(sessions.gv_form().unwrap().date, "2026-");
        sessions.gv_form_set(FormField::Date, "2026-12-12");
        sessions.gv_form_create(&Book::default());
        assert!(sessions.gv_form().unwrap().error.is_some());
        assert_eq!(fs::read(&second.path).unwrap(), outside);

        sessions.gv_form_cancel();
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
        sessions.gv_form_create(&Book::default());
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
        sessions.gv_form_create(&Book::default());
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
        sessions.gv_form_create(&Book::default());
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
        use splat_content_ui::note_editor::history::{Edit, selection_in};
        let (path, now, ..) = sessions.gv_template().unwrap().file.unwrap();
        let range = 0..now.words.len();
        let at = selection_in(&now.words, range.clone(), false);
        let edit = Edit::alone(range, "The party reached the river.".to_owned(), at, at);
        sessions
            .gv_template_edit(&path, now.revision, edit)
            .unwrap();
        super::super::FAILING_WRITES.set(Some(28));
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert!(
            sessions.folder.as_ref() == Some(&moved_a2) && sessions.busy_with_edit(),
            "a failed template must stay with its folder"
        );
        super::super::FAILING_WRITES.set(None);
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

    /// A run moved to this session shows its Undo here, and the Undo puts the event back.
    #[test]
    fn move_run_undo_restores_the_event() {
        let [old, new, run] = [1, 2, 3].map(Uuid::from_u128);
        let folder = tempfile::tempdir().unwrap();
        let mut page = Sessions {
            folder: Some(folder.path().into()),
            selected: Some(new),
            ..Default::default()
        };
        let mut book = Book::default();
        book.open(Some(folder.path()));
        let fight = book.add(Kind::Encounter, Some(old));
        book.edit_event(&fight, |event| event.run = Some(run));
        page.move_run_to_session(&mut book, run, new);
        assert_eq!(book.events()[0].session, Some(new));
        assert!(book.undo(page.gv_event_act().unwrap()));
        assert_eq!(book.events()[0].session, Some(old));
    }
}
