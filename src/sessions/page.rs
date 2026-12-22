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
    pub acts: design::acts::Acts<Sessions>,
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
    pub event_act: Option<design::ResultOrder>,
    pub reading: Option<Reading>,
    pub(super) other_readings: Vec<Reading>,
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

pub fn old_session() -> Status<'static> {
    Status {
        icon: icons::WARN,
        word: "Old session",
        color: colors().result.warning,
    }
}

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

    pub fn events_session(&mut self, group_open: bool) -> Option<Uuid> {
        match self.group_session.filter(|_| group_open) {
            Some(id) => Some(id),
            None => self.gv_list_playing(),
        }
    }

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

    pub fn just_saved(&self) -> bool {
        self.saved_at.is_some()
    }

    pub fn simulated_recording_input(&self) -> Option<&str> {
        self.live.as_ref()?.recorder.simulated_input.as_deref()
    }

    pub fn gv_draft_state(&self) -> Option<&DraftState> {
        Some(&self.draft.as_ref()?.state)
    }

    pub fn gv_note_words(&self, view: &crate::sessions::NoteView) -> Option<String> {
        let words = self.gv_note_snapshot()?.words;
        let start = match view {
            crate::sessions::NoteView::Panel => crate::sessions::notes_part_start(&words),
            _ => 0,
        };
        Some(words[start..].to_owned())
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
    use crate::sessions::list_recordings;
    use crate::timeline::Kind;

    fn two_campaigns() -> ([tempfile::TempDir; 2], [Campaign; 2]) {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let campaigns = [0, 1].map(|at| {
            let id = Uuid::from_u128(at as u128 + 1);
            let campaign = Campaign::local(id, format!("Campaign {at}"), dirs[at].path());
            let document = crate::content_workspace::CampaignDocument::new(&campaign);
            document.unwrap().save().unwrap();
            let folder = super::super::open_folder(&campaign).unwrap();
            if at == 0 {
                let templates = folder.join(super::super::TEMPLATES);
                fs::create_dir_all(&templates).unwrap();
                fs::write(templates.join("Mine.md"), "Mine").unwrap();
            }
            note_in(&folder, 1, "One", "");
            campaign
        });
        (dirs, campaigns)
    }

    fn note_in(folder: &Path, number: u32, title: &str, template: &str) -> Note {
        let new = NewNote {
            number,
            title,
            date: "2026-11-01",
            campaign: "Test",
            template,
        };
        create_note(folder, &new).unwrap()
    }

    fn opened(campaign: &Campaign) -> (Sessions, Book) {
        let (mut sessions, mut book) = (Sessions::default(), Book::default());
        sessions.poll(&StateContext::new(), Some(campaign), &mut book);
        (sessions, book)
    }

    fn typed(draft: &mut Draft, words: &str) {
        draft.body.own(|body| body.push_str(words));
        draft.edited();
    }

    /// Press the newest Undo with this label. The answer is why it did nothing.
    fn undo(sessions: &mut Sessions, label: &str) -> Option<String> {
        let mut acts = sessions.acts.newest_first();
        let act = acts.find(|act| act.undo.as_deref() == Some(label));
        let id = act.unwrap_or_else(|| panic!("{label}")).id;
        drop(acts);
        design::acts::undo(sessions, |sessions| &mut sessions.acts, id);
        let mut acts = sessions.acts.newest_first();
        acts.find(|act| act.id == id)?.refused.clone()
    }

    fn says(sessions: &Sessions, words: &str) -> bool {
        let mut acts = sessions.acts.newest_first();
        acts.any(|act| act.words.contains(words))
    }

    #[test]
    fn a_stalled_recorder_keeps_its_file_and_starts_again_in_its_session() {
        let ctx = StateContext::new();
        let mut settings = ProcessingSettings::default();
        settings.poll(&ctx);
        settings.simulate_input("table.mic");
        let dir = tempfile::tempdir().unwrap();
        let [session, other] = [1, 2].map(Uuid::from_u128);
        let mut book = Book::default();
        let mut sessions = Sessions {
            folder: Some(dir.path().to_owned()),
            selected: Some(session),
            ..Sessions::default()
        };
        sessions.start_recording(&settings, session).unwrap();
        sessions.simulate_recorder_health(Health::Stalled);
        let recorder = &sessions.live.as_ref().unwrap().recorder;
        let (private, first) = (
            recorder.path().to_owned(),
            recorder.destination().to_owned(),
        );
        settings.simulate_input("unplugged.mic");
        settings.look_again();
        sessions.record_again(&settings, session, &ctx);
        assert!(
            private.exists() && sessions.recording(),
            "no input, no restart"
        );
        settings.poll(&ctx);
        settings.simulate_input("table.mic");
        let recorder = &mut sessions.live.as_mut().unwrap().recorder;
        let release = recorder.delay_stop();
        sessions.simulate_recorder_health(Health::Stalled);
        sessions.record_again(&settings, session, &ctx);
        assert!(
            private.exists() && !first.exists(),
            "a slow child still owns its WAV"
        );
        assert_eq!(sessions.recording_status().unwrap().word, "Restarting");
        sessions.selected = Some(other);
        release.send(()).unwrap();
        let start = std::time::Instant::now();
        let mut wait = |sessions: &mut Sessions, more: fn(&Sessions) -> bool| {
            while more(sessions) {
                sessions.poll(&ctx, None, &mut book);
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        wait(&mut sessions, |sessions| {
            let live = sessions.live.as_ref();
            live.is_some_and(|live| live.recorder.finishing())
        });
        assert_eq!(
            sessions.live.as_ref().expect("a new recording").session,
            session
        );
        assert!(first.exists() && !private.exists());
        let release = sessions.live.as_mut().unwrap().recorder.delay_stop();
        sessions.simulate_recorder_health(Health::Stalled);
        sessions.record_again(&settings, session, &ctx);
        sessions.stop_recording(&ctx);
        assert_eq!(sessions.recording_status().unwrap().word, "Stopping");
        release.send(()).unwrap();
        wait(&mut sessions, Sessions::recording);
        assert_eq!(list_recordings(dir.path(), session).len(), 2);
        assert!(list_recordings(dir.path(), other).is_empty());
    }

    #[test]
    fn a_refused_delete_keeps_the_recording_and_its_result() {
        let folder = tempfile::tempdir().unwrap();
        let recordings = folder.path().join("Recordings");
        fs::create_dir(&recordings).unwrap();
        let recording = recordings.join("Evening.wav");
        let summary = processing::summary_path(&recording);
        fs::write(&recording, crate::recording::wav_bytes(&[100])).unwrap();
        fs::write(&summary, "The session summary").unwrap();
        let mut page = Sessions::default();
        page.job = Some((
            Job::held(recording.clone(), processing::Progress::Reading),
            Uuid::new_v4(),
        ));
        page.finish_job(Ok(None));
        let word = |page: &Sessions| page.recording_line().map(|(status, ..)| status.word);
        assert_eq!(word(&page), Some("Processed"));
        let delete = |page: &mut Sessions, only: Option<&str>, code| {
            super::super::FAILING_ONLY.set(only.map(str::to_owned));
            super::super::FAILING_REMOVES.set(code);
            page.confirm_delete = Some(super::super::RecordingShown::of(&recording));
            page.delete_recording();
            super::super::FAILING_REMOVES.set(None);
            super::super::FAILING_ONLY.set(None);
        };
        delete(&mut page, None, Some(13));
        assert_eq!(fs::read_to_string(&summary).unwrap(), "The session summary");
        assert_eq!(word(&page), Some("Processed"));
        delete(&mut page, Some("Evening.wav"), Some(13));
        assert!(recording.exists() && !summary.exists());
        delete(&mut page, None, None);
        assert!(!recording.exists() && word(&page).is_none());
    }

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
    fn undo_of_reload_and_overwrite_puts_back_the_exact_words() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let ctx = StateContext::new();
        sessions.select_template("Mine");
        let note = sessions.gv_selected_note().unwrap().path.clone();
        let template = sessions.template_draft.as_ref().unwrap().path.clone();
        for (is_template, path) in [(false, note), (true, template)] {
            let name = match is_template {
                true => "Mine",
                false => "Session 1: One",
            };
            let draft = |sessions: &mut Sessions| match is_template {
                true => sessions.template_draft.clone().unwrap(),
                false => sessions.draft.clone().unwrap(),
            };
            let write = |sessions: &mut Sessions, words: &str| {
                typed(
                    match is_template {
                        true => sessions.template_draft.as_mut().unwrap(),
                        false => sessions.draft.as_mut().unwrap(),
                    },
                    words,
                );
            };
            let saved = fs::read_to_string(&path).unwrap();
            let outside = format!("{saved}Outside\r\n");
            write(&mut sessions, "Mine alone.\n");
            fs::write(&path, &outside).unwrap();
            sessions.flush();
            let first = draft(&mut sessions).revision();
            let mine = draft(&mut sessions).body.as_str().to_owned();
            sessions.draft_act(is_template, first, DraftAct::Reload);
            assert!(draft(&mut sessions).body.as_str().contains("Outside"));
            sessions.poll(&ctx, Some(&campaign), &mut book);
            assert_eq!(undo(&mut sessions, &format!("Undo reload {name}")), None);
            assert_eq!(draft(&mut sessions).body.as_str(), mine);
            assert_eq!(fs::read_to_string(&path).unwrap(), outside);

            let outside = format!("{outside}Newer\r\n");
            fs::write(&path, &outside).unwrap();
            sessions.last_check = None;
            sessions.poll(&ctx, Some(&campaign), &mut book);
            sessions.draft_act(is_template, first, DraftAct::Overwrite);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                outside,
                "an old press cannot approve a newer file"
            );
            let overwrite = format!("Undo overwrite {name}");
            let now = draft(&mut sessions).revision();
            sessions.draft_act(is_template, now, DraftAct::Overwrite);
            let written = fs::read_to_string(&path).unwrap();
            assert!(written.ends_with("Mine alone.\n"));
            sessions.poll(&ctx, Some(&campaign), &mut book);
            splat_campaign::file_batch::fail_read(Some(&path));
            assert!(undo(&mut sessions, &overwrite).is_some());
            sessions.poll(&ctx, Some(&campaign), &mut book);
            splat_campaign::file_batch::fail_read(None);
            assert_eq!(fs::read_to_string(&path).unwrap(), written);
            assert_eq!(
                undo(&mut sessions, &overwrite),
                None,
                "an unreadable file keeps the Undo for another press"
            );
            sessions.flush();
            assert_eq!(fs::read_to_string(&path).unwrap(), outside);
            assert_eq!(draft(&mut sessions).body.as_str(), mine);

            let now = draft(&mut sessions).revision();
            sessions.draft_act(is_template, now, DraftAct::Overwrite);
            fs::write(&path, &saved).unwrap();
            assert!(undo(&mut sessions, &overwrite).is_some());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                saved,
                "a file that changed since keeps its words"
            );
            sessions.flush();
        }
    }

    #[test]
    fn a_deleted_template_waits_for_its_folder_and_ends_with_its_campaign() {
        let (_dirs, [a, b]) = two_campaigns();
        let (mut sessions, mut book) = opened(&a);
        sessions.select_template("Mine");
        let path = sessions.template_draft.as_ref().unwrap().path.clone();
        sessions.gv_delete_template("Mine");
        assert!(!path.exists());
        let folder = path.parent().unwrap();
        let away = folder.with_file_name("Offline");
        fs::rename(folder, &away).unwrap();
        assert!(undo(&mut sessions, "Undo delete Mine").is_some());
        assert!(!folder.exists());
        fs::rename(away, folder).unwrap();
        assert_eq!(undo(&mut sessions, "Undo delete Mine"), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "Mine");
        sessions.gv_delete_template("Mine");
        sessions.poll(&StateContext::new(), Some(&b), &mut book);
        assert!(sessions.acts.is_empty() && !path.exists());
    }

    #[test]
    fn a_copy_becomes_a_separate_session_until_undo() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, _) = opened(&campaign);
        let note = sessions.gv_selected_note().unwrap().clone();
        let before = fs::read_to_string(&note.path).unwrap();
        let copy = note.path.with_file_name("Session 1 - Copy.md");
        let label = "Undo separate session";
        let separate = |sessions: &mut Sessions| {
            fs::write(&copy, &before).unwrap();
            sessions.refresh();
            let also = &sessions.gv_note_of(note.id).unwrap().also;
            let claims = also.first().cloned().expect("a copy");
            sessions.separate_copy(note.id, &claims);
            claims
        };
        fs::write(&copy, &before).unwrap();
        sessions.refresh();
        let also = sessions.gv_note_of(note.id).unwrap().also[0].clone();
        let other = before.replace(&note.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&also, &other).unwrap();
        sessions.separate_copy(note.id, &also);
        assert!(says(&sessions, "no longer belongs to that session"));
        assert_eq!(fs::read_to_string(&also).unwrap(), other);
        fs::write(&also, &before).unwrap();

        let path = separate(&mut sessions);
        let after = fs::read_to_string(&path).unwrap();
        assert_ne!(after, before);
        let own = sessions.notes.iter().find(|note| note.path == path);
        let own = own.expect("its own session").id;
        sessions.select(Some(own));
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Date, "2026-");
        assert!(undo(&mut sessions, label).unwrap().contains("draft"));
        sessions.leave_form();
        assert!(undo(&mut sessions, label).unwrap().contains("draft"));
        sessions.gv_edit_details();
        sessions.gv_form_cancel();
        typed(sessions.draft.as_mut().unwrap(), "Unsaved.");
        assert!(undo(&mut sessions, label).unwrap().contains("draft"));
        assert_eq!(fs::read_to_string(&path).unwrap(), after);
        sessions.draft.as_mut().unwrap().reload().unwrap();
        assert_eq!(undo(&mut sessions, label), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);

        let path = separate(&mut sessions);
        fs::write(&path, "Other words").unwrap();
        assert!(undo(&mut sessions, label).is_some());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Other words");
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

    #[test]
    fn a_link_update_and_its_undo_write_only_the_links() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let folder = sessions.folder.clone().unwrap();
        let id = book.add(Kind::LongRest, None);
        book.edit_event(&id, |event| event.title = "Rest at the mill".into());
        book.renamed_links
            .insert(id.clone(), vec!["Long rest".into()]);
        let body = format!(
            "[[Timeline#^{id}|Long rest]] and [[Timeline#^{id}|our rest]].\n\n| [[Timeline#^{id}\\|Long rest]] |\n"
        );
        let paths = [2, 3].map(|number| note_in(&folder, number, "", &body).path);
        let read = || [0, 1].map(|at| fs::read_to_string(&paths[at]).unwrap());
        let before = read();
        sessions.refresh();
        let offer = sessions.event_link_offer(&book, &id).expect("an offer");
        assert_eq!(offer.label, "Update 4 links");
        assert_eq!(read(), before, "the offer writes nothing");
        let new = before
            .clone()
            .map(|text| text.replace("|Long rest]]", "|Rest at the mill]]"));
        sessions.update_event_links(&book, &id);
        assert_eq!(read(), new);
        assert!(sessions.event_link_offer(&book, &id).is_none());
        let label = "Undo link update";
        let outside = format!("{}Outside.\n", new[1]);
        fs::write(&paths[1], &outside).unwrap();
        assert!(undo(&mut sessions, label).is_some());
        assert_eq!(read(), [before[0].clone(), outside.clone()]);
        fs::write(&paths[1], &new[1]).unwrap();
        assert_eq!(
            undo(&mut sessions, label),
            None,
            "the rest comes back later"
        );
        assert_eq!(read(), before);

        // The open note is in conflict, so no note changes.
        let second = sessions.notes.iter().find(|note| note.path == paths[1]);
        let second = second.unwrap().id;
        sessions.select(Some(second));
        typed(sessions.draft.as_mut().unwrap(), "Mine.");
        fs::write(&paths[1], &outside).unwrap();
        sessions.flush();
        sessions.update_event_links(&book, &id);
        assert!(says(&sessions, "No links changed."));
        assert_eq!(read(), [before[0].clone(), outside]);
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
                sessions.running = None;
                sessions.follow_fight(&Book::default());
                sessions.stop_recording(&StateContext::new());
                assert_eq!(sessions.current_link(), link, "{case}: between activities");
                assert!(sessions.gv_end_play());
                assert_eq!(sessions.current_link(), None, "{case}: End play");
                assert!(!sessions.party_bar_shows());
            }
        }
    }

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
            assert!(!sessions.list_open(), "{case}");
        }
        sessions.selected = Some(note.id);
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
        sessions.toggle_list();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, true));
    }

    #[test]
    fn recovered_conflicts_leave_the_forms_behind_them_intact() {
        let (_dirs, [a, _]) = two_campaigns();
        let ctx = StateContext::new();
        let mut book = Book::default();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.select_template("Mine");
        sessions.gv_new_template();
        sessions.gv_set_new_template_name("New template");
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "New session");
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
        assert_eq!(sessions.form.as_ref().unwrap().title, "New session");
        assert_eq!(sessions.gv_new_template_name(), None);
        assert_eq!(fs::read_to_string(note).unwrap(), outside);
        assert_eq!(fs::read_to_string(path).unwrap(), "Their template");
        sessions.recover(&mut drafts);
        assert!(
            !drafts.is_open(draft_key::SESSION_NOTE) && !drafts.is_open(draft_key::TEMPLATE_BODY)
        );
    }

    #[test]
    fn recovered_session_work_keeps_its_owner_and_the_details_it_opened_with() {
        let (_dirs, [a, b]) = two_campaigns();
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
        assert_eq!(sessions.form.as_ref().unwrap().date, "2026-");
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
        assert_eq!(sessions.form.as_ref().unwrap().date, "2026-");
        sessions.gv_form_set(FormField::Date, "2026-12-12");
        sessions.gv_form_create(&Book::default());
        assert!(sessions.form.as_ref().unwrap().error.is_some());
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
        assert_eq!(sessions.form.as_ref().unwrap().title, "Third");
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
        assert!(sessions.focus_form == Some(FormField::Title));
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

    #[test]
    fn the_new_session_form_reads_its_template_at_the_press_and_keeps_to_its_campaign() {
        let (_dirs, [a, b]) = two_campaigns();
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
            sessions.gv_form_set(FormField::Template, "Mine");
            sessions.gv_form_set(FormField::Title, title);
        };
        // Changed outside before Create: the note holds the template as the folder has it.
        open(&mut sessions, "Unsent");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        drafts.restart();
        let mut sessions = Sessions::default();
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        assert_eq!(sessions.form.as_ref().unwrap().title, "Unsent");
        assert_eq!(
            sessions.notes.len(),
            1,
            "recovery does not create the session"
        );
        let folder = sessions.folder.clone();
        sessions.set_folder_text("Other");
        let waits = sessions.folder_wait(&book).is_some();
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert!(
            waits && sessions.folder == folder,
            "both the warning and the press wait for the new session"
        );
        sessions.discard_folder();
        assert_eq!(
            sessions.form.as_ref().map(|form| form.template.clone()),
            Some("Mine".to_owned())
        );
        fs::write(&mine, "Changed outside").unwrap();
        sessions.gv_form_set(FormField::Number, " 2 ");
        let preview = sessions.form_ready().unwrap().unwrap();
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
            sessions.form.as_ref().map(|form| form.template.clone()),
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
        let form = sessions.form.as_ref().expect("the form stays");
        assert_eq!(form.title, "Second", "the form keeps its words");
        assert!(sessions.form_ready().is_err());
        // Another campaign and back: the switch ends A's form; B's form offers B's templates.
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(sessions.form.is_none(), "a switch ends the form");
        sessions.gv_open_form();
        assert_eq!(
            sessions.form.as_ref().map(|form| form.template.clone()),
            Some(super::super::BUILT_IN_TEMPLATES[0].0.to_owned())
        );
        assert!(
            sessions
                .templates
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
            sessions.form.as_ref().map(|form| form.template.clone()),
            Some(super::super::BUILT_IN_TEMPLATES[0].0.to_owned()),
            "the last template is A's: B starts at the standard one"
        );
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.form.is_none(), "back in A, the form is not B's");
    }

    #[test]
    fn a_folder_move_a_lost_folder_and_an_empty_folder() {
        let (_dirs, [a, b]) = two_campaigns();
        let ctx = StateContext::new();
        let (mut sessions, mut book) = opened(&a);
        sessions.set_folder_text("Moved");
        sessions.folder_act(&book, FolderAct::Move);
        assert!(says(&sessions, "Moved 1 note and 1 template to Moved."));
        let moved = a.path.join("Moved");
        let aside = a.path.join("Kept aside");
        fs::rename(&moved, &aside).unwrap();
        sessions.refresh();
        assert!(sessions.folder_missing());
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(!sessions.folder_missing());
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.folder.is_none() && !sessions.folder_unsaved());
        sessions.poll(&ctx, Some(&b), &mut book);
        fs::rename(&aside, &moved).unwrap();
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(!sessions.folder_missing() && sessions.notes.len() == 1);

        fs::create_dir_all(a.path.join("Empty")).unwrap();
        sessions.set_folder_text("Empty");
        sessions.select_template("Mine");
        typed(sessions.template_draft.as_mut().unwrap(), " The river.");
        super::super::FAILING_WRITES.set(Some(28));
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        super::super::FAILING_WRITES.set(None);
        assert_eq!(
            sessions.folder.as_ref(),
            Some(&moved),
            "a template that is not saved stays with its folder"
        );
        sessions.flush();
        let template = moved.join(super::super::TEMPLATES).join("Mine.md");
        assert_eq!(fs::read_to_string(template).unwrap(), "Mine The river.");
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert_eq!(sessions.folder, Some(a.path.join("Empty")));
        assert!(sessions.notes.is_empty() && sessions.draft.is_none());
        assert!(sessions.links().is_empty());
    }

    #[test]
    fn a_fight_moves_to_the_new_session_and_back() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let (old, run) = (sessions.selected.unwrap(), Uuid::new_v4());
        let fight = book.add(Kind::Encounter, Some(old));
        book.edit_event(&fight, |event| event.run = Some(run));
        let new = note_in(sessions.folder.as_ref().unwrap(), 2, "", "").id;
        sessions.refresh();
        sessions.select(Some(new));
        book.open_fight = Some(bridge_fight(run));
        sessions.wants_move_run = Some((run, new));
        sessions.move_run_here(&mut book);
        assert_eq!(book.events()[0].session, Some(new));
        let id = sessions.event_act.expect("its Undo");
        design::acts::undo(&mut book, |book| &mut book.acts, id);
        assert_eq!(book.events()[0].session, Some(old));
    }
}
