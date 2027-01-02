//! The state of the Sessions page: notes, templates and recordings, one campaign at a time.
//! The recorder and the processing job keep going while the DM uses other pages.
#[cfg(test)]
use super::create_note;
use super::{
    ActFault, Clip, DEFAULT_FOLDER, Draft, DraftState, FolderSetting, Names, NewNote, Note,
    Recording, StorageFiles, Template, body_of, clip::new_recording_path, insert_in_note,
    insert_in_plan, list_templates, parts_of, plain_links, recording_title, said_of_plan,
    without_own_heading,
};
use crate::design::{self, SaveWord, Status, memo::Changed};
use crate::processing::settings::{ProcessingSettings, SettingsLink};
use crate::processing::{self, Job};
use crate::recording::{Health, Recorder};
use crate::saved_runs::SavedRuns;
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
use splat_content_ui::requests::{Ask, LINK_INDEX};
pub use splat_content_ui::session_notes::FolderFault;
use splat_session_records::encounters::{PlannedGroups, PlannedIn};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

#[path = "carry.rs"]
mod carry;
#[path = "evening.rs"]
pub mod evening;
#[path = "files.rs"]
mod files;
#[path = "forms.rs"]
mod forms;
#[path = "journey.rs"]
mod journey;
#[path = "links.rs"]
mod links;
#[path = "list.rs"]
mod list;
#[path = "note.rs"]
mod note;
#[path = "old_notes.rs"]
pub(super) mod old_notes;
pub use old_notes::OldNote;
#[path = "panel.rs"]
mod panel;
#[path = "plan.rs"]
mod plan;
#[path = "plan_order.rs"]
mod plan_order;
#[path = "play.rs"]
pub mod play;
#[path = "recap.rs"]
mod recap;
#[path = "recordings.rs"]
mod recordings;
#[path = "rewards.rs"]
mod rewards;
#[path = "threads.rs"]
pub mod threads;
pub use files::{DraftAct, FolderAct, NewTemplate, SessionCopies, SessionRemoval};
pub use forms::{CloseWork, Form, FormField, FormFocus};
pub use journey::{RoadFight, road_key};
pub use links::{LinkOffer, WrittenRead, event_key};
pub use list::ListModel;
pub use note::{EmbedFrom, NOTE_WAITS, NotePreview, NotePreviews, PreviewContent};
use panel::PanelState;
pub use panel::{Notebook, NotesPanel, Panel};
pub use plan::{
    AddFile, AddNames, PlanAct, PlannedFight, PlayedFault, Reveal, Row, Rows, What, in_party_order,
    planned_fight, scene_logs,
};
pub use plan_order::{Item, RowId};
pub use recap::LastTimeView;
use recap::{excerpt_source, recorded_events, words_to_read};
pub(in crate::sessions) use recap::{plain_words, written_prose};
pub use recordings::{
    Live, Notice, ProcessBlock, Reading, ReadingScroll, RecordRequest, clock, processing_llm,
    recording_destination,
};
pub use rewards::{RewardOffer, RewardRow, RewardStatus, RunRewards};

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);
const SCAN_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Default, PartialEq)]
pub enum View {
    #[default]
    Notes,
    Templates,
}

pub struct Plan<'a> {
    pub targets: Arc<plan::Targets>,
    pub fights: &'a [PlanFight],
    pub fight_of_run: &'a HashMap<Uuid, usize>,
    pub saved_runs: &'a crate::saved_runs::SavedRuns,
    pub saved_runs_revision: design::memo::Revision,
    pub fights_revision: design::memo::Revision,
    pub groups: &'a [Arc<crate::encounter_run::RunGroup>],
    pub group_blocked: Option<&'a str>,
    pub initiative_blocked: Option<&'a str>,
    pub arrivals_open: bool,
    pub arrivals_source: Option<Uuid>,
    pub blocked: Option<&'a str>,
    pub draft_fight: &'a dyn Fn(Uuid) -> Option<crate::encounters::DraftFight>,
    pub fight_blocked: &'a dyn Fn(Uuid, Option<&crate::encounter_run::RunTarget>) -> Option<String>,
    pub run_directory: Option<PathBuf>,
    pub open_fight: Option<OpenFight>,
    pub party: &'a [Uuid],
    pub tables: &'a splat_campaign::loot::Tables,
}

/// The fight that is open now.
pub struct OpenFight {
    /// The place in `Plan::fights` of its encounter, until the event of the run takes the plan line.
    pub planned: Option<usize>,
    /// `Round 2`.
    pub words: String,
    /// The act that goes to it.
    pub back: &'static str,
}

#[cfg(test)]
impl Plan<'_> {
    fn empty(revision: design::memo::Revision) -> Self {
        static NO_FIGHTS: std::sync::LazyLock<HashMap<Uuid, usize>> =
            std::sync::LazyLock::new(HashMap::new);
        Self {
            targets: Default::default(),
            fights: &[],
            fight_of_run: &NO_FIGHTS,
            saved_runs: crate::saved_runs::SavedRuns::none(),
            saved_runs_revision: revision,
            fights_revision: revision,
            groups: &[],
            group_blocked: None,
            initiative_blocked: None,
            arrivals_open: false,
            arrivals_source: None,
            blocked: None,
            draft_fight: &|_| None,
            fight_blocked: &|_, _| None,
            run_directory: None,
            open_fight: None,
            party: &[],
            tables: splat_campaign::loot::Tables::of(None),
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum EventTarget {
    #[default]
    Latest,
    Interrupted(Option<Uuid>),
    Unassigned,
    Playing(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    No,
    NoNote,
    Session(Uuid),
}

struct TonightLinks {
    read: (Uuid, u64),
    files: design::memo::Revision,
    groups: PlannedGroups,
}

#[derive(Default)]
pub struct Sessions {
    pub acts: design::acts::Acts<Sessions>,
    pub thread_acts: design::acts::Acts<Sessions>,
    left: HashMap<Option<Uuid>, HashMap<String, (files::Left, u64)>>,

    campaign: Option<Campaign>,
    /// Read this file again to verify the session folder without walking the campaign.
    manifest: Option<super::CampaignDocument>,
    folder: Option<PathBuf>,
    /// What the last read of the folder found.
    folder_error: Option<FolderFault>,
    /// Why the last press in the settings did not change the folder. A read of the folder leaves it:
    /// it ends when the DM changes the field, presses again or discards.
    folder_decision: files::FolderDecision,
    /// What the field started with. A retry can open a repaired file during an edit.
    folder_base: Option<FolderSetting>,
    folder_text: String,
    saved_folder_text: String,
    old_write: old_notes::OldWrite,
    #[cfg(any(test, feature = "test-support"))]
    hold_old_write: Option<std::sync::mpsc::Receiver<()>>,
    identity_undo: Option<files::IdentityUndo>,
    run_undo: Option<plan::RunUndo>,
    /// A late Undo or Redo refusal for the window when the Session results are hidden.
    pub identity_refusal: Option<String>,
    /// The last Save wrote the folder that the field shows.
    pub(super) folder_saved: bool,
    folder_files: Option<Result<Rc<StorageFiles>, String>>,
    /// Only the question can authorize moving or leaving these files.
    folder_review: Option<Rc<StorageFiles>>,
    folder_read: super::folder_read::SessionFolder,
    no_plans: design::memo::Revised<PlannedIn>,
    notes: design::memo::Revised<Vec<Note>>,
    notes_revision: u64,
    disk_checks: u64,
    last_check: Option<f64>,
    last_scan: Option<f64>,
    followed_write: Option<(PathBuf, u64)>,

    pub view: View,
    initial_panel: PanelState,
    pub notebooks: BTreeMap<Uuid, Notebook>,
    pub notes_open: bool,
    before_panel: Option<Uuid>,
    shown_context: Option<(Option<Uuid>, View)>,
    pub on_page: bool,
    pub modal: bool,

    pub list_search: String,
    list_model: Option<(list::Key, std::rc::Rc<ListModel>)>,

    selected: Option<Uuid>,
    draft: Option<Draft>,
    draft_editor: splat_content::recovery::Editor,
    note_copy: Checkpoint<(Uuid, PathBuf, BackupRevision)>,
    focus_notes: Option<note::NoteLine>,
    refocus_note: bool,
    pub note_had_focus: bool,
    composing_view: Option<Uuid>,
    waiting_words: Option<note::WaitingWords>,
    pub break_before_words: Option<(Uuid, BodyRevision)>,
    caret_to_show: Option<(Uuid, splat_content_ui::note_editor::history::Place)>,
    pub deleting: Option<SessionRemoval>,

    pub form: Option<Form>,
    pub other_forms: Vec<Form>,
    pub focus_form: Option<FormFocus>,

    templates: Option<Result<Vec<Template>, files::TemplateFault>>,
    pub template: Option<String>,
    template_draft: Option<Draft>,
    template_copy: Checkpoint<(String, PathBuf, BackupRevision)>,
    pub new_template: Option<NewTemplate>,
    pub templates_list_only: bool,

    /// The first note of each day.
    days: HashMap<String, Uuid>,
    same_label: Arc<HashSet<Uuid>>,
    pub running: Option<Uuid>,
    pub play: play::Play,
    /// The start of play that the DM can take back.
    undo_play: Option<play::Started>,
    /// The notes that Splat moved: the id and the file before, and those after.
    moves: Vec<[(Uuid, String); 2]>,
    /// The newest session, as the results last knew it.
    newest: Option<Uuid>,
    /// The session of the last End play, with the steps that need its note.
    next_steps: Option<(Uuid, Vec<String>)>,
    pub party_bar: Option<bool>,
    pub party_hidden: bool,

    last_time: Option<(Uuid, Option<recap::LastTime>)>,
    previews: carry::Previews,
    threads: threads::State,
    links_of: Option<design::memo::Revision>,
    last_played: Option<(links::LastKey, Option<(Uuid, String)>)>,
    timeline_links: Option<links::TimelineLinks>,

    pub recordings: Vec<Recording>,
    /// Recording rows whose status and recovery controls were in the last frame.
    pub recording_rows: Rc<std::cell::RefCell<HashSet<PathBuf>>>,
    pub recordings_error: Option<String>,
    pub live: Option<Live>,
    pub asks_to_record: bool,
    job: Option<(Job, Uuid)>,
    pub notices: Vec<Notice>,
    pub event_act: Option<design::ResultOrder>,
    pub(super) planned_encounter: Option<String>,
    near: journey::Near,
    pub reading: Option<Reading>,
    pub reveal_recording: Option<PathBuf>,
    pub confirm_delete: Option<super::RecordingShown>,
    confirm_again: Option<(processing::ProcessingPlan, processing::Replace)>,

    agenda: bool,
    travel: journey::Travel,
    scenes: plan::Scenes,
    scene_drafts: plan::SceneDrafts,
    task_targets: HashMap<design::ResultOrder, std::rc::Weak<note::SceneTask>>,
    rewards: rewards::Rewards,
    reads: plan::Reads,
    add_names: Option<Arc<plan::AddNames>>,
    tonight_links: Option<TonightLinks>,
    no_groups: PlannedGroups,

    wants_move_run: Option<(Uuid, Uuid)>,
    /// The fight of the open question, and the session that it stays in.
    stays: Option<(Uuid, Uuid)>,
    pub asks: Vec<Ask>,
    pub(super) index_change: crate::lookup::Changed,
}

impl Sessions {
    fn file_owner(&self) -> Option<super::CampaignFiles> {
        let campaign = self.campaign.as_ref()?;
        Some(campaign.files_in(self.folder.as_deref().unwrap_or(&campaign.path)))
    }

    fn owned_draft(&self, draft: Draft) -> Draft {
        draft.in_campaign(self.file_owner(), self.folder.as_deref())
    }

    pub(crate) fn campaign_root(&self) -> Option<PathBuf> {
        self.campaign.as_ref().map(|campaign| campaign.path.clone())
    }

    fn campaign_id(&self) -> Option<Uuid> {
        Some(self.campaign.as_ref()?.id)
    }

    fn campaign_name(&self) -> &str {
        self.campaign.as_ref().map_or("", |campaign| &campaign.name)
    }

    fn campaign_names(&self) -> Names<'_> {
        Names::of(self.campaign.as_ref())
    }

    pub fn poll_with_runs(
        &mut self,
        ctx: &StateContext,
        active: Option<&Campaign>,
        book: &mut Book,
        runs: impl FnOnce() -> SavedRuns,
    ) {
        let same = self.campaign.as_ref().map(Campaign::place) == active.map(Campaign::place);
        if !same {
            self.open_campaign(active);
        } else if self.campaign.as_ref() != active {
            // Only its name or its link is another.
            self.campaign = active.cloned();
        }
        // A failed first read left no folder to scan. Retry on a file check, before
        // opening the Timeline. The five-second timer never reads the whole campaign.
        let retry =
            same && self.last_scan.is_none() && self.folder.is_none() && self.folder_missing();
        if retry
            && let Some(campaign) = active
            && let Err(fault) = self.read_setting(campaign, false)
        {
            self.folder_error = Some(fault);
        }
        self.finish_folder_discard(book);
        self.acts.open(self.page_shown());
        self.link_book(book);
        book.open_campaign(self.folder.as_deref(), self.campaign.as_ref());
        self.answer_identity_undo(book, runs);
        self.follow_fight(book);
        self.move_run_here(book);
        self.follow_run_that_stays(book);
        self.follow_left();
        self.follow_steps();
        self.poll_recordings(ctx);
        self.poll_old_notes(ctx);
        for draft in self.drafts_mut() {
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
            for draft in self.drafts_mut() {
                draft.follow_disk();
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
            if let (Some(campaign), Some(folder)) = (&self.campaign, &self.folder)
                && !self.folder_read_failed()
                && let Some(index) = ctx.get(LINK_INDEX)
                && let Some(templates) = &self.templates
            {
                let files = templates.as_ref().map(|files| {
                    files.iter().filter_map(|file| {
                        let body = file.body.as_ref().map(|body| body.source.as_str());
                        Some((file.path.as_deref()?, body))
                    })
                });
                if index.templates_changed(campaign, folder, files.map_err(|fault| &fault.why)) {
                    self.index_change
                        .add(crate::lookup::Changed::templates(campaign.id));
                }
            }
        }
        self.link_book(book);
        book.poll(ctx);
    }

    /// A retry can follow the repaired file but never submit a pending edit.
    fn read_setting(&mut self, campaign: &Campaign, first: bool) -> Result<(), FolderFault> {
        let manifest = super::CampaignDocument::load(campaign)?;
        let mut setting = FolderSetting::read(&manifest)?;
        let editing = !first && self.folder_unsaved();
        self.saved_folder_text = setting.name().unwrap_or(DEFAULT_FOLDER).to_owned();
        let folder = if first {
            super::open_folder_typed(&manifest, &mut setting)
        } else {
            setting
                .choice(campaign)
                .map_err(FolderFault::from)
                .and_then(|choice| super::prepared_folder(campaign, &choice))
        };
        if !editing {
            self.folder_text.clone_from(&self.saved_folder_text);
            self.folder_base = Some(setting);
        }
        self.folder = Some(folder?);
        self.manifest = Some(manifest);
        if self.can_retry_saved_folder() {
            self.folder_decision = Default::default();
        }
        Ok(())
    }

    fn scan_folder(&mut self) {
        // The form keeps the note that it opened with, and its page stays.
        match self.form.is_some() {
            true => self.read_again(),
            false => self.read_folder(),
        }
    }

    /// The folder as it is now. The page of a note whose file comes back opens it again.
    fn read_again(&mut self) {
        let gone = self.gv_selected_note().is_none();
        self.refresh();
        if gone && self.draft.is_none() && self.gv_selected_note().is_some() {
            self.select(self.selected);
        }
    }

    /// The folder as it is now. The open note follows its file, unless its words wait.
    pub(super) fn read_folder(&mut self) {
        self.read_again();
        self.follow_note_path();
    }

    fn follow_note_path(&mut self) {
        let (Some(id), Some(draft)) = (self.selected, &self.draft) else {
            return;
        };
        if draft.unsaved() || draft.dropped.is_some() {
            return;
        }
        let Some(note) = self.notes.iter().find(|note| note.id == id) else {
            self.draft = None;
            self.select(self.opens_with());
            return;
        };
        if note.path != draft.path && !self.draft_held() {
            if let Some(leaving) = self.draft.take() {
                self.rewards.park(id, leaving);
            }
            self.select(Some(id));
        }
    }

    fn open_campaign(&mut self, active: Option<&Campaign>) {
        self.flush();
        self.draft_editor = Default::default();
        self.draft = None;
        self.template_draft = None;
        let id = active.map(|campaign| campaign.id);
        self.acts.campaign(id);
        self.thread_acts.campaign(id);
        self.deleting = None;
        self.selected = None;
        self.before_panel = None;
        self.template = None;
        self.new_template = None;
        self.reading = None;
        self.form = None;
        self.other_forms.clear();
        self.scenes = Default::default();
        self.scene_drafts = Default::default();
        self.task_targets.clear();
        self.rewards = Default::default();
        self.reads = Default::default();
        self.travel = Default::default();
        self.threads = threads::State::default();
        self.play.before = None;
        self.play.started = None;
        self.next_steps = None;
        self.moves.clear();
        self.event_act = None;
        self.wants_move_run = None;
        self.stays = None;
        self.old_write = Default::default();
        self.index_change = Default::default();
        self.identity_undo = None;
        self.run_undo = None;
        self.identity_refusal = None;
        self.campaign = active.cloned();
        self.initial_panel = PanelState::Auto;
        self.folder_error = None;
        self.folder_decision = Default::default();
        self.folder_base = None;
        self.folder_review = None;
        self.folder = None;
        self.manifest = None;
        self.folder_text = DEFAULT_FOLDER.to_owned();
        self.saved_folder_text.clone_from(&self.folder_text);
        self.folder_saved = false;
        if let Some(campaign) = active
            && let Err(fault) = self.read_setting(campaign, true)
        {
            self.folder_error = Some(fault);
        }
        self.refresh();
        self.target(EventTarget::Latest);
        self.notices.clear();
        self.select(self.opens_with());
    }

    pub fn refresh(&mut self) {
        self.refresh_preferring(None);
    }

    fn refresh_preferring(&mut self, preferred: Option<(Uuid, &Path)>) {
        self.folder_files = None;
        let Some(folder) = self.folder.clone() else {
            self.forget_folder_read();
            return;
        };
        let same = self.folder_read.belongs_to(&folder, self.campaign.as_ref());
        if let Err(error) = fs::read_dir(&folder) {
            self.folder_error = Some(match folder.is_dir() {
                true => FolderFault::CannotRead(
                    splat_content::file_fault::FileFault::read(&folder, &error).message(),
                ),
                false => FolderFault::Missing(folder),
            });
            // Only this campaign and folder can keep their last rows through a failed read.
            if !same {
                self.forget_folder_read();
            }
            return;
        }
        let recovered = !same && self.folder_error.is_some();
        self.folder_error = None;
        if self.folder_read.scan_preferring(
            &folder,
            std::time::SystemTime::now(),
            preferred,
            self.campaign.as_ref(),
        ) {
            self.take_folder_read();
        }
        self.last_time = None;
        self.previews = Default::default();
        if let Err(error) = self.folder_read.remember() {
            self.folder_error = Some(FolderFault::NotSaved(error));
        }
        self.read_templates();
        // Resume the same Scene as on a successful first scan, unless the DM moved on.
        if recovered
            && self.selected.is_none()
            && self.form.is_none()
            && self.edited_files().next().is_none()
        {
            self.resume_scene();
            if self.selected.is_none() {
                self.select(self.opens_with());
            }
        }
    }

    fn forget_folder_read(&mut self) {
        self.folder_read = Default::default();
        self.take_folder_read();
        self.templates = None;
        self.last_time = None;
        self.previews = Default::default();
    }

    fn take_folder_read(&mut self) {
        self.timeline_links = None;
        let notes = self.folder_read.notes().to_vec();
        self.days.clear();
        for note in &notes {
            self.days.entry(note.date.clone()).or_insert(note.id);
        }
        self.same_label = Arc::new(super::repeated_labels(&notes));
        let named =
            |(a, b): (&Note, &Note)| a.id == b.id && a.path == b.path && a.label() == b.label();
        if notes.len() != self.notes.len() || !notes.iter().zip(self.notes.iter()).all(named) {
            self.index_change = crate::lookup::Changed::Everything;
            self.notes_revision += 1;
        }
        if *self.notes != notes {
            self.notes.revise(|kept| {
                *kept = notes;
                Changed::Yes
            });
        }
        if let Some(Some(id)) = self.play.next_event
            && self.gv_note_of(id).is_none()
        {
            self.play.next_event = Some(None);
        }
    }

    pub fn take_index_change(&mut self) -> crate::lookup::Changed {
        use crate::lookup::Changed;
        let files = self.folder_read.take_changed_notes();
        let mut changed = std::mem::take(&mut self.index_change);
        if changed == Changed::Everything {
            return changed;
        }
        if let Some(campaign) = &self.campaign {
            for file in files {
                let path = crate::world::indexed_path(&campaign.path, &file);
                changed.add(Changed::note(campaign.id, &path));
            }
        }
        changed
    }

    fn drafts_mut(&mut self) -> impl Iterator<Item = &mut Draft> {
        self.draft.iter_mut().chain(&mut self.template_draft)
    }

    fn follow_own_write(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };
        let now = (draft.path.clone(), draft.writes());
        if self.followed_write.as_ref() == Some(&now) {
            return;
        }
        self.followed_write = Some(now);
        if draft.writes() > 0 {
            self.read_draft_again();
        }
    }

    fn read_draft_again(&mut self) {
        if let Some(draft) = &self.draft
            && self.owns_note(&draft.path)
        {
            self.read_checked_file(&draft.path.clone());
        }
    }

    fn read_checked_file(&mut self, path: &Path) {
        let now = std::time::SystemTime::now();
        if self.folder_read.read_checked(path, now) {
            self.take_folder_read();
        }
    }

    /// A folder can change hands between the Session scan and an editor or preview read.
    fn owns_note(&self, path: &Path) -> bool {
        self.file_owner()
            .is_none_or(|campaign| campaign.check_note(path).is_ok())
    }

    pub fn save_pending(&mut self) {
        for draft in self.drafts_mut() {
            if draft.autosaves() {
                draft.save();
            }
        }
    }

    pub fn flush(&mut self) {
        for draft in self.drafts_mut() {
            draft.save();
        }
        self.follow_own_write();
    }

    fn folder_read_failed(&self) -> bool {
        match self.folder_error {
            Some(FolderFault::Missing(_) | FolderFault::CannotRead(_)) => true,
            // Saving the default setting can fail before the first scan. A later
            // failure to save the list of paths does not invalidate a good scan.
            Some(FolderFault::NotSaved(_)) => self.folder.is_none(),
            None => false,
        }
    }

    pub fn folder_missing(&self) -> bool {
        self.folder_read_failed() || self.absent_folder_warning().is_some()
    }

    /// A folder we cannot list may still exist. Keep the route to a new draft there.
    pub fn absent_folder_warning(&self) -> Option<&'static str> {
        let absent = matches!(self.folder_error, Some(FolderFault::Missing(_)))
            || self.folder.as_ref().is_some_and(|folder| !folder.is_dir());
        absent.then(|| self.folder_warning())
    }

    /// Splat could not open the session folder.
    pub fn folder_word(&self) -> Option<&'static str> {
        self.folder_missing().then(|| self.folder_warning())
    }

    /// Explain an empty list of choices without checking the folder in each tile.
    pub fn folder_read_warning(&self) -> Option<&'static str> {
        if self.folder_read_failed() {
            Some(self.folder_warning())
        } else {
            (self.notes.is_empty() && self.folder_read.any_unread())
                .then_some("Session list incomplete")
        }
    }

    fn folder_warning(&self) -> &'static str {
        match self.folder_error {
            Some(FolderFault::CannotRead(_)) => "Session folder not readable",
            Some(FolderFault::NotSaved(_)) if self.folder.is_none() => "Session folder not saved",
            _ => "Session folder not found",
        }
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

    /// A failed folder read keeps the last scan, but its warnings and choices are stale.
    fn scan_warnings<'a, T>(&self, rows: &'a [T]) -> &'a [T] {
        if !rows.is_empty() && self.folder_missing() {
            return &[];
        }
        rows
    }

    pub fn unreadable(&self) -> &[super::folder_read::Unreadable] {
        self.scan_warnings(self.folder_read.unreadable())
    }

    pub fn unlisted_folders(&self) -> &[String] {
        self.scan_warnings(self.folder_read.unlisted())
    }

    pub fn folder_refusal(&self) -> Option<&str> {
        self.folder_read
            .root_refusal()
            .filter(|_| !self.folder_missing())
    }

    /// Hide the last scan's plans on failure. An unchanged folder keeps that scan on retry.
    pub fn planned(&self) -> &design::memo::Revised<PlannedIn> {
        if self.folder_read_failed() {
            &self.no_plans
        } else {
            self.folder_read.planned()
        }
    }

    pub fn gv_note_of(&mut self, id: Uuid) -> Option<&Note> {
        let at = *self.note_places().get(&id)?;
        self.notes.get(at)
    }

    pub fn shares_label(&self, id: Uuid) -> bool {
        self.same_label.contains(&id)
    }

    pub fn distinct_label(&self, note: &Note) -> String {
        note.label_in(self.folder.as_deref(), self.shares_label(note.id))
    }

    pub fn gv_labeled_note(&mut self, id: Uuid) -> Option<(&Note, String)> {
        let at = *self.note_places().get(&id)?;
        let note = &self.notes[at];
        Some((note, self.distinct_label(note)))
    }

    /// The name of a session. Splat keeps it for the one in play, or that waits, when its file is
    /// gone.
    pub fn gv_name_of(&self, id: Uuid) -> Option<String> {
        let place = self.place().filter(|place| place.session == id);
        self.distinct_name(id)
            .or_else(|| place.map(|place| place.label.clone()))
    }

    /// Identify the file as well when two sessions have the same name.
    pub fn distinct_name(&self, id: Uuid) -> Option<String> {
        self.place_of(id)
            .map(|at| self.distinct_label(&self.notes[at]))
    }

    /// The campaign has no session, and none that is gone is open: each place offers the first one.
    pub fn gv_none_yet(&self) -> bool {
        self.notes.is_empty() && self.selected.is_none()
    }

    /// Splat read the whole folder, and it has no session. A change of the folder that failed says
    /// nothing about the read.
    pub fn known_empty(&self) -> bool {
        let read = self.folder.is_some() && !self.folder_missing();
        self.gv_none_yet() && read && !self.folder_read.any_unread()
    }

    pub fn gv_selected(&self) -> Option<Uuid> {
        self.selected
    }

    pub fn gv_selected_note(&self) -> Option<&Note> {
        self.notes.get(self.place_of(self.selected?)?)
    }

    /// Where to restore the missing note, including a folder outside the campaign.
    pub fn note_folder(&self) -> Option<&Path> {
        self.folder.as_deref().filter(|_| !self.folder_missing())
    }

    pub fn note_name(&self) -> Option<String> {
        let draft = self.draft.as_ref()?;
        let name = || draft.path.file_stem().unwrap_or_default().to_string_lossy();
        let label = self
            .gv_selected_note()
            .map(|note| self.distinct_label(note));
        Some(label.unwrap_or_else(|| name().into_owned()))
    }

    pub fn gv_locked(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::locks)
    }

    /// Why no other session can open now.
    pub fn others_wait(&self) -> Option<&'static str> {
        let words = "Other sessions wait until you choose what to keep.";
        self.gv_locked().then_some(words)
    }

    pub fn gv_conflict(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.state.is_conflict())
    }

    pub fn unsaved_note(&self) -> Option<&Draft> {
        self.draft.as_ref().filter(|draft| draft.locks())
    }

    pub fn has_unsaved_words(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::pending_words)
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
        self.read_draft_again();
        if self.notes_open && session != self.notes_session() {
            self.notes_open = false;
        }
        if self.selected != session {
            self.scene_drafts.select(session);
            self.scenes = Default::default();
            // A caret move that waits is for the note that it was asked in.
            self.focus_notes = None;
        }
        self.deleting = None;
        self.reads.forget();
        self.tonight_links = None;
        if let (Some(id), Some(draft)) = (self.selected, self.draft.take()) {
            self.rewards.park(id, draft);
        }
        self.selected = session;
        self.gv_cancel_note_jump();
        self.draft = session
            .and_then(|id| self.notes.iter().find(|note| note.id == id))
            .filter(|note| self.owns_note(&note.path))
            .and_then(|note| self.rewards.open(note).ok())
            .map(|draft| self.owned_draft(draft));
        self.reading = None;
        self.scenes.open = None;
        self.reads.fight = None;
        self.asks_to_record = false;
        self.confirm_again = None;
        self.refresh_recordings();
    }

    pub(super) fn destination(&self) -> Option<Option<Uuid>> {
        match self.play.events_to {
            EventTarget::Unassigned => Some(None),
            EventTarget::Interrupted(owner) => Some(owner),
            EventTarget::Playing(id) => Some(Some(id)),
            EventTarget::Latest => None,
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

    pub(super) fn latest_destination(&self) -> Option<Uuid> {
        let first = || self.notes.first().map(|note| note.id);
        let today = self.days.get(&crate::hermetic::today()).copied();
        let id = today.or_else(first)?;
        (!self.resume_offer().is_some_and(|place| place.session == id)).then_some(id)
    }

    pub fn played_session(&mut self) -> Played {
        match self.play.events_to {
            EventTarget::Playing(_) => self
                .gv_list_playing()
                .map_or(Played::NoNote, Played::Session),
            EventTarget::Unassigned | EventTarget::Interrupted(_) if self.running.is_some() => {
                Played::NoNote
            }
            _ => Played::No,
        }
    }

    pub fn party_bar_shows(&mut self) -> bool {
        self.party_bar
            .unwrap_or_else(|| self.played_session() != Played::No)
    }

    pub fn set_on_page(&mut self, on_page: bool) {
        if self.on_page && !on_page {
            self.acts.take_refusal();
        }
        self.on_page = on_page;
    }

    /// Every way to a new session from outside its page. An error says why it waits.
    pub fn gv_start_new_session(&mut self) -> Result<(), &'static str> {
        if let Some(why) = self.others_wait() {
            return Err(why);
        }
        self.view = View::Notes;
        self.gv_open_form();
        // If sync claimed the destination, show its owner and the repair
        // action. An existing draft can still open for review.
        self.asks.push(if self.form.is_some() {
            Ask::SessionForm
        } else {
            Ask::SessionsPage
        });
        Ok(())
    }

    pub fn events_go_elsewhere(&mut self) -> Option<String> {
        let played = self.gv_list_playing();
        if played == self.selected {
            return None;
        }
        if self.explicit_play().is_none() && self.running.is_none() && !self.recording() {
            return None;
        }
        let note = self.gv_selected_note()?;
        let Some(played) = played.and_then(|id| self.place_of(id)) else {
            return Some("Events from play have no session.".to_owned());
        };
        let played = &self.notes[played];
        Some(match note.number == played.number {
            true => {
                let open = self.relative_file(&note.path);
                let to = self.relative_file(&played.path);
                format!("You are editing {open}. Events from play go to {to}.")
            }
            false => format!("Events from play go to {}.", self.distinct_label(played)),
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
        self.play.next_event = Some(session);
    }

    pub fn timeline_destination(&mut self) -> Option<Uuid> {
        self.play
            .next_event
            .unwrap_or_else(|| self.gv_list_playing())
    }

    pub fn follow_play_for_events(&mut self) {
        self.play.next_event = None;
    }

    /// Keep the number alone only when it identifies the session.
    pub fn short_label(&self, note: &Note) -> String {
        if self.folder_read.shared_number(note.number) {
            self.distinct_label(note)
        } else {
            format!("Session {}", note.number)
        }
    }

    pub fn added_to_name(&self, session: Option<Uuid>) -> Option<String> {
        let note = &self.notes[self.place_of(session?)?];
        Some(self.short_label(note))
    }

    pub fn gv_menu_choose(
        &mut self,
        group: bool,
        file: &plan::AddFile,
        plan: &Plan<'_>,
    ) -> Result<(), String> {
        let link = plan::plan_link_to(&plan.targets, group, file)?;
        self.add_link_to_plan(&link)
    }

    pub fn forget_fight(&mut self) {
        self.reads.fight = None;
    }

    pub fn gv_open_destination(&mut self, to: &crate::lookup::card::Destination) {
        use crate::lookup::card::Destination;
        match to {
            Destination::Nothing { words } => {
                self.acts.refuse(format!("No entry is named {words}."));
            }
            to => self.asks.push(Ask::Open(to.clone())),
        }
    }

    pub fn tonight_groups(
        &mut self,
        files: design::memo::Revision,
        targets: impl FnOnce() -> Arc<plan::Targets>,
    ) -> PlannedGroups {
        let Some(id) = self.gv_list_playing() else {
            return self.no_groups.clone();
        };
        let read = (id, self.words_revision(id));
        let kept = self.tonight_links.as_ref();
        if let Some(kept) = kept.filter(|kept| kept.read == read && kept.files == files) {
            return kept.groups.clone();
        }
        let Ok(body) = self.words_of(id) else {
            return self.no_groups.clone();
        };
        let plan = super::plan_entries_in(&super::headings(body));
        let targets = targets();
        let links = plan.iter().flat_map(|entry| &entry.links);
        let groups = links.filter_map(|link| targets.one_group(&link.name));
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

    /// The next poll reads the open note and the folder again.
    pub fn check_files(&mut self) {
        self.last_check = None;
        self.last_scan = None;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Sessions {
    /// A fixture without saved fights.
    pub fn poll(&mut self, ctx: &StateContext, active: Option<&Campaign>, book: &mut Book) {
        self.poll_with_runs(ctx, active, book, SavedRuns::default);
    }

    pub fn simulate_job(&mut self, progress: processing::Progress) {
        let session = self.selected.expect("an open session");
        let path = self.recordings[0].path.clone();
        let words = "---\ntranscript_parts_done: 1\ntranscript_parts: 1\n---\n\nThe party held the bridge.\n";
        splat_campaign::file_batch::outside::write(processing::transcript_path(&path), words)
            .expect("a raw transcript");
        self.job = Some((Job::held(path, progress), session));
        self.refresh_recordings();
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

    pub fn simulated_recording_input(&self) -> Option<&str> {
        self.live.as_ref()?.recorder.simulated_input.as_deref()
    }

    pub fn gv_note_words(&self, view: &crate::sessions::NoteView) -> Option<String> {
        let words = self.gv_note_snapshot()?.words;
        let start = match view {
            crate::sessions::NoteView::Panel => crate::sessions::notes_part_start(&words),
            _ => 0,
        };
        Some(words[start..].to_owned())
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
    use crate::sessions::{Made, list_recordings};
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

    pub(super) fn note_in(folder: &Path, number: u32, title: &str, template: &str) -> Note {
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

    pub(super) fn typed(draft: &mut Draft, words: &str) {
        draft.body.own(|body| body.push_str(words));
        draft.edited();
    }

    /// Press the newest Undo with this label. The answer is why it did nothing.
    pub(super) fn undo(sessions: &mut Sessions, label: &str) -> Option<String> {
        let mut acts = sessions.acts.newest_first();
        let act = acts.find(|act| act.undo.as_deref() == Some(label));
        let id = act.unwrap_or_else(|| panic!("{label}")).id;
        drop(acts);
        design::acts::undo(sessions, |sessions| &mut sessions.acts, id)
    }

    fn offered(sessions: &Sessions, label: &str) -> bool {
        sessions
            .acts
            .newest_first()
            .any(|act| act.undo.as_deref() == Some(label))
    }

    pub(super) fn says(sessions: &Sessions, words: &str) -> bool {
        let mut acts = sessions.acts.newest_first();
        acts.any(|act| act.words.contains(words))
    }

    /// `Played` needs a record of play. A past date alone is none, and only the newest session and
    /// those to come are planned.
    #[test]
    fn a_session_says_where_it_stands() {
        use play::Stage::{InPlay, Planned, Played};
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let folder = sessions.folder.clone().unwrap();
        let mut number = 1;
        let mut note = |date: &str, happened: &str| {
            number += 1;
            let new = NewNote {
                number,
                title: "",
                date,
                campaign: "Test",
                template: &format!("## What happened\n\n{happened}\n"),
            };
            create_note(&folder, &new).unwrap().id
        };
        let linked = note("2025-10-01", "- [[Timeline#^t-1|River]]");
        let written = note("2025-10-02", "They crossed.");
        let recorded = note("2025-10-03", "");
        let fought = note("2025-10-04", "");
        let by_hand = note("2025-10-05", "");
        let undated = note("", "They crossed.");
        let someday = note("22 Dec", "They crossed.");
        let broken = note("2026-01-01", "They crossed.");
        let tonight = note("2026-01-01", "They crossed.");
        let [today, later, skipped, newest] =
            ["2026-01-01", "2026-02-01", "2025-10-08", "2025-10-09"].map(|date| note(date, ""));
        let event = book.add(Kind::Event, Some(fought));
        book.edit_event(&event, |event| event.run = Some(Uuid::nil()));
        let fight = book.add(Kind::Encounter, Some(by_hand));
        sessions.refresh();
        let path = |sessions: &mut Sessions, id| sessions.gv_note_of(id).unwrap().path.clone();
        fs::write(path(&mut sessions, broken), [0xff]).unwrap();
        sessions.refresh();
        assert_eq!(sessions.stage(fought, &book), None);
        book.edit_event(&event, |event| {
            event.record_play(Some(fought), 1);
        });
        // Sync brings a recording and changes no note.
        assert_eq!(sessions.stage(recorded, &book), None);
        fs::create_dir_all(crate::sessions::clip::recordings_folder(&folder, recorded)).unwrap();
        sessions.refresh();
        for (session, expected, asks) in [
            (linked, None, false),
            (written, Some(Played), true),
            (recorded, Some(Played), true),
            (fought, Some(Played), true),
            (by_hand, Some(Played), true),
            (undated, Some(Played), false),
            (someday, Some(Played), false),
            (broken, None, false),
            (tonight, Some(Played), false),
            (today, Some(Planned), false),
            (later, Some(Planned), false),
            (skipped, None, false),
            (newest, Some(Planned), false),
        ] {
            let note = sessions.gv_note_of(session).unwrap().label();
            assert_eq!(sessions.stage(session, &book), expected, "{note}");
            let question = sessions.play_question(session, &book);
            assert_eq!(question.is_some(), asks, "{note}");
            // Only a planned session takes the next such day.
            sessions.selected = Some(session);
            sessions.gv_edit_details();
            sessions.gv_form_set(FormField::Date, "22 dec");
            let day = sessions.form_day(sessions.form.as_ref().unwrap(), &book);
            let next = expected == Some(Planned);
            let day = day.map(|day| day.words());
            let expected = ["Monday 22 December 2025", "Tuesday 22 December 2026"];
            assert_eq!(day.as_deref(), Some(expected[usize::from(next)]), "{note}");
            sessions.form = None;
        }
        // A date that is past does not say that the DM played it. A newer session with a play does.
        let waits = [linked, tonight, broken, today, skipped, newest];
        let waits = waits.map(|id| sessions.is_to_come(Some(id), &book));
        assert_eq!(waits, [false, false, true, true, true, true]);
        // The play of a newer session ends the wait of an older one that has no date to come.
        let ordered = |starts| {
            let all = [newest, later, skipped, today, linked, newest];
            sessions.ordered_by(&all, starts, &book)
        };
        assert_eq!(ordered(newest), [skipped, newest]);
        assert_eq!(ordered(later), [later]);
        let next = |sessions: &mut Sessions, book: &Book| -> Vec<Uuid> {
            let near = sessions.next_sessions(book);
            near.iter().map(|next| next.id).collect()
        };
        // The campaign's first note is planned too, for November. The numbers give the order.
        let one = sessions.notes.iter().find(|note| note.title == "One");
        let one = one.unwrap().id;
        assert_eq!(next(&mut sessions, &book), [one, today]);
        // A sync moves the recording to the right session. The number of folders is the same.
        let clips = |id| crate::sessions::clip::recordings_folder(&folder, id);
        fs::rename(clips(recorded), clips(today)).unwrap();
        sessions.refresh();
        assert_eq!(sessions.stage(recorded, &book), None);
        assert_eq!(sessions.stage(today, &book), Some(Played));
        assert_eq!(next(&mut sessions, &book), [one, later]);
        fs::rename(clips(today), clips(recorded)).unwrap();
        sessions.refresh();
        assert_eq!(next(&mut sessions, &book), [one, today]);
        // Splat guesses no year for a date that stands in the file.
        sessions.select(Some(someday));
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Title, "River");
        let file = path(&mut sessions, someday);
        let before = fs::read(&file).unwrap();
        sessions.gv_form_create(&book, None);
        assert_eq!(fs::read(&file).unwrap(), before);
        assert!(sessions.form_ready(None).is_err());
        sessions.form = None;
        // The fight that the DM recorded goes to another session, and back.
        let fought = |sessions: &Sessions, book: &Book| {
            [by_hand, newest].map(|id| sessions.stage(id, book) == Some(Played))
        };
        sessions.link_book(&mut book);
        book.set_session(&fight, Some(newest), false);
        assert_eq!(fought(&sessions, &book), [false, true]);
        let act = book.acts.newest_first().next().unwrap().id;
        assert!(book.undo(act));
        assert_eq!(fought(&sessions, &book), [true, false]);
        let ended = |sessions: &Sessions, id: Uuid| {
            let words = format!("Play of “{}” ended.", sessions.distinct_name(id).unwrap());
            sessions.acts_here().any(|act| act.words == words)
        };
        sessions.select(Some(newest));
        assert!(sessions.play_shown(newest, &book).is_ok());
        assert_eq!(sessions.stage(newest, &book), Some(InPlay));
        assert_eq!(next(&mut sessions, &book), [newest, one, today]);
        // Many later sessions do not hide it. A copy with its number shows its file too.
        for more in 0..30 {
            let new = NewNote {
                number: if more == 0 { number } else { number + more },
                title: "Later",
                date: "2027-01-01",
                campaign: "Test",
                template: "",
            };
            create_note(&folder, &new).unwrap();
        }
        sessions.refresh();
        assert_eq!(next(&mut sessions, &book), [newest, one, today]);
        let near = sessions.next_sessions(&book);
        let file = path(&mut sessions, newest);
        let file = file.file_name().unwrap().to_str().unwrap();
        assert!(near[0].words.ends_with(file), "{}", near[0].words);
        assert!(!near[1].words.contains(".md"), "{}", near[1].words);
        // Its file goes, and comes back later.
        let file = path(&mut sessions, newest);
        let bytes = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        sessions.refresh();
        assert!(sessions.gv_end_play());
        let why = undo(&mut sessions, "Resume play");
        assert_eq!(why.as_deref(), Some("Splat cannot find this note."));
        fs::write(&file, bytes).unwrap();
        sessions.refresh();
        assert!(ended(&sessions, newest));
        assert_eq!(undo(&mut sessions, "Resume play"), None);
        assert_eq!(sessions.gv_explicit_play(), Some(newest));
        // The caret goes to the note of the play that ended, or nowhere.
        assert!(sessions.gv_end_play());
        assert_eq!(sessions.selected, Some(newest));
        let notes = sessions.takes_notes();
        assert_eq!(
            notes,
            Some(today),
            "an earlier day ends before today's play"
        );
        sessions.offer_evening(newest, &book, None);
        let result = sessions.acts.newest_first().next().unwrap();
        let mut offers = result.offers.iter();
        let write = offers.find(|(label, _)| label == "Write what happened");
        let write = write.unwrap().1.clone();
        write(&mut sessions);
        assert!(sessions.selected == Some(newest) && sessions.focus_notes.is_some());
        sessions.select(Some(later));
        assert!(sessions.focus_notes.is_none(), "another note opened first");
        // The step ends when another program takes the note away.
        sessions.offer_evening(newest, &book, None);
        let offers = |sessions: &Sessions| {
            let mut labels = sessions.acts.newest_first().flat_map(|act| &act.offers);
            labels.any(|(label, _)| label == "Write what happened")
        };
        assert!(offers(&sessions));
        let bytes = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        sessions.refresh();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert!(!offers(&sessions));
        write(&mut sessions);
        assert!(says(&sessions, "Splat cannot find this note."));
        assert!(sessions.selected == Some(later) && sessions.focus_notes.is_none());
        fs::write(&file, bytes).unwrap();
        sessions.refresh();
        assert_eq!(undo(&mut sessions, "Resume play"), None);
        assert_eq!(sessions.gv_explicit_play(), Some(newest));
        // Another session takes play. The first one was played.
        sessions.select(Some(today));
        // The Undo of its start gives the play from before back, while nothing was written since.
        let start = "Undo start of play";
        let follow = |sessions: &mut Sessions, book: &Book, amounts: &[&str]| {
            let amounts = amounts.iter().map(ToString::to_string).collect();
            sessions.follow_start(book, design::memo::Revised::new(()).revision(), |_| amounts);
        };
        let [own, before] = [today, newest].map(|id| path(&mut sessions, id));
        let [words, others] = [&own, &before].map(|file| fs::read(file).unwrap());
        let changed = "Something was written in this session";
        let gone = "The session that was in play before has no note now";
        let mut added = String::new();
        // Each act after the start, and why it stops the Undo until the DM takes the act back.
        for (act, why) in [
            ("nothing", None),
            ("play it again, as `Show in play` does", None),
            ("words", Some(changed)),
            ("event", Some(changed)),
            ("amount", Some(changed)),
            ("delete the session from before", Some(gone)),
        ] {
            assert!(sessions.play_shown(today, &book).is_ok());
            follow(&mut sessions, &book, &["torch"]);
            assert_eq!(sessions.stage(today, &book), Some(InPlay));
            match act {
                "words" => fs::write(&own, [&*words, b"Rain."].concat()).unwrap(),
                "event" => added = book.add(Kind::Travel, Some(today)),
                "amount" => follow(&mut sessions, &book, &["torch", "oil"]),
                "delete the session from before" => fs::remove_file(&before).unwrap(),
                "nothing" => {}
                _ => assert!(sessions.play_shown(today, &book).is_ok()),
            }
            sessions.refresh();
            if act == "event" {
                follow(&mut sessions, &book, &["torch"]);
            }
            if let Some(why) = why {
                let said = undo(&mut sessions, start).expect(act);
                assert!(said.starts_with(why), "{act}: {said}");
                assert_eq!(sessions.gv_explicit_play(), Some(today), "{act}");
                if act == "event" {
                    assert!(book.remove(&added, &[]));
                }
                fs::write(&own, &words).unwrap();
                fs::write(&before, &others).unwrap();
                sessions.refresh();
                follow(&mut sessions, &book, &["torch"]);
            }
            assert_eq!(undo(&mut sessions, start), None, "{act}");
            assert_eq!(sessions.gv_explicit_play(), Some(newest), "{act}");
            assert_eq!(sessions.stage(today, &book), Some(Planned), "{act}");
        }
        // A long rest that waited counts from the start on, and that can change HP.
        let rest = book.add(Kind::LongRest, Some(today));
        book.set_restores(&rest, true, true);
        assert!(sessions.play_shown(today, &book).is_ok());
        book.play(&[today]);
        follow(&mut sessions, &book, &[]);
        let why = undo(&mut sessions, start).unwrap();
        assert!(why.starts_with("A long rest counts since play started"));
        assert_eq!(sessions.gv_explicit_play(), Some(today));
        assert_eq!(sessions.stage(newest, &book), Some(Played));
        // The session of today was played too, so the open one keeps the words of Ctrl+J.
        assert!(sessions.gv_end_play());
        sessions.select(Some(newest));
        assert_eq!(sessions.takes_notes(), Some(newest));
        sessions.select(Some(today));
        assert!(sessions.play_shown(today, &book).is_ok());
        // The open note waits for a choice, so the page does not leave it.
        sessions.select(Some(later));
        sessions.gv_note_set("Mine.");
        fs::write(path(&mut sessions, later), "Other words.").unwrap();
        sessions.flush();
        assert!(sessions.gv_locked() && sessions.gv_end_play());
        assert_eq!(sessions.selected, Some(later));
        assert!(ended(&sessions, today));
        // The evening is over: the pages open with the newest session to come. New events still
        // go to the session of today.
        let next = sessions.notes[0].id;
        assert_eq!(sessions.stage(next, &book), Some(Planned));
        assert_eq!(sessions.on_screen().session(), Some(next));
        assert_ne!(sessions.current(), Some(next));
        // The same after a restart, without a word in the note. An old session that the DM opens
        // to read takes no notes then.
        let over = sessions.play.ended.clone();
        assert!(sessions.play_ended(today) && sessions.play_ended(newest));
        let (mut sessions, _) = opened(&campaign);
        sessions.play.ended = over;
        assert_eq!(sessions.on_screen().session(), Some(next));
        // The numbers started again: an old session with the highest one is not to come.
        let old = NewNote {
            number: number + 40,
            title: "Old",
            date: "2025-10-01",
            campaign: "Test",
            template: "",
        };
        let old = create_note(&folder, &old).unwrap();
        sessions.refresh();
        assert_eq!(sessions.notes[0].id, old.id);
        assert_eq!(sessions.on_screen().session(), Some(today));
        fs::remove_file(old.path).unwrap();
        sessions.refresh();
        assert_eq!(sessions.stage(today, &book), Some(Played));
        assert!(!sessions.is_to_come(Some(today), &book));
        sessions.select(Some(newest));
        assert_eq!(sessions.takes_notes(), Some(today));
        // Play that starts again is not over.
        assert!(sessions.play_shown(newest, &book).is_ok() && !sessions.play_ended(newest));
        // Words under What happened do not end play: the DM writes in the session of today, and it
        // stays on the DM screen.
        let file = path(&mut sessions, today);
        let words = fs::read_to_string(&file).unwrap() + "They crossed.\n";
        fs::write(&file, words).unwrap();
        let (mut sessions, _) = opened(&campaign);
        assert_eq!(sessions.stage(today, &book), Some(Played));
        assert_eq!(sessions.on_screen().session(), Some(today));
        // The file of play that waits goes and comes back. Its fight keeps the section.
        let section = play::Section {
            words: "The ford".into(),
            repeated: false,
        };
        let (_, label) = (sessions.select(Some(newest)), "Newest".to_owned());
        sessions.play.deleted = Some(play::Resume {
            session: newest,
            label,
            section: Some(section.clone()),
        });
        let run = Uuid::from_u128(9);
        sessions.restore_run(run, (run, Some(newest)));
        sessions.running = Some(run);
        sessions.follow_fight(&book);
        let offer = sessions.resume_offer().expect("the way back to play");
        assert_eq!(offer.section, Some(section));
        assert_eq!(sessions.timeline_destination(), Some(newest));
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
        let tool = settings.ready_recorder().unwrap();
        let input = settings.in_use().input.as_deref();
        sessions.begin_recording(session, tool, input).unwrap();
        let recorder = &sessions.live.as_ref().unwrap().recorder;
        let private = recorder.path().to_owned();
        let first = recorder.destination().to_owned();
        let again = |sessions: &mut Sessions, settings: &ProcessingSettings| {
            sessions.simulate_recorder_health(Health::Stalled);
            sessions.record_again(settings, &ctx);
        };
        settings.simulate_input("unplugged.mic");
        settings.look_again();
        again(&mut sessions, &settings);
        assert!(private.exists() && sessions.recording(), "no input");
        settings.poll(&ctx);
        settings.simulate_input("table.mic");
        // A slow recorder still owns its WAV.
        let release = sessions.live.as_mut().unwrap().recorder.delay_stop();
        again(&mut sessions, &settings);
        assert!(private.exists() && !first.exists());
        assert_eq!(sessions.live_clip().unwrap().status().word, "Restarting");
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
        assert_eq!(sessions.live.as_ref().unwrap().session, session);
        assert!(first.exists() && !private.exists());
        let release = sessions.live.as_mut().unwrap().recorder.delay_stop();
        again(&mut sessions, &settings);
        sessions.stop_recording(&ctx);
        assert_eq!(sessions.live_clip().unwrap().status().word, "Stopping");
        release.send(()).unwrap();
        wait(&mut sessions, Sessions::recording);
        assert_eq!(list_recordings(dir.path(), session).len(), 2);
        assert!(list_recordings(dir.path(), other).is_empty());

        // A sync takes the folder while the restart waits. The old WAV needs
        // a check, even after the DM fixes the folder and starts successfully.
        let input = settings.in_use().input.as_deref();
        sessions.begin_recording(session, tool, input).unwrap();
        let recorder = &mut sessions.live.as_mut().unwrap().recorder;
        let private = recorder.path().to_owned();
        let release = recorder.delay_stop();
        again(&mut sessions, &settings);
        let folder = private.parent().unwrap();
        let moved = dir.path().join("Moved");
        fs::rename(folder, &moved).unwrap();
        fs::write(folder, "Occupied.").unwrap();
        release.send(()).unwrap();
        wait(&mut sessions, Sessions::recording);
        let warned = |page: &Sessions, words: &str| {
            page.notices_elsewhere()
                .any(|notice| notice.words.contains(words))
        };
        assert!(warned(&sessions, "did not start again"));
        assert!(warned(&sessions, "could not verify the recording"));
        fs::remove_file(folder).unwrap();
        fs::rename(&moved, folder).unwrap();
        sessions.begin_recording(session, tool, input).unwrap();
        assert!(!warned(&sessions, "did not start again"));
        assert!(warned(&sessions, &private.display().to_string()));
        sessions.open_recording(session, private.clone());
        assert!(!warned(&sessions, "could not verify the recording"));
        assert!(private.exists());
    }

    #[test]
    fn a_refused_delete_keeps_the_recording_and_its_result() {
        recording_delete(None);
        let outside = tempfile::tempdir().unwrap();
        recording_delete(Some(outside.path()));
    }

    fn recording_delete(outside: Option<&Path>) {
        let (_dirs, [a, b]) = two_campaigns();
        if let Some(folder) = outside {
            super::super::move_storage(&a, folder.to_str().unwrap()).unwrap();
        }
        let folder = super::super::open_folder(&a).unwrap();
        let session = Uuid::from_u128(1);
        let recordings = super::super::clip::recordings_folder(&folder, session);
        fs::create_dir_all(&recordings).unwrap();
        let [recording, other] = ["Evening.wav", "Dawn.wav"].map(|name| recordings.join(name));
        let summary = processing::summary_path(&recording);
        fs::write(&recording, crate::recording::wav_bytes(&[100])).unwrap();
        fs::write(&summary, "The session summary").unwrap();
        let transcript = "## 00:00:00\nDusk.\n## 00:10:00\nNight.\n";
        fs::write(processing::transcript_path(&other), transcript).unwrap();
        let mut page = Sessions {
            folder: Some(folder),
            campaign: Some(a),
            selected: Some(session),
            ..Sessions::default()
        };
        let ends = |page: &mut Sessions, recording: &Path, result| {
            let job = Job::held(recording.to_owned(), processing::Progress::Reading);
            page.job = Some((job, session));
            page.finish_job(result);
        };
        let word = |page: &Sessions| page.clip_line().map(|(clip, _)| clip.status().word);
        // A job of one clip leaves the failure and the reading place of another.
        ends(&mut page, &other, Err("Busy.".into()));
        page.read_made(&other, Made::Transcript);
        page.read_part(1);
        page.read_made(&other, Made::Summary);
        ends(&mut page, &recording, Ok(None));
        page.read_made(&other, Made::Transcript);
        assert_eq!(page.reading.as_ref().unwrap().part, 1);
        assert_eq!(word(&page), Some("Processing failed"));
        page.dismiss_notice(&other);
        assert_eq!(word(&page), Some("Processed"));
        // A failed job still advanced the transcript. Continue can finish it in the same reader.
        let write = |done, words| {
            let text =
                format!("---\ntranscript_parts_done: {done}\ntranscript_parts: 3\n---\n\n{words}");
            fs::write(processing::transcript_path(&recording), text).unwrap();
        };
        write(1, "## 00:00:00\nDusk.");
        page.read_made(&recording, Made::Transcript);
        assert_eq!(page.reading.as_ref().unwrap().short_of, Some((1, 3)));
        write(2, transcript);
        ends(&mut page, &recording, Err("Busy.".into()));
        let partial = page.reading.as_ref().unwrap();
        assert_eq!(partial.short_of, Some((2, 3)), "show what was saved");
        assert_eq!(partial.parts.len(), 2);
        page.read_part(1);
        write(
            3,
            "## 00:00:00\nDusk.\n## 00:10:00\nNight.\n## 00:20:00\nDawn.",
        );
        ends(&mut page, &recording, Ok(None));
        let complete = page.reading.as_ref().unwrap();
        assert!(complete.short_of.is_none() && complete.full_text.contains("Dawn."));
        assert_eq!(complete.part, 1);
        // Reprocessing may drop a previous review entirely.
        let review = Made::Review.path(&recording);
        fs::write(&review, "Old review.").unwrap();
        page.read_made(&recording, Made::Review);
        // A new review and transcript arrive together. The hidden transcript
        // keeps its own time, even when the old part number no longer exists.
        fs::write(&review, "New review.").unwrap();
        write(
            3,
            "## 00:00:00\nDusk.\n## 00:04:00\nRain.\n## 00:10:00\nNight.",
        );
        ends(&mut page, &recording, Ok(None));
        assert_eq!(&*page.reading.as_ref().unwrap().body, "New review.");
        page.read_made(&recording, Made::Transcript);
        assert_eq!(page.reading.as_ref().unwrap().part, 2);
        page.read_made(&recording, Made::Review);
        write(3, "## 00:00:00\nDusk.\n## 00:09:00\nNight.");
        ends(&mut page, &recording, Ok(None));
        page.read_made(&recording, Made::Transcript);
        assert_eq!(page.reading.as_ref().unwrap().part, 1);
        page.read_made(&recording, Made::Review);
        fs::remove_file(&review).unwrap();
        ends(&mut page, &recording, Ok(None));
        assert!(page.reading.is_none());
        assert_eq!(page.reveal_recording.as_ref(), Some(&recording));
        let delete = |page: &mut Sessions, mode| {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&recordings, fs::Permissions::from_mode(mode)).unwrap();
            page.confirm_delete = Some(super::super::RecordingShown::of(&recording));
            page.delete_recording();
        };
        delete(&mut page, 0o555);
        assert_eq!(fs::read_to_string(&summary).unwrap(), "The session summary");
        assert_eq!(word(&page), Some("Processed"));
        let manifest = recordings.parent().unwrap().join("Campaign.md");
        fs::copy(b.path.join("Campaign.md"), &manifest).unwrap();
        delete(&mut page, 0o755);
        assert!(recording.exists() && says(&page, "Evening.wav"));
        assert_eq!(fs::read(&summary).unwrap(), b"The session summary");
        fs::remove_file(&manifest).unwrap();
        delete(&mut page, 0o755);
        assert!(!recording.exists() && word(&page).is_none());
    }

    #[test]
    fn a_session_walk_checks_shared_parents_once_without_a_watch() {
        use splat_content::content::work::{EntryWork, entry_work_done};
        use std::os::unix::fs::PermissionsExt;
        use std::time::SystemTime;
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, book) = opened(&campaign);
        let folder = sessions.folder.clone().unwrap();
        let mut ids = std::collections::BTreeSet::new();
        for number in 2..=9 {
            let arc = folder.join(number.to_string());
            fs::create_dir(&arc).unwrap();
            let id = note_in(&arc, number, "", "").id;
            fs::create_dir_all(crate::sessions::clip::recordings_folder(&folder, id)).unwrap();
            ids.insert(id);
        }
        // Start a reader while one directory cannot be watched, then give it back.
        let mode = fs::metadata(&folder).unwrap().permissions();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        campaign.read_folder().unwrap();
        fs::set_permissions(&folder, mode).unwrap();
        let visits = || entry_work_done()[EntryWork::OwnershipFolder as usize];
        let before = visits();
        let scan = &mut sessions.folder_read;
        scan.scan_preferring(&folder, std::time::SystemTime::now(), None, Some(&campaign));
        assert_eq!(scan.notes().len(), ids.len() + 1);
        assert!(ids.iter().all(|id| scan.was_played(*id) == Some(true)));
        let listed = visits();
        let files = crate::sessions::storage_files(&folder, Some(&campaign)).unwrap();
        assert_eq!(files.count().files, ids.len() + 2);
        let moved = visits();
        sessions
            .may_remove_sessions(&book, SavedRuns::none(), &ids, None)
            .unwrap();
        // Campaign, Sessions and Recordings, plus each note and recording directory.
        // Move includes Templates. Undo checks Timeline separately.
        let both = 3 + 2 * ids.len();
        assert_eq!(
            [listed - before, moved - listed, visits() - moved],
            [both, both + 1, 5 + ids.len()]
        );

        // A read in the same clock tick cannot vouch for the directory listing.
        let scan = &mut sessions.folder_read;
        let mut poll = |now| {
            let before = visits();
            scan.scan_preferring(&folder, now, None, Some(&campaign));
            assert!(ids.iter().all(|id| scan.was_played(*id) == Some(true)));
            visits() - before
        };
        let settled = SystemTime::now() + Duration::from_secs(10);
        assert_eq!(poll(SystemTime::UNIX_EPOCH), both);
        assert_eq!(poll(settled), both);
        assert_eq!(poll(settled), both - ids.len(), "quiet recording folders");
    }

    #[test]
    fn a_recording_counts_only_while_its_folder_is_ours() {
        use crate::sessions::clip::recordings_folder;
        use std::os::unix::fs::PermissionsExt;
        let outside = tempfile::tempdir().unwrap();
        for external in [false, true] {
            let (_dirs, [campaign, other]) = two_campaigns();
            if external {
                super::super::move_storage(&campaign, outside.path().to_str().unwrap()).unwrap();
            }
            let (mut sessions, _) = opened(&campaign);
            let folder = sessions.folder.clone().unwrap();
            let a = sessions.gv_selected_note().unwrap().id;
            let b = note_in(&folder, 2, "Two", "").id;
            let [one, two] = [a, b].map(|id| recordings_folder(&folder, id));
            fs::create_dir_all(&one).unwrap();
            fs::create_dir_all(&two).unwrap();
            let owner = campaign.files_in(&folder);
            let mode = fs::metadata(&one).unwrap().permissions();
            fs::set_permissions(&one, fs::Permissions::from_mode(0o000)).unwrap();
            splat_content::content::read_campaign(&owner.root, Some(owner.id)).unwrap();
            fs::set_permissions(&one, mode).unwrap();
            let now = std::time::SystemTime::now() + Duration::from_secs(10);
            let mut check = |expected: [bool; 2]| {
                let scan = &mut sessions.folder_read;
                scan.scan_preferring(&folder, now, None, Some(&campaign));
                assert_eq!([a, b].map(|id| scan.was_played(id)), expected.map(Some));
            };
            let both = [true, true];
            check(both);
            check(both);
            let manifest = fs::read(other.path.join("Campaign.md")).unwrap();
            let note = one.join("Map.MD");
            fs::write(&note, "The old mill.").unwrap();
            check(both);
            check(both);
            // Editing a file in place leaves its directory stamp alone.
            fs::write(&note, &manifest).unwrap();
            check([false, true]);
            fs::write(&note, "").unwrap();
            check([false, true]);
            fs::remove_file(&note).unwrap();
            check(both);
            let parent = one.parent().unwrap().join("Guide.md");
            fs::write(&parent, &manifest).unwrap();
            check([false, false]);
            fs::remove_file(&parent).unwrap();
            check(both);
            fs::remove_dir(&one).unwrap();
            check([false, true]);
            fs::create_dir(&one).unwrap();
            check(both);
            fs::remove_dir(&one).unwrap();
            fs::create_dir(&one).unwrap();
            fs::write(&note, &manifest).unwrap();
            check([false, true]);
            fs::remove_file(&note).unwrap();
            check(both);
            // A save cannot rely on the last successful poll.
            fs::write(&note, &manifest).unwrap();
            let audio = one.join("Evening.wav");
            assert!(owner.check_note(&audio).is_err());
            assert!(owner.check_files([audio.as_path()]).is_err());
            check([false, true]);
            let mode = fs::metadata(&two).unwrap().permissions();
            fs::set_permissions(&two, fs::Permissions::from_mode(0o000)).unwrap();
            check([false, false]);
            fs::set_permissions(&two, mode).unwrap();
            check([false, true]);
        }
    }

    #[test]
    fn a_synced_campaign_keeps_its_sessions_through_delete_and_undo() {
        session_delete_and_undo(None);
        let outside = tempfile::tempdir().unwrap();
        session_delete_and_undo(Some(outside.path()));
    }

    fn session_delete_and_undo(outside: Option<&Path>) {
        use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
        let (_dirs, [campaign, other]) = two_campaigns();
        if let Some(folder) = outside {
            super::super::move_storage(&campaign, folder.to_str().unwrap()).unwrap();
        }
        let (mut sessions, book) = opened(&campaign);
        let own = sessions.gv_selected_note().unwrap().clone();
        let inside = sessions.folder.clone().unwrap().join("Other");
        let manifest = inside.join("Campaign.md");
        let folder = inside.join("Sessions");
        fs::create_dir_all(&folder).unwrap();
        let note = note_in(&folder, 2, "Two", "Words to keep\n");
        let bytes = fs::read(&note.path).unwrap();
        let arrive = || fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        sessions.refresh();
        sessions.select(Some(note.id));
        let seen = sessions.session_files(note.id);
        assert_eq!(seen.len(), 1);
        set_test_trash(TestTrash::default());
        sessions.ask_to_delete(&book, note.id, &seen);
        let ask = sessions.deleting.take().unwrap();
        arrive();
        sessions.delete_session(&book, &ask);
        assert_eq!(
            fs::read(&note.path).ok(),
            Some(bytes.clone()),
            "stale Delete"
        );
        assert!(says(&sessions, &sessions.relative_file(&note.path)));
        sessions.read_folder();
        assert!(sessions.gv_note_of(note.id).is_none());
        assert_eq!(sessions.gv_selected_note(), Some(&own));
        assert!(
            sessions.unlisted_folders().is_empty(),
            "a separate campaign below"
        );
        fs::remove_file(&manifest).unwrap();
        sessions.refresh();
        let trash = tempfile::tempdir().unwrap();
        set_test_trash(TestTrash {
            data: Some(trash.path().to_owned()),
            top: None,
        });
        sessions.ask_to_delete(&book, note.id, &seen);
        assert!(!note.path.exists());
        set_test_trash(TestTrash::default());
        arrive();
        let undo_delete = "Undo delete Session 2: Two";
        assert!(
            undo(&mut sessions, undo_delete)
                .unwrap()
                .contains("Other/Sessions")
        );
        assert!(!note.path.exists());
        sessions.select(Some(own.id));
        sessions.gv_note_set("The door opened.\n");
        sessions.flush();
        let written = fs::read(&own.path).unwrap();
        assert!(written.ends_with(b"The door opened.\n"));
        fs::remove_file(&manifest).unwrap();
        assert_eq!(undo(&mut sessions, undo_delete), None);
        assert_eq!(fs::read(&note.path).unwrap(), bytes);
        assert_eq!(fs::read(&own.path).unwrap(), written);
    }

    #[test]
    fn a_synced_campaign_keeps_its_sessions_through_recovery() {
        session_recovery(None, false);
        for unreadable in [false, true] {
            let outside = tempfile::tempdir().unwrap();
            session_recovery(Some(outside.path()), unreadable);
        }
    }

    fn session_recovery(outside: Option<&Path>, unreadable: bool) {
        use splat_content_ui::note_draft::Failure;
        use std::os::unix::fs::PermissionsExt;
        let (_dirs, [campaign, other]) = two_campaigns();
        if let Some(folder) = outside {
            super::super::move_storage(&campaign, folder.to_str().unwrap()).unwrap();
        }
        let (mut sessions, _) = opened(&campaign);
        let folder = sessions.folder.clone().unwrap();
        let note = sessions.gv_selected_note().unwrap().clone();
        let before = fs::read(&note.path).unwrap();
        sessions.select_template("Mine");
        sessions.gv_note_set("A note in progress.\n");
        typed(sessions.template_draft.as_mut().unwrap(), " in progress.");
        let manifest = folder.join("Campaign.md");
        fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        sessions.flush();
        assert_eq!(fs::read(&note.path).unwrap(), before, "unsaved note");
        let template = folder.join("Templates/Mine.md");
        assert_eq!(fs::read(&template).unwrap(), b"Mine");
        assert!(
            sessions
                .draft
                .as_ref()
                .unwrap()
                .problem()
                .unwrap()
                .contains(&note.link())
        );
        sessions.read_folder();
        assert!(sessions.gv_notes().is_empty());
        assert!(
            matches!(
                sessions.unlisted_folders(), [why] if why.contains("belongs to another campaign")
            ),
            "the chosen folder needs a reason: {:?}",
            sessions.unlisted_folders()
        );
        if let Some(folder) = outside {
            let name = folder.file_name().unwrap().to_str().unwrap();
            assert!(
                sessions.unlisted_folders()[0].contains(name),
                "name the separate folder"
            );
        }
        assert_eq!(
            sessions.draft.as_ref().unwrap().body.as_str(),
            "A note in progress.\n"
        );
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        sessions.recover(&mut drafts);
        drafts.restart();
        let (mut resumed, _) = opened(&campaign);
        resumed.recover(&mut drafts);
        resumed.flush();
        assert_eq!(fs::read(&note.path).unwrap(), before);
        assert_eq!(fs::read(&template).unwrap(), b"Mine");
        assert_eq!(
            resumed.draft.as_ref().unwrap().body.as_str(),
            "A note in progress.\n"
        );
        assert_eq!(
            resumed.template_draft.as_ref().unwrap().body.as_str(),
            "Mine in progress."
        );
        fs::remove_file(&manifest).unwrap();
        resumed.read_folder();
        assert!(resumed.unlisted_folders().is_empty());
        assert_eq!(resumed.gv_notes(), std::slice::from_ref(&note));
        resumed.flush();
        assert!(
            fs::read(&note.path)
                .unwrap()
                .ends_with(b"A note in progress.\n")
        );
        assert_eq!(fs::read(&template).unwrap(), b"Mine in progress.");

        // Before the next folder scan the editor still knows both paths.
        let (mut active, mut book) = opened(&campaign);
        active.select_template("Mine");
        let file = fs::read_to_string(&note.path).unwrap();
        let theirs = file.replace("A note in progress.", "Another campaign's words.");
        assert_ne!(file, theirs);
        let host = active.draft.as_ref().unwrap().body.revision();
        assert!(active.gv_check_link(host).is_ok());
        fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        assert!(
            matches!(active.gv_check_link(host), Err(crate::world::UnmakeError::Retry(why)) if why.contains(&note.link()))
        );
        fs::write(&note.path, &theirs).unwrap();
        fs::write(&template, "Another template.").unwrap();
        active.last_check = None;
        active.last_scan = Some(crate::frame_clock::now());
        active.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert_eq!(
            active.draft.as_ref().unwrap().body.as_str(),
            "A note in progress.\n"
        );
        assert_eq!(
            active.template_draft.as_ref().unwrap().body.as_str(),
            "Mine in progress."
        );
        active.select(None);
        assert_eq!(
            active.gv_compare(&note).as_deref(),
            Some("A note in progress.\n")
        );
        active.select(Some(note.id));
        active.select_template("Standard session");
        active.select_template("Mine");
        assert!(active.draft.is_none());
        assert!(active.template_draft.is_none());

        // Recovery must compare with this campaign's files. An identical copy
        // elsewhere does not mean that the DM's words have been saved here.
        resumed.gv_note_set("My unsaved words.\n");
        typed(resumed.template_draft.as_mut().unwrap(), " More.");
        let mut pending = splat_content::recovery::Drafts::new(Some(campaign.id));
        resumed.recover(&mut pending);
        pending.restart();
        let copy = resumed.draft.as_ref().unwrap().text();
        fs::write(&note.path, &copy).unwrap();
        let (mut back, _) = opened(&campaign);
        back.recover(&mut pending);
        let recovered = back.draft.as_ref().unwrap();
        assert_eq!(recovered.body.as_str(), "My unsaved words.\n");
        assert!(recovered.unsaved());
        let mine = back.template_draft.as_ref().unwrap();
        assert_eq!(mine.body.as_str(), "Mine in progress. More.");
        assert!(mine.disk().is_none());
        back.flush();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), copy);
        assert_eq!(fs::read_to_string(&template).unwrap(), "Another template.");
        fs::write(&note.path, file).unwrap();
        fs::write(&template, "Mine in progress.").unwrap();
        fs::remove_file(manifest).unwrap();
        back.flush();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), copy);
        assert_eq!(
            fs::read_to_string(&template).unwrap(),
            "Mine in progress. More."
        );

        // An idle save and two disk checks see the whole folder offline.
        back.gv_note_set("Across the bridge.\n");
        let mine = back.draft.as_ref().unwrap().text();
        typed(back.template_draft.as_mut().unwrap(), " Rain.");
        let elsewhere = tempfile::tempdir().unwrap();
        let away = elsewhere.path().join("Offline");
        let mut check = |sessions: &mut Sessions| {
            sessions.last_check = None;
            sessions.last_scan = None;
            sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        };
        let mode = fs::metadata(&folder).unwrap().permissions();
        if unreadable {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
            assert!(folder.try_exists().unwrap());
            assert_eq!(
                fs::read(&note.path).unwrap_err().kind(),
                std::io::ErrorKind::PermissionDenied
            );
        } else {
            fs::rename(&folder, &away).unwrap();
        }
        back.save_pending();
        let first = back.draft.as_ref().unwrap().state.clone();
        check(&mut back);
        check(&mut back);
        let mut changed = back.draft.as_ref().unwrap().clone();

        // The unchanged note resumes. The template needs a comparison.
        if unreadable {
            let refused = changed.apply(note.id, |text| Ok(format!("{text}More.")));
            fs::set_permissions(&folder, mode).unwrap();
            assert!(refused.unwrap_err().words().contains(&note.link()));
            fs::write(&template, "Their template.").unwrap();
        } else {
            assert!(!folder.exists());
            fs::write(away.join("Templates/Mine.md"), "Their template.").unwrap();
            fs::rename(&away, &folder).unwrap();
        }
        check(&mut back);
        back.save_pending();
        assert_eq!(back.draft.as_ref().unwrap().state, DraftState::Saved);
        assert_eq!(fs::read_to_string(&note.path).unwrap(), mine);
        if unreadable {
            for state in [&first, &changed.state] {
                assert!(
                    matches!(state, DraftState::Failed(Failure::Read(why)) if why.contains(&note.link()))
                );
            }
        } else {
            assert!(first.is_missing() && changed.state.is_missing());
        }
        let draft = back.template_draft.as_ref().unwrap();
        assert_eq!(draft.body.as_str(), "Mine in progress. More. Rain.");
        assert_eq!(draft.disk(), Some("Their template."));
        assert_eq!(fs::read_to_string(&template).unwrap(), "Their template.");

        // The same waiting note can come back changed, or under another owner.
        let mut claimed = changed.clone();
        fs::write(&note.path, &theirs).unwrap();
        changed.follow_disk();
        assert_eq!(changed.disk(), Some(theirs.as_str()));
        assert_eq!(changed.text(), mine);
        fs::write(&note.path, &copy).unwrap();
        fs::copy(other.path.join("Campaign.md"), folder.join("Campaign.md")).unwrap();
        claimed.follow_disk();
        let why = claimed.problem().unwrap();
        assert!(why.contains(&note.link()) && why.contains("belongs to another campaign"));
        assert!(!claimed.waits_for_file());
        assert!(claimed.save().is_none());
        assert_eq!(claimed.text(), mine);
        assert_eq!(fs::read_to_string(&note.path).unwrap(), copy);
    }

    #[test]
    fn a_selected_session_refuses_a_save_while_the_campaign_folder_is_read_only() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, _) = opened(&campaign);
        let path = sessions.gv_selected_note().unwrap().path.clone();
        let before = fs::read(&path).unwrap();
        let writable = fs::metadata(&campaign.path).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&campaign.path, read_only).unwrap();
        typed(sessions.draft.as_mut().unwrap(), "The new lock.");
        sessions.flush();
        fs::set_permissions(&campaign.path, writable).unwrap();
        let reason = splat_content_ui::library::ReadOnly::Folder.reason();
        let failure = splat_content_ui::note_draft::Failure::Write(reason);
        let draft = sessions.draft.as_ref().unwrap();
        assert_eq!(draft.state, DraftState::Failed(failure));
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn undo_of_reload_and_overwrite_puts_back_the_exact_words() {
        let (_dirs, [campaign, other]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        sessions.select_template("Mine");
        for (is_template, name) in [(false, "Session 1: One"), (true, "Mine")] {
            let open = |sessions: &mut Sessions, change: &dyn Fn(&mut Draft)| {
                let draft = match is_template {
                    true => &mut sessions.template_draft,
                    false => &mut sessions.draft,
                };
                change(draft.as_mut().unwrap());
                draft.clone().unwrap()
            };
            let words = |sessions: &mut Sessions| open(sessions, &|_| ()).body.as_str().to_owned();
            let press = |sessions: &mut Sessions, act| {
                let shown = open(sessions, &|_| ()).revision();
                sessions.draft_act(is_template, shown, act);
            };
            let mut poll = |sessions: &mut Sessions| {
                sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
            };
            let path = open(&mut sessions, &|_| ()).path.clone();
            let read = || fs::read_to_string(&path).unwrap();
            let outside = |sessions: &mut Sessions, words: &str| {
                fs::write(&path, words).unwrap();
                sessions.flush();
            };
            let saved = read();
            let theirs = format!("{saved}Outside\r\n");
            open(&mut sessions, &|draft| typed(draft, "Mine alone.\n"));
            outside(&mut sessions, &theirs);
            let mine = words(&mut sessions);
            let manifest = path.with_file_name("Campaign.md");
            fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
            press(&mut sessions, DraftAct::Reload);
            assert_eq!(words(&mut sessions), mine);
            assert!(says(&sessions, path.file_name().unwrap().to_str().unwrap()));
            assert_eq!(open(&mut sessions, &|_| ()).disk(), Some(theirs.as_str()));
            fs::remove_file(manifest).unwrap();
            press(&mut sessions, DraftAct::Reload);
            assert!(words(&mut sessions).contains("Outside"));
            // A template does not keep this Undo when another one opens.
            assert_eq!(says(&sessions, "open another template"), is_template);
            if is_template {
                assert!(says(&sessions, "Template “Mine” · Reloaded from disk."));
                assert!(sessions.gv_choose_template(name));
                assert!(
                    sessions.editor_draft(true).unwrap().dropped.is_some(),
                    "selecting the open template keeps Undo reload"
                );
            }
            poll(&mut sessions);
            assert_eq!(undo(&mut sessions, &format!("Undo reload {name}")), None);
            assert_eq!(words(&mut sessions), mine);
            assert_eq!(read(), theirs);

            let theirs = format!("{theirs}Newer\r\n");
            outside(&mut sessions, &theirs);
            press(&mut sessions, DraftAct::Overwrite);
            assert_eq!(read(), theirs, "the DM has not seen this file");
            let overwrite = format!("Undo overwrite {name}");
            press(&mut sessions, DraftAct::Overwrite);
            let written = read();
            assert!(written.ends_with("Mine alone.\n"));
            if is_template {
                assert!(says(
                    &sessions,
                    "Template “Mine” · Replaced the file with your draft."
                ));
                assert!(sessions.gv_choose_template("Standard session"));
                assert!(offered(&sessions, &overwrite));
                assert!(sessions.gv_choose_template(name));
                assert_eq!(words(&mut sessions), mine);
            }
            if !is_template {
                let copy = path.with_file_name("Session 1 - Copy.md");
                fs::copy(&path, &copy).unwrap();
                sessions.scan_folder();
                assert!(
                    undo(&mut sessions, &overwrite)
                        .unwrap()
                        .contains("Two files")
                );
                assert_eq!(fs::read_to_string(&copy).unwrap(), written);
                // A recording starts play, so it asks what play asks, also of a new second file.
                fs::remove_file(&copy).unwrap();
                sessions.scan_folder();
                fs::copy(&path, &copy).unwrap();
                let id = sessions.selected.unwrap();
                let settings = ProcessingSettings::default();
                let why = sessions.start_recording(&settings, id).unwrap_err();
                assert!(why.contains("Two files"), "{why}");
                fs::remove_file(copy).unwrap();
                sessions.scan_folder();
            }
            // A recording is an object of its own: its results leave the note's Undo.
            let id = sessions.selected.unwrap();
            let tool = crate::recording::Tool::Simulated;
            sessions.begin_recording(id, tool, None).unwrap();
            sessions.stop_recording(&StateContext::new());
            poll(&mut sessions);
            splat_campaign::file_batch::fail_read(Some(&path));
            assert!(undo(&mut sessions, &overwrite).is_some());
            poll(&mut sessions);
            splat_campaign::file_batch::fail_read(None);
            assert_eq!(read(), written);
            // An editor saves the same words with other line endings, and Sessions reads them.
            let converted = written.replace('\n', "\r\n");
            fs::write(&path, &converted).unwrap();
            sessions.last_check = None;
            poll(&mut sessions);
            poll(&mut sessions);
            let shown = open(&mut sessions, &|_| ());
            assert_eq!(shown.file_text(), Some(&*converted));
            let again = undo(&mut sessions, &overwrite);
            assert_eq!(
                again, None,
                "an unreadable file and other line endings keep the Undo"
            );
            sessions.flush();
            assert_eq!(read(), theirs);
            assert_eq!(words(&mut sessions), mine);

            press(&mut sessions, DraftAct::Overwrite);
            fs::write(&path, &saved).unwrap();
            assert!(undo(&mut sessions, &overwrite).is_some());
            assert_eq!(read(), saved, "a file that changed since keeps its words");
            sessions.flush();
            open(&mut sessions, &|draft| typed(draft, "More words."));
            let mine = words(&mut sessions);
            outside(&mut sessions, &theirs);
            press(&mut sessions, DraftAct::Reload);
            assert!(
                sessions
                    .editor_draft(is_template)
                    .unwrap()
                    .dropped
                    .is_some()
            );
            let latest = format!("{saved}The next watch.\r\n");
            fs::write(&path, &latest).unwrap();
            sessions.last_check = None;
            poll(&mut sessions);
            if is_template {
                assert!(sessions.gv_choose_template(name));
            }
            poll(&mut sessions);
            assert!(words(&mut sessions).ends_with("The next watch.\n"));
            assert_eq!(undo(&mut sessions, &format!("Undo reload {name}")), None);
            assert_eq!(words(&mut sessions), mine);
            assert_eq!(open(&mut sessions, &|_| ()).disk(), Some(latest.as_str()));
            sessions.flush();
            assert_eq!(read(), latest, "Undo leaves the new file alone");
            if is_template {
                press(&mut sessions, DraftAct::Reload);
                assert!(offered(&sessions, "Undo reload Mine"));
                assert!(sessions.gv_choose_template("Standard session"));
                assert!(
                    !offered(&sessions, "Undo reload Mine"),
                    "the draft left with its template"
                );
                assert!(sessions.gv_choose_template(name));
                assert_eq!(read(), latest);
                assert!(!offered(&sessions, "Undo reload Mine"));
            }
        }
    }

    #[test]
    fn discard_retires_only_the_missing_file_that_the_dm_chose() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, _) = opened(&campaign);
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        sessions.select_template("Mine");
        let note = sessions.gv_selected_note().unwrap().path.clone();
        let template = sessions.editor_draft(true).unwrap().path.clone();
        sessions.gv_note_set("Meet [[Hob]].");
        sessions.flush();
        assert!(fs::read_to_string(&note).unwrap().contains("[[Hob]]"));
        sessions.gv_note_set("Cross at dawn.");
        typed(
            sessions.template_draft.as_mut().unwrap(),
            " The river. [[Ford]]",
        );
        fs::remove_file(&note).unwrap();
        fs::remove_file(&template).unwrap();
        sessions.flush();
        sessions.read_folder();
        let name = sessions.note_name().unwrap();
        let discard = |sessions: &mut Sessions, template| {
            let draft = sessions.editor_draft(template).unwrap();
            assert!(draft.state.is_missing());
            sessions.draft_act(template, draft.revision(), DraftAct::Discard);
        };
        let check = |sessions: &mut Sessions,
                     drafts: &mut splat_content::recovery::Drafts,
                     note,
                     template| {
            sessions.recover(drafts);
            assert_eq!(sessions.busy_with_edit(), note || template);
            assert_eq!(sessions.has_unsaved_words(), note);
            assert_eq!(sessions.gv_locked(), note);
            assert_eq!(sessions.editor_draft(true).unwrap().locks(), template);
            let count = usize::from(note) + usize::from(template);
            assert_eq!(sessions.attention_files().count(), count);
            assert_eq!(sessions.unsaved_work().len(), count);
            assert_eq!(drafts.is_open(draft_key::SESSION_NOTE), note);
            assert_eq!(drafts.is_open(draft_key::TEMPLATE_BODY), template);
            let uses = sessions.draft_uses(&campaign.path, &Book::default());
            assert_eq!(uses.len(), count, "World protects only live edits");
            assert!(!uses.iter().any(|draft| draft.words.contains("[[Hob]]")));
            assert_eq!(
                uses.iter().any(|draft| draft.words.contains("[[Ford]]")),
                template
            );
            if note {
                let words = sessions.editor_draft(false).unwrap().body.as_str();
                assert!(uses.iter().any(|draft| draft.words == words));
            }
        };
        check(&mut sessions, &mut drafts, true, true);
        discard(&mut sessions, false);
        check(&mut sessions, &mut drafts, false, true);
        discard(&mut sessions, true);
        check(&mut sessions, &mut drafts, false, false);
        assert!(drafts.is_empty());
        assert!(says(&sessions, "Template “Mine” · Draft discarded."));
        assert_eq!(
            undo(&mut sessions, &format!("Undo discard of {name}")),
            None
        );
        check(&mut sessions, &mut drafts, true, false);
        assert_eq!(
            sessions.editor_draft(false).unwrap().body.as_str(),
            "Cross at dawn."
        );
        assert_eq!(sessions.editor_draft(true).unwrap().body.as_str(), "Mine");
        discard(&mut sessions, false);
        assert_eq!(undo(&mut sessions, "Undo discard of Mine"), None);
        check(&mut sessions, &mut drafts, false, true);
        assert_eq!(
            sessions.editor_draft(true).unwrap().body.as_str(),
            "Mine The river. [[Ford]]"
        );
        discard(&mut sessions, true);
        check(&mut sessions, &mut drafts, false, false);
        assert!(!note.exists() && !template.exists());
        drafts.restart();
        let (mut reopened, _) = opened(&campaign);
        reopened.recover(&mut drafts);
        assert!(reopened.unsaved_work().is_empty());
        sessions.gv_note_set("A new crossing.");
        check(&mut sessions, &mut drafts, true, false);
    }

    #[test]
    fn a_parked_session_keeps_undo_when_its_file_changes() {
        for missing in [true, false] {
            let (_dirs, [campaign, _]) = two_campaigns();
            let (mut sessions, _) = opened(&campaign);
            let one = sessions.gv_selected_note().unwrap().clone();
            let two = note_in(sessions.folder.as_ref().unwrap(), 2, "Two", "");
            sessions.refresh();
            let first = fs::read_to_string(&one.path).unwrap();
            sessions.gv_note_set("My words.\n");
            let (act, label) = if missing {
                fs::remove_file(&one.path).unwrap();
                (DraftAct::Discard, "Undo discard of")
            } else {
                fs::write(&one.path, format!("{first}Outside.\n")).unwrap();
                (DraftAct::Reload, "Undo reload")
            };
            sessions.flush();
            sessions.read_folder();
            let label = format!("{label} {}", sessions.note_name().unwrap());
            let revision = sessions.editor_draft(false).unwrap().revision();
            sessions.draft_act(false, revision, act);
            if missing {
                assert!(sessions.gv_selected_note().is_none());
                assert_eq!(undo(&mut sessions, &label), None, "still missing");
                let draft = sessions.editor_draft(false).unwrap();
                assert_eq!(draft.body.as_str(), "My words.\n");
                assert!(!one.path.exists());
                sessions.draft_act(false, draft.revision(), act);
            }
            sessions.open(two.id);
            assert_eq!(sessions.selected, Some(two.id));
            sessions.gv_note_set("Other words.\n");
            sessions.flush();
            let other = fs::read_to_string(&two.path).unwrap();
            assert!(other.ends_with("Other words.\n"));
            let latest = format!("{first}Later.\n");
            fs::write(&one.path, &latest).unwrap();
            sessions.refresh();
            sessions.open(one.id);
            sessions.follow_left();
            assert!(
                sessions
                    .editor_draft(false)
                    .unwrap()
                    .body
                    .ends_with("Later.\n")
            );
            assert_eq!(undo(&mut sessions, &label), None);
            let draft = sessions.editor_draft(false).unwrap();
            assert_eq!(draft.body.as_str(), "My words.\n");
            assert_eq!(draft.disk(), Some(latest.as_str()));
            sessions.flush();
            assert_eq!(fs::read_to_string(&one.path).unwrap(), latest);
            assert_eq!(fs::read_to_string(&two.path).unwrap(), other);
        }
    }

    #[test]
    fn a_deleted_template_waits_for_its_folder() {
        use std::os::unix::fs::PermissionsExt;
        let (_dirs, [a, b]) = two_campaigns();
        let (mut sessions, mut book) = opened(&a);
        let delete = |sessions: &mut Sessions| {
            let seen = sessions.template_print("Mine");
            let plan = sessions.template_deletion("Mine", seen).unwrap();
            sessions.delete_template("Mine", seen, &plan.confirmed());
        };
        sessions.select_template("Mine");
        let path = sessions.template_draft.as_ref().unwrap().path.clone();
        delete(&mut sessions);
        assert!(!path.exists());
        let folder = path.parent().unwrap();
        let away = folder.with_file_name("Offline");
        let manifest = folder.join("Campaign.md");
        fs::copy(b.path.join("Campaign.md"), &manifest).unwrap();
        let why = undo(&mut sessions, "Undo delete Mine");
        assert!(
            !path.exists(),
            "Undo restored a template in another campaign"
        );
        assert!(why.unwrap().contains("Mine.md"));
        fs::remove_file(&manifest).unwrap();
        fs::rename(folder, &away).unwrap();
        assert!(undo(&mut sessions, "Undo delete Mine").is_some());
        assert!(!folder.exists());
        fs::rename(away, folder).unwrap();
        assert_eq!(undo(&mut sessions, "Undo delete Mine"), None);
        let read = || fs::read_to_string(&path).unwrap();
        assert_eq!(read(), "Mine");

        // The file goes away under typed words: they stay on screen, and Overwrite and Discard work.
        let ctx = StateContext::new();
        let mut gone = |sessions: &mut Sessions, words: &str| {
            typed(sessions.template_draft.as_mut().unwrap(), words);
            fs::remove_file(&path).unwrap();
            sessions.last_check = None;
            sessions.poll(&ctx, Some(&a), &mut book);
            sessions.flush();
            sessions.refresh();
            assert_eq!(sessions.open_template().as_deref(), Some("Mine"));
            let draft = sessions.editor_draft(true).unwrap();
            assert!(draft.state.is_missing() && draft.body.ends_with(words));
        };
        let act = |sessions: &mut Sessions, act| {
            let shown = sessions.editor_draft(true).unwrap().revision();
            sessions.draft_act(true, shown, act);
        };
        gone(&mut sessions, " Rain.");
        fs::write(&path, "Theirs").unwrap();
        sessions.template_draft.as_mut().unwrap().follow_disk();
        act(&mut sessions, DraftAct::Overwrite);
        assert_eq!(read(), "Mine Rain.");
        let mut late = sessions.editor_draft(true).unwrap().clone();
        typed(&mut late, " Fog.");
        gone(&mut sessions, " Fog.");
        // The campaign still owns the path while the Templates folder is absent.
        let mut check = |sessions: &mut Sessions| {
            sessions.check_files();
            sessions.poll(&ctx, Some(&a), &mut book);
            sessions.editor_draft(true).unwrap().problem()
        };
        for unreadable in [false, true] {
            fs::remove_dir(folder).unwrap();
            act(&mut sessions, DraftAct::SaveAgain);
            assert!(
                check(&mut sessions)
                    .unwrap()
                    .contains("Session folder is gone.")
            );
            assert!(!folder.exists());
            fs::create_dir(folder).unwrap();
            if unreadable {
                let mode = fs::metadata(folder).unwrap().permissions();
                fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
                assert!(fs::read_dir(folder).is_err());
                let why = check(&mut sessions);
                fs::set_permissions(folder, mode).unwrap();
                assert!(why.unwrap().contains("no permission to read"));
            }
            assert_eq!(check(&mut sessions), None, "the Templates folder is back");
            let draft = sessions.editor_draft(true).unwrap();
            assert!(draft.state.is_missing() && draft.body.ends_with(" Fog."));
            assert!(!path.exists());
        }
        // One idle save saw the gap in the restore. The other first sees the new folder.
        let mut returned = sessions.editor_draft(true).unwrap().clone();
        fs::remove_dir(folder).unwrap();
        act(&mut sessions, DraftAct::SaveAgain);
        assert!(
            check(&mut sessions)
                .unwrap()
                .contains("Session folder is gone.")
        );
        fs::create_dir(folder).unwrap();
        fs::copy(b.path.join("Campaign.md"), &manifest).unwrap();
        let why = check(&mut sessions).unwrap();
        assert!(
            why.contains("Mine.md") && why.contains("belongs to another campaign"),
            "{why}"
        );
        let draft = sessions.editor_draft(true).unwrap();
        assert!(draft.state.is_missing());
        assert_eq!(draft.body.as_str(), "Mine Rain. Fog.");
        assert!(!path.exists());
        let refused = |draft: &Draft| {
            draft
                .problem()
                .unwrap()
                .contains("belongs to another campaign")
        };
        late.save();
        assert!(refused(&late));
        assert!(late.discard(), "the first save also found no template");
        assert_eq!(late.body.as_str(), "Mine Rain.");
        late.undo_dropped();
        assert!(late.state.is_missing() && late.body.ends_with(" Fog."));
        assert!(!path.exists());
        assert!(returned.discard(), "the template is still missing");
        returned.undo_dropped();
        assert!(returned.state.is_missing() && returned.body.ends_with(" Fog."));
        fs::write(&path, "Another campaign's template.").unwrap();
        late.follow_disk();
        late.save_again();
        assert!(refused(&late) && !late.state.is_missing() && !late.discard());
        assert!(late.body.ends_with(" Fog.") && late.disk().is_none());
        assert!(!returned.discard());
        assert!(refused(&returned));
        assert!(returned.body.ends_with(" Fog.") && returned.disk().is_none());
        assert_eq!(read(), "Another campaign's template.");
        fs::remove_file(&path).unwrap();
        fs::remove_file(&manifest).unwrap();
        assert_eq!(
            check(&mut sessions),
            None,
            "the Templates folder is ours again"
        );
        act(&mut sessions, DraftAct::Discard);
        assert_eq!(sessions.open_template().unwrap(), "Mine");
        assert_eq!(undo(&mut sessions, "Undo discard of Mine"), None);
        act(&mut sessions, DraftAct::Discard);
        assert!(offered(&sessions, "Undo discard of Mine"));
        sessions.select_template("Standard session");
        assert_eq!(sessions.open_template().unwrap(), "Standard session");
        assert!(
            !offered(&sessions, "Undo discard of Mine"),
            "the discarded draft is gone"
        );
        fs::write(&path, "Mine").unwrap();
        sessions.refresh();
        sessions.select_template("Mine");
        delete(&mut sessions);
        sessions.poll(&StateContext::new(), Some(&b), &mut book);
        assert!(sessions.acts.is_empty() && !path.exists());
    }

    #[test]
    fn a_split_keeps_a_handwritten_link_open_across_a_rename() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let note = sessions.gv_selected_note().unwrap().clone();
        let event = "---\ntimeline_version: 3\n---\n- Travel ^a\n";
        let text = format!("{event}  - Session: [[{}]]\n", note.link());
        fs::write(book.path().unwrap(), &text).unwrap();
        assert!(book.read_if_changed());
        let renamed = note.path.with_file_name("Second.md");
        fs::rename(&note.path, &renamed).unwrap();
        sessions.read_folder();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        // Sync restores the old name while the open event still belongs to the moved note.
        fs::copy(&renamed, &note.path).unwrap();
        sessions.refresh();
        assert_eq!(sessions.gv_selected_note().unwrap().path, renamed);
        assert_eq!(book.events()[0].session, Some(note.id));
        let seen = sessions.copies().unwrap();
        sessions.separate_copy(&seen, &note.path, &mut book);
        assert_eq!(fs::read(&note.path).unwrap(), fs::read(&renamed).unwrap());
        assert!(says(&sessions, "Timeline.md"));

        // Separate the open file instead. The link now names the file that kept the history.
        let before = fs::read(&note.path).unwrap();
        sessions.separate_copy(&sessions.copies().unwrap(), &renamed, &mut book);
        let separate = fs::read(&renamed).unwrap();
        assert_ne!(separate, before);
        let undo = "Undo separating Second.md";
        let refused = undo_identity(&mut sessions, &mut book, undo).unwrap();
        assert!(refused.contains("Timeline"), "{refused}");
        assert_eq!(fs::read(&renamed).unwrap(), separate);
        assert_eq!(fs::read(&note.path).unwrap(), before);
        assert_eq!(sessions.gv_selected_note().unwrap().path, note.path);
        assert_eq!(book.events()[0].session, Some(note.id));
        assert_eq!(fs::read_to_string(book.path().unwrap()).unwrap(), text);
        assert_eq!(opened(&campaign).1.events()[0].session, Some(note.id));

        // Removing just the link lets Undo restore both files.
        fs::write(book.path().unwrap(), event).unwrap();
        assert!(book.read_if_changed());
        assert_eq!(book.events()[0].session, None);
        assert_eq!(undo_identity(&mut sessions, &mut book, undo), None);
        assert_eq!(sessions.gv_selected_note().unwrap().path, renamed);
        assert_eq!(fs::read(&renamed).unwrap(), before);
        assert_eq!(fs::read(&note.path).unwrap(), before);
        assert_eq!(fs::read_to_string(book.path().unwrap()).unwrap(), event);
    }

    #[test]
    fn a_split_keeps_the_session_link_after_restart() {
        for source in [
            "saved",
            "unsaved",
            "synced",
            "alias",
            "same name",
            "kept name",
            "missing link",
            "handwritten in a subfolder",
            "the other session’s link",
        ] {
            let (_dirs, [campaign, _]) = two_campaigns();
            let (mut sessions, mut book) = opened(&campaign);
            let note = sessions.gv_selected_note().unwrap().clone();
            let other_link = source == "the other session’s link";
            let copy = if source == "same name" {
                let dir = note.path.with_file_name("Copies");
                fs::create_dir(&dir).unwrap();
                dir.join(note.path.file_name().unwrap())
            } else if other_link || source == "handwritten in a subfolder" {
                let dir = note.path.with_file_name("Chronicle");
                fs::create_dir(&dir).unwrap();
                dir.join("Winter Ford.md")
            } else {
                note.path.with_file_name("Second.md")
            };
            let before = fs::read(&note.path).unwrap();
            fs::write(&copy, &before).unwrap();
            sessions.refresh();
            let seen = sessions.copies().unwrap();
            let add = |book: &mut Book| {
                book.add(Kind::Travel, Some(note.id));
                book.save();
                assert_eq!(book.error, None);
            };
            match source {
                "handwritten in a subfolder" | "the other session’s link" => {
                    let event = "---\ntimeline_version: 3\n---\n- Travel ^a\n  - Session: ";
                    let path = book.path().unwrap().to_owned();
                    fs::write(&path, format!("{event}[[{}]]\n", note.link())).unwrap();
                    assert!(book.read_if_changed());
                    let recap = recorded_events(&book, note.id);
                    assert_eq!(recap.len(), 1);
                    // The proposed name already belongs to an unrelated session in another folder.
                    let south = note.path.with_file_name("South");
                    fs::create_dir(&south).unwrap();
                    let second = south.join("winter ford.md");
                    let south_id = Uuid::new_v4();
                    let other = String::from_utf8(before.clone())
                        .unwrap()
                        .replace(&note.id.to_string(), &south_id.to_string());
                    fs::write(&second, &other).unwrap();
                    sessions.refresh();
                    sessions.separate_copy(&seen, &note.path, &mut book);
                    let reason = &sessions.acts.newest_first().next().unwrap().words;
                    assert!(reason.contains("Chronicle/Winter Ford.md"), "{reason}");
                    assert!(reason.contains("South/winter ford.md"), "{reason}");
                    assert!(reason.contains("unique name"), "{reason}");
                    assert!(!reason.contains("[[Winter Ford]]"), "{reason}");
                    assert_eq!(fs::read(&note.path).unwrap(), before);
                    assert_eq!(fs::read(&copy).unwrap(), before);
                    assert_eq!(fs::read_to_string(&second).unwrap(), other);
                    assert_eq!(recorded_events(&book, note.id), recap);
                    if other_link {
                        // The bare link names South. Neither choice should move its event to Chronicle.
                        let text = format!("{event}[[Winter Ford]]\n");
                        fs::write(&path, &text).unwrap();
                        assert!(book.read_if_changed());
                        assert_eq!(book.events()[0].session, Some(south_id));
                        sessions.acts.take_refusal();
                        for choice in [&note.path, &copy] {
                            sessions.separate_copy(&seen, choice, &mut book);
                            let reason = sessions
                                .acts
                                .take_refusal()
                                .expect("the link would lose its owner");
                            assert!(
                                reason.contains("Give Chronicle/Winter Ford.md a unique name"),
                                "{reason}"
                            );
                            assert!(
                                reason.contains("keep links to South/winter ford.md unchanged"),
                                "{reason}"
                            );
                            assert_eq!(
                                reason.contains("only for this session’s events"),
                                choice == &note.path,
                                "{reason}"
                            );
                            assert_eq!(fs::read(&note.path).unwrap(), before);
                            assert_eq!(fs::read(&copy).unwrap(), before);
                            assert_eq!(fs::read_to_string(&path).unwrap(), text);
                        }
                        let unique = copy.with_file_name("Frozen Ford.md");
                        fs::rename(&copy, &unique).unwrap();
                        sessions.refresh();
                        sessions.separate_copy(&sessions.copies().unwrap(), &note.path, &mut book);
                        let (mut restarted, read) = opened(&campaign);
                        assert_eq!(restarted.gv_notes().len(), 3);
                        assert_eq!(restarted.gv_note_of(note.id).unwrap().path, unique);
                        assert_eq!(read.events()[0].session, Some(south_id));
                        assert_eq!(fs::read_to_string(path).unwrap(), text);
                        assert_eq!(fs::read_to_string(second).unwrap(), other);
                        continue;
                    }
                    fs::remove_file(second).unwrap();
                    sessions.refresh();
                    sessions.separate_copy(&seen, &note.path, &mut book);
                    assert_eq!(fs::read(&note.path).unwrap(), before);
                    assert_eq!(fs::read(&copy).unwrap(), before);
                    assert!(says(&sessions, "Chronicle/Winter Ford.md"));
                    let link = "[[Winter Ford]]";
                    let advice = says(&sessions, &format!("Use {link} without the folder."));
                    let away = note.path.with_file_name("Crossing.md");
                    fs::rename(&note.path, &away).unwrap();
                    let text = format!("{event}{link}\n");
                    fs::write(&path, &text).unwrap();
                    sessions.refresh();
                    sessions.separate_copy(&sessions.copies().unwrap(), &away, &mut book);
                    let (mut restarted, read) = opened(&campaign);
                    assert_eq!(restarted.gv_notes().len(), 2);
                    assert_eq!(restarted.gv_note_of(note.id).unwrap().path, copy);
                    assert_eq!(fs::read(&copy).unwrap(), before);
                    assert_eq!(fs::read_to_string(path).unwrap(), text);
                    assert_eq!(recorded_events(&read, note.id), recap);
                    assert!(
                        advice,
                        "name the exact link that keeps the event in the recap"
                    );
                    continue;
                }
                "synced" => add(&mut opened(&campaign).1),
                "alias" => {
                    add(&mut book);
                    let path = book.path().unwrap();
                    let saved = fs::read_to_string(path).unwrap();
                    fs::write(path, saved.replace(&note.link(), "Second")).unwrap();
                }
                "unsaved" => {
                    book.add(Kind::Travel, Some(note.id));
                }
                "missing link" => fs::write(
                    book.path().unwrap(),
                    "---\ntimeline_version: 3\n---\n- Travel ^a\n  - Session: [[Second]]\n",
                )
                .unwrap(),
                _ => add(&mut book),
            }
            let separate = if matches!(source, "kept name" | "missing link" | "alias") {
                &copy
            } else {
                &note.path
            };
            sessions.separate_copy(&seen, separate, &mut book);
            if source == "unsaved" {
                sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
                book.save();
                assert_eq!(book.error, None);
            }
            let (restarted, read) = opened(&campaign);
            let linked = read.events()[0].session;
            if source == "missing link" {
                let new = restarted
                    .gv_notes()
                    .iter()
                    .find(|n| n.path == copy)
                    .unwrap();
                assert_eq!(linked, Some(new.id));
            } else {
                assert_eq!(linked, Some(note.id), "{source}");
            }
            if matches!(source, "saved" | "unsaved" | "synced" | "alias") {
                assert_eq!(fs::read(&note.path).unwrap(), before);
                assert_eq!(fs::read(&copy).unwrap(), before);
                assert!(
                    says(&sessions, "Timeline.md")
                        && says(&sessions, &sessions.relative_file(separate))
                );
            } else {
                assert_eq!(restarted.gv_notes().len(), 2, "{source}");
            }
        }
    }

    fn undo_identity(sessions: &mut Sessions, book: &mut Book, label: &str) -> Option<String> {
        undo(sessions, label)
            .or_else(|| finish_identity_undo(sessions, book, label, SavedRuns::default()))
    }

    fn finish_identity_undo(
        sessions: &mut Sessions,
        book: &mut Book,
        label: &str,
        runs: SavedRuns,
    ) -> Option<String> {
        let walks = splat_content::content::work::folders_walked();
        sessions.answer_identity_undo(book, || runs);
        assert_eq!(splat_content::content::work::folders_walked(), walks);
        sessions
            .acts
            .newest_first()
            .find(|act| act.undo.as_deref() == Some(label))?
            .refused
            .clone()
    }

    #[test]
    fn undo_of_a_split_keeps_the_new_sessions_work() {
        for work in [
            "event",
            "synced",
            "continued fight",
            "unfinished fight",
            "processing",
            "scene",
            "parked draft",
            "play",
            "summary",
            "tracker",
            "changed files",
            "folder",
            "other",
        ] {
            let (_dirs, [campaign, _]) = two_campaigns();
            let (mut sessions, mut book) = opened(&campaign);
            let note = sessions.gv_selected_note().unwrap().clone();
            let copy = note.path.with_file_name("Second.md");
            fs::copy(&note.path, &copy).unwrap();
            sessions.refresh();
            let walks = splat_content::content::work::folders_walked();
            sessions.separate_copy(&sessions.copies().unwrap(), &copy, &mut book);
            assert_eq!(splat_content::content::work::folders_walked(), walks);
            let expected = fs::read(&copy).unwrap();
            let new = sessions
                .gv_notes()
                .iter()
                .find(|n| n.path == copy)
                .unwrap()
                .id;
            sessions.open(new);
            sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
            match work {
                "unfinished fight" => {}
                "event" => {
                    book.add(Kind::Travel, Some(new));
                }
                "synced" => {
                    let mut synced = opened(&campaign).1;
                    synced.add(Kind::Travel, Some(new));
                    synced.save();
                    assert_eq!(synced.error, None);
                }
                "continued fight" => {
                    let fight = book.add(Kind::Encounter, Some(note.id));
                    assert!(book.edit_event(&fight, |event| {
                        event.run = Some(Uuid::new_v4());
                        event.record_play(Some(new), 1);
                    }));
                }
                "processing" => {
                    sessions.job = Some((
                        Job::held(copy.with_extension("wav"), processing::Progress::Reading),
                        new,
                    ));
                }
                "scene" => {
                    sessions.open_scene_field();
                    sessions.type_scene(new, "The bridge".into());
                    sessions.close_scene_field();
                    sessions.open(note.id);
                }
                "parked draft" => {
                    typed(sessions.draft.as_mut().unwrap(), "Mine.");
                    let revision = sessions.draft.as_ref().unwrap().revision();
                    sessions.draft_act(false, revision, DraftAct::Reload);
                    sessions.open(note.id);
                }
                "play" => sessions.play_shown(new, &book).unwrap(),
                "summary" => {
                    let clips =
                        crate::sessions::clip::recordings_folder(note.path.parent().unwrap(), new);
                    fs::create_dir_all(&clips).unwrap();
                    fs::write(
                        processing::summary_path(&clips.join("Evening.wav")),
                        "My summary.",
                    )
                    .unwrap();
                }
                "changed files" | "folder" => {}
                "tracker" => {
                    let ledger = splat_campaign::trackers::ledger::path(&campaign.path);
                    fs::write(ledger, format!("---\ntrackers_version: 1\nchanges:\n- id: c-1a2b3c4d\n  tracker: seals\n  add: 1\n  session: {new}\n---\n")).unwrap();
                }
                _ => {
                    book.add(Kind::Travel, Some(note.id));
                    book.save();
                    assert_eq!(book.error, None);
                    sessions.open(note.id);
                    sessions.open_scene_field();
                    sessions.type_scene(note.id, "The bird".into());
                    typed(sessions.draft.as_mut().unwrap(), "My words.");
                }
            }
            let label = "Undo separating Second.md";
            assert_eq!(undo(&mut sessions, label), None);
            // Sync can change the folder after the key and before the next poll.
            let mut runs = SavedRuns::default();
            match work {
                "unfinished fight" | "other" => {
                    use crate::encounter_run::{PlanPlace, SavedRunInfo, Standing};
                    let session = if work == "other" { note.id } else { new };
                    let mut setup =
                        SavedRunInfo::fixture("Setup.json", "Ford", Standing::Unfinished);
                    setup.id = Some(Uuid::new_v4());
                    setup.round = 0;
                    setup.plan = Some(PlanPlace {
                        session,
                        key: "dusk".into(),
                        copies: 1,
                        single: true,
                    });
                    runs = SavedRuns::new(vec![setup]);
                }
                "changed files" => {
                    fs::copy(&copy, note.path.with_file_name("Third.md")).unwrap();
                }
                "folder" => {
                    crate::sessions::save_folder(&campaign, "Journals").unwrap();
                }
                _ => {}
            }
            let refused = finish_identity_undo(&mut sessions, &mut book, label, runs);
            if work == "other" {
                assert_eq!(refused, None);
                assert_eq!(fs::read(&copy).unwrap(), fs::read(&note.path).unwrap());
                assert_eq!(opened(&campaign).1.events()[0].session, Some(note.id));
                assert_eq!(sessions.scene_field(), Some((note.id, "The bird")));
                assert!(sessions.draft.as_ref().unwrap().body.ends_with("My words."));
            } else {
                let reason = match work {
                    "event" | "synced" | "continued fight" => "Timeline",
                    "parked draft" => "draft",
                    "summary" => "recording",
                    "changed files" => {
                        assert_eq!(
                            fs::read(note.path.with_file_name("Third.md")).unwrap(),
                            expected
                        );
                        "Second.md and Third.md share a session ID. Move Third.md out of the session folder, then try Undo again."
                    }
                    _ => work,
                };
                assert!(
                    refused.as_deref().is_some_and(|why| why.contains(reason)),
                    "{work}: {refused:?}"
                );
                assert_eq!(fs::read(&copy).unwrap(), expected, "{work}");
                assert!(sessions.gv_note_of(new).is_some());
            }
        }
    }

    #[test]
    fn undo_of_a_conversion_keeps_the_new_sessions_work() {
        let (_dirs, [campaign, other]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let folder = sessions.folder.clone().unwrap();
        let old = folder.join("Session 2 - Mill.md");
        fs::write(&old, "Wheels turn.\n").unwrap();
        sessions.refresh();
        sessions.use_old_notes();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        let new = sessions
            .gv_notes()
            .iter()
            .find(|n| n.path == old)
            .unwrap()
            .id;
        let after = fs::read(&old).unwrap();
        let manifest = folder.join("Campaign.md");
        fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        let why = undo_identity(&mut sessions, &mut book, "Undo use as sessions");
        assert_eq!(fs::read(&old).unwrap(), after);
        assert!(why.unwrap().contains("Session 2 - Mill.md"));
        fs::remove_file(&manifest).unwrap();
        sessions.refresh();
        let clips = crate::sessions::clip::recordings_folder(&folder, new);
        fs::create_dir_all(&clips).unwrap();
        let wav = clips.join("Evening.wav");
        fs::write(&wav, crate::recording::wav_bytes(&[100])).unwrap();
        let label = "Undo use as sessions";
        assert!(undo_identity(&mut sessions, &mut book, label).is_some());
        assert_eq!(fs::read(&old).unwrap(), after);
        fs::remove_file(wav).unwrap();

        // The first session of this fight was already missing. The one where it
        // continued still exists. Only that link needs its session back.
        let missing = Uuid::from_u128(37);
        let mut fight = timeline::Event::new("t-ford".into(), Kind::Encounter, Some(missing));
        fight.run = Some(Uuid::from_u128(42));
        fight.record_play(Some(new), 1);
        let timeline = book.path().unwrap().to_owned();
        let exact = timeline::formats::render(&[fight], &book.session_links) + "  My  own line.\n";
        fs::write(&timeline, &exact).unwrap();
        assert!(book.read_if_changed());
        assert!(book.events()[0].is_in(Some(new)));
        assert!(book.remove("t-ford", &[]));
        let delete = book.acts.of("t-ford").unwrap().id;
        book.save();
        assert_eq!(undo_identity(&mut sessions, &mut book, label), None);
        assert_eq!(fs::read_to_string(&old).unwrap(), "Wheels turn.\n");
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert!(
            !book.undo(delete),
            "restored a fight that continued in a removed session"
        );
        assert!(book.events().is_empty());
        let redo = sessions.acts.next(true).unwrap().id;
        assert_eq!(
            design::acts::undo(&mut sessions, |s| &mut s.acts, redo),
            None
        );
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert_eq!(fs::read(&old).unwrap(), after);
        assert!(book.undo(delete));
        book.save();
        assert_eq!(fs::read_to_string(&timeline).unwrap(), exact);
        assert_eq!(book.events()[0].session, Some(missing));
    }

    #[test]
    fn a_synced_campaign_keeps_its_timeline_through_undo_and_recovery() {
        let (_dirs, [campaign, other]) = two_campaigns();
        let folder = super::super::save_folder(&campaign, "Other/Sessions").unwrap();
        let manifest = campaign.path.join("Other/Campaign.md");
        let arrive = || fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        let path = folder.join("Timeline.md");
        let (_, mut book) = opened(&campaign);
        let event = book.add(Kind::Event, None);
        let add = book
            .record_added(&event, None, crate::saved_runs::SavedRuns::none())
            .unwrap();
        book.edit_event(&event, |e| e.notes = "At the mill.".into());
        book.save();
        let before = fs::read(&path).unwrap();
        arrive();
        assert!(
            !book.undo(add),
            "Undo removed a saved event in another campaign"
        );
        let why = book.act(add).unwrap().refused.as_deref().unwrap();
        assert!(why.contains("Other/Sessions/Timeline.md"), "{why}");
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(book.events()[0].notes, "At the mill.");
        fs::remove_file(&manifest).unwrap();
        assert!(book.undo(add));
        assert!(book.events().is_empty());
        assert!(book.undo(add));
        book.save();
        assert_eq!(fs::read(&path).unwrap(), before);
        book.edit_event(&event, |e| e.notes = "Changed at the mill.".into());
        arrive();
        book.save();
        assert!(
            book.error
                .as_deref()
                .unwrap()
                .contains("Other/Sessions/Timeline.md")
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        book.recover(&mut drafts);
        drafts.restart();
        let (_, mut resumed) = opened(&campaign);
        resumed.recover(&mut drafts);
        resumed.save();
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(&manifest).unwrap();
        resumed.retry_read();
        resumed.save();
        assert_eq!(resumed.events()[0].notes, "Changed at the mill.");
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("Changed at the mill.")
        );

        let outside = tempfile::tempdir().unwrap();
        super::super::save_folder(&campaign, outside.path().to_str().unwrap()).unwrap();
        let (_, mut book) = opened(&campaign);
        let event = book.add(Kind::Event, None);
        let add = book
            .record_added(&event, None, crate::saved_runs::SavedRuns::none())
            .unwrap();
        let nested = outside.path().join("Archive");
        fs::create_dir(&nested).unwrap();
        let source = other.path.join("Campaign.md");
        fs::copy(&source, nested.join("Game.md")).unwrap();
        book.edit_event(&event, |e| e.notes = "In the inn.".into());
        book.save();
        assert!(
            fs::read_to_string(outside.path().join("Timeline.md"))
                .unwrap()
                .contains("In the inn.")
        );
        let path = outside.path().join("Timeline.md");
        let before = fs::read(&path).unwrap();
        let manifest = outside.path().join("Game.md");
        fs::copy(&source, &manifest).unwrap();
        assert!(
            !book.undo(add),
            "Undo in another campaign's external folder"
        );
        book.edit_event(&event, |e| e.notes = "Out by the well.".into());
        book.save();
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(&manifest).unwrap();
        book.retry_read();
        book.save();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("Out by the well.")
        );
    }

    #[test]
    fn redo_add_keeps_the_notes_when_the_session_cannot_come_back() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let old = sessions.folder.clone().unwrap().join("Session 2 - Mill.md");
        fs::write(&old, "Wheels turn.\n").unwrap();
        sessions.refresh();
        sessions.use_old_notes();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        let mill = sessions
            .gv_notes()
            .iter()
            .find(|n| n.path == old)
            .unwrap()
            .id;
        let event = book.add(Kind::Event, Some(mill));
        let add = book
            .record_added(&event, Some("Mill"), crate::saved_runs::SavedRuns::none())
            .unwrap();
        book.edit_event(&event, |e| e.notes = "From  the mill.\nTwo bells.".into());
        book.save();
        assert!(book.undo(add));
        assert!(book.events().is_empty());
        assert_eq!(
            undo_identity(&mut sessions, &mut book, "Undo use as sessions"),
            None
        );
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        let redo = sessions.acts.next(true).expect("Redo conversion").id;
        fs::write(&old, "An outside change.\n").unwrap();
        let _ = design::acts::undo(&mut sessions, |s| &mut s.acts, redo);
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert_eq!(sessions.acts.applied(redo), None);
        assert!(!book.session_links.contains_key(&mill));
        assert_eq!(book.acts.next(true).expect("Redo add").id, add);
        assert!(
            book.undo(add),
            "Redo lost the words after the session changed"
        );
        book.save();
        assert_eq!(book.events()[0].session, None);
        assert_eq!(book.events()[0].notes, "From  the mill.\nTwo bells.");
        let result = book.acts.of(&event).unwrap();
        assert_eq!(result.id, add);
        assert!(result.words.contains("missing"), "{}", result.words);
        assert!(!result.words.contains("Mill"));
        let (_, reopened) = opened(&campaign);
        assert_eq!(reopened.events(), book.events());
        assert_eq!(fs::read_to_string(&old).unwrap(), "An outside change.\n");
        assert!(book.undo(add));
        assert!(book.events().is_empty());
        assert!(book.undo(add));
        assert_eq!(book.events(), reopened.events());
    }

    #[test]
    fn a_thread_label_follows_the_files_with_the_same_name() {
        let (_dirs, [a, b]) = two_campaigns();
        let (mut sessions, mut book) = opened(&a);
        let note = sessions.gv_selected_note().unwrap().clone();
        let index = crate::lookup::ContentIndex::load(&[], Some(&a)).unwrap();
        sessions.play_shown(note.id, &book).unwrap();
        let label = |page: &mut Sessions| page.open_threads(&index).unwrap().label.clone();
        let plain = note.label();
        let named = format!("{plain} ({})", sessions.relative_file(&note.path));
        let other = note.path.with_file_name("Other.md");
        let id = Uuid::new_v4();
        assert_eq!(label(&mut sessions), plain);
        // Keep the note in play open and the World index fixed. Only the other file changes.
        for (number, title, expected) in [
            (1, "One", &named),
            (1, "Another", &plain),
            (1, "One", &named),
            (10, "One", &plain),
            (1, "One", &named),
        ] {
            let words = format!(
                "---\nsession_id: {id}\nsession_number: {number}\nsession_title: {title}\n---\n"
            );
            fs::write(&other, words).unwrap();
            sessions.refresh();
            assert_eq!(&label(&mut sessions), expected);
        }
        let moved = note.path.with_file_name("Moved.md");
        fs::rename(&note.path, &moved).unwrap();
        sessions.refresh();
        assert_eq!(label(&mut sessions), format!("{plain} (Moved.md)"));
        fs::rename(&moved, &note.path).unwrap();
        let twin = fs::read(&other).unwrap();
        fs::remove_file(&other).unwrap();
        sessions.refresh();
        assert_eq!(label(&mut sessions), plain);

        // A separate campaign can start as a copy of this session with the same ID.
        let other_folder = super::super::open_folder(&b).unwrap();
        let other_file = crate::sessions::list_notes(&other_folder)[0].path.clone();
        fs::copy(&note.path, other_file).unwrap();
        fs::write(&other, twin).unwrap();
        sessions.refresh();
        assert_eq!(label(&mut sessions), named);
        sessions.poll(&StateContext::new(), Some(&b), &mut book);
        sessions.play_shown(note.id, &book).unwrap();
        let index = crate::lookup::ContentIndex::load(&[], Some(&b)).unwrap();
        assert_eq!(sessions.open_threads(&index).unwrap().label, plain);
    }

    #[test]
    fn a_copy_becomes_a_separate_session_until_undo() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let note = sessions.gv_selected_note().unwrap().clone();
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        let before = read(&note.path);
        let copy = note.path.with_file_name("Session 1 - Copy.md");
        let label = "Undo separating Session 1 - Copy.md";
        let separate = |sessions: &mut Sessions, book: &mut Book, path: &Path| {
            let seen = sessions.copies().unwrap();
            sessions.separate_copy(&seen, path, book);
        };
        let found = |sessions: &mut Sessions| {
            fs::write(&copy, &before).unwrap();
            sessions.refresh();
            sessions.gv_note_of(note.id).unwrap().also[0].clone()
        };
        // The last reload can still give back an earlier draft. No edit is pending.
        typed(sessions.draft.as_mut().unwrap(), "Mine alone.\n");
        let mine = sessions.draft.as_ref().unwrap().body.as_str().to_owned();
        let theirs = format!("{before}Outside.\n");
        fs::write(&note.path, &theirs).unwrap();
        sessions.flush();
        let shown = sessions.draft.as_ref().unwrap().revision();
        sessions.draft_act(false, shown, DraftAct::Reload);
        assert!(!sessions.draft.as_ref().unwrap().unsaved());
        let reload = format!("Undo reload {}", note.label());
        found(&mut sessions);
        separate(&mut sessions, &mut book, &note.path);
        let reason = &sessions.acts.newest_first().next().unwrap().words;
        assert!(reason.contains(&reload), "{reason}");
        assert!(
            reason.contains("other copies") && reason.contains("F5"),
            "{reason}"
        );
        assert_eq!(read(&note.path), theirs);
        assert_eq!(read(&copy), before);
        fs::remove_file(&copy).unwrap();
        sessions.refresh();
        assert_eq!(undo(&mut sessions, &reload), None);
        assert_eq!(sessions.draft.as_ref().unwrap().body.as_str(), mine);
        assert_eq!(read(&note.path), theirs);
        sessions.draft.as_mut().unwrap().reload().unwrap();
        fs::write(&note.path, &before).unwrap();
        sessions.refresh();

        let also = found(&mut sessions);
        let other = before.replace(&note.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&also, &other).unwrap();
        separate(&mut sessions, &mut book, &also);
        assert!(says(&sessions, "no longer belongs to that session"));
        assert_eq!(read(&also), other);

        for changed in [&note.path, &copy] {
            let path = found(&mut sessions);
            let newer = format!("{before}A later edit.\n");
            fs::write(changed, &newer).unwrap();
            separate(&mut sessions, &mut book, &path);
            assert_eq!(read(changed), newer);
            assert_eq!(
                crate::sessions::list_notes(note.path.parent().unwrap()).len(),
                1,
                "a change to either file needs a fresh decision"
            );
            fs::write(changed, &before).unwrap();
        }

        let path = found(&mut sessions);
        typed(sessions.draft.as_mut().unwrap(), "Unsent.");
        separate(&mut sessions, &mut book, &note.path);
        assert_eq!(read(&note.path), before);
        assert!(sessions.draft.as_ref().unwrap().body.ends_with("Unsent."));
        sessions.draft.as_mut().unwrap().reload().unwrap();

        // The details form still points to the open file, even before typing in it.
        sessions.gv_edit_details();
        separate(&mut sessions, &mut book, &note.path);
        assert_eq!(read(&note.path), before);
        sessions.gv_form_set(FormField::Date, "2026-");
        sessions.leave_form();
        separate(&mut sessions, &mut book, &note.path);
        assert_eq!(read(&note.path), before);
        sessions.gv_edit_details();
        assert_eq!(sessions.form.as_ref().unwrap().date, "2026-");
        sessions.gv_form_cancel();

        // A new copy changes which file will take over. Ask again with the new list.
        let third = note.path.with_file_name("A.md");
        fs::write(&third, &before).unwrap();
        separate(&mut sessions, &mut book, &note.path);
        assert_eq!(read(&note.path), before);
        assert_eq!(sessions.gv_selected_note().unwrap().also.len(), 2);

        // The fresh warning names the file that will keep the original ID.
        let seen = sessions.copies().unwrap();
        assert_eq!(seen.choices().count(), 3);
        assert_eq!(
            seen.choices().last(),
            Some((note.path.as_path(), third.as_path()))
        );
        sessions.separate_copy(&seen, &note.path, &mut book);
        assert_ne!(read(&note.path), before);
        let keeper = sessions.gv_selected_note().unwrap();
        assert_eq!(keeper.id, note.id);
        assert_eq!(keeper.path, third);
        assert_eq!(keeper.also, std::slice::from_ref(&copy));
        let undo = format!("Undo separating {}", sessions.relative_file(&note.path));
        assert_eq!(undo_identity(&mut sessions, &mut book, &undo), None);
        assert_eq!(sessions.gv_selected_note().unwrap().path, note.path);
        for file in [&note.path, &third, &copy] {
            assert_eq!(read(file), before);
        }
        fs::remove_file(&third).unwrap();
        sessions.refresh();

        separate(&mut sessions, &mut book, &path);
        let after = read(&path);
        assert_ne!(after, before);
        let own = sessions.notes.iter().find(|note| note.path == path);
        let own = own.expect("its own session").id;
        // The extra copy can sort ahead of the file that Undo would change.
        fs::write(&third, &after).unwrap();
        let refused = undo_identity(&mut sessions, &mut book, label).unwrap();
        assert!(
            refused.contains("Session 1 - Copy.md and A.md share a session ID"),
            "{refused}"
        );
        assert!(
            refused.contains("Move A.md out of the session folder"),
            "{refused}"
        );
        assert_eq!(read(&third), after);
        assert_eq!(read(&path), after);
        fs::remove_file(&third).unwrap();
        sessions.refresh();
        // Undo waits while the new session has a form or typed words.
        sessions.select(Some(own));
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Date, "2026-");
        assert!(
            undo_identity(&mut sessions, &mut book, label)
                .unwrap()
                .contains("draft")
        );
        sessions.leave_form();
        assert!(
            undo_identity(&mut sessions, &mut book, label)
                .unwrap()
                .contains("draft")
        );
        sessions.gv_edit_details();
        sessions.gv_form_cancel();
        typed(sessions.draft.as_mut().unwrap(), "Unsaved.");
        assert!(
            undo_identity(&mut sessions, &mut book, label)
                .unwrap()
                .contains("draft")
        );
        assert_eq!(read(&path), after);
        sessions.draft.as_mut().unwrap().reload().unwrap();
        assert_eq!(undo_identity(&mut sessions, &mut book, label), None);
        assert_eq!(read(&path), before);

        let path = found(&mut sessions);
        separate(&mut sessions, &mut book, &path);
        fs::write(&path, "Other words").unwrap();
        assert!(undo_identity(&mut sessions, &mut book, label).is_some());
        assert_eq!(read(&path), "Other words");
    }

    #[test]
    fn integrity_d16_a_same_named_world_note_keeps_ambiguous_links() {
        session_rename_links(None);
        let outside = tempfile::tempdir().unwrap();
        session_rename_links(Some(outside.path()));
    }

    fn session_rename_links(outside: Option<&Path>) {
        let (_dirs, [campaign, other]) = two_campaigns();
        if let Some(folder) = outside {
            super::super::move_storage(&campaign, folder.to_str().unwrap()).unwrap();
        }
        let (mut sessions, _) = opened(&campaign);
        let words = |sessions: &Sessions| sessions.draft.as_ref().unwrap().body.as_str().to_owned();
        sessions.gv_note_set("[[Ash Pack#Members]]\n");
        let place = campaign.path.join("Ash Pack.md");
        fs::write(&place, "# Ash Pack\nA place, not the group.").unwrap();
        sessions.rename_links("Ash Pack", "Cinder Pack");
        assert_eq!(words(&sessions), "[[Ash Pack#Members]]\n");
        assert!((sessions.acts.newest_first()).any(design::acts::Acts::is_refusal));
        fs::remove_file(place).unwrap();
        sessions.rename_links("Ash Pack", "Cinder Pack");
        assert_eq!(words(&sessions), "[[Cinder Pack#Members]]\n");

        // A sync can put a campaign around two sessions after the list was read.
        let inside = sessions.folder.clone().unwrap().join("Other");
        let folder = inside.join("Sessions");
        fs::create_dir_all(&folder).unwrap();
        let link = "[[Ash Pack]]\n";
        let open = note_in(&folder, 2, "Two", link);
        let closed = note_in(&folder, 3, "Three", link);
        let own = sessions.draft.as_ref().unwrap().path.clone();
        sessions.gv_note_set(link);
        sessions.refresh();
        sessions.select(Some(open.id));
        sessions.gv_note_set("[[Ash Pack]] and my draft\n");
        let before = words(&sessions);
        let read = |note: &Note| fs::read_to_string(&note.path).unwrap();
        let files = [read(&open), read(&closed)];
        fs::copy(other.path.join("Campaign.md"), inside.join("Campaign.md")).unwrap();
        fs::write(inside.join("Ash Pack.md"), "# Ash Pack\n").unwrap();
        sessions.rename_links("Ash Pack", "Cinder Pack");
        assert_eq!(words(&sessions), before, "another campaign's draft");
        assert_eq!([read(&open), read(&closed)], files);
        assert!(
            fs::read_to_string(&own)
                .unwrap()
                .contains("[[Cinder Pack]]")
        );
        sessions
            .move_links(
                "Ash Pack",
                crate::sessions::NewName::File("Encounters/Ford"),
            )
            .unwrap();
        assert_eq!(words(&sessions), before);
        assert_eq!([read(&open), read(&closed)], files);

        let external = tempfile::tempdir().unwrap();
        super::super::save_folder(&campaign, external.path().to_str().unwrap()).unwrap();
        note_in(external.path(), 4, "Four", link);
        let (mut external, _) = opened(&campaign);
        external.rename_links("Ash Pack", "Cinder Pack");
        assert!(words(&external).contains("[[Cinder Pack]]"));
    }

    #[test]
    fn editing_notes_keeps_the_session_named_in_the_timeline() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (sessions, book) = opened(&campaign);
        let folder = sessions.folder.unwrap();
        let first = sessions.selected.unwrap();
        let path = book.path().unwrap();
        let file = "---\ntimeline_version: 3\n---\n- Travel ^a\n   - Notes: A\n   - Session: [[Session 2]]\n";
        let both = format!("{file}\n- Travel ^b\n  - Notes: West\n");
        fs::write(path, &both).unwrap();
        let (mut sessions, mut open) = opened(&campaign);
        assert_eq!(open.events()[0].session, None);
        assert_eq!(open.flags.len(), 1);
        let second = note_in(&folder, 2, "", "");
        assert_eq!(second.link(), "Session 2");
        sessions.refresh();
        sessions.poll(&StateContext::new(), Some(&campaign), &mut open);
        assert_eq!(open.session_links[&second.id], "Session 2");
        assert!(open.edit_event("b", |event| event.notes = "East".into()));
        open.save();
        assert_eq!(open.error, None);
        assert_eq!(open.events()[0].session, Some(second.id));
        assert_eq!(open.shape().of_session(Some(second.id)), &[0]);
        assert!(open.flags.is_empty());
        assert_eq!(opened(&campaign).1.events(), open.events());
        assert_eq!(
            fs::read(path).unwrap(),
            both.replace("West", "East").as_bytes()
        );

        // Deleting the session leaves the link in place. Editing B must still work.
        let note = fs::read(&second.path).unwrap();
        fs::remove_file(&second.path).unwrap();
        for (direction, owner) in [("North", None), ("South", Some(second.id))] {
            if owner.is_some() {
                fs::write(&second.path, &note).unwrap();
            }
            sessions.refresh();
            sessions.poll(&StateContext::new(), Some(&campaign), &mut open);
            assert_eq!(open.session_links.contains_key(&second.id), owner.is_some());
            assert!(open.edit_event("b", |event| event.notes = direction.into()));
            open.save();
            assert_eq!(open.error, None);
            assert_eq!(open.events()[0].session, owner);
            assert_eq!(open.flags.len(), usize::from(owner.is_none()));
            assert_eq!(
                open.shape().of_session(Some(second.id)).len(),
                usize::from(owner.is_some())
            );
            assert_eq!(
                fs::read(path).unwrap(),
                both.replace("West", direction).as_bytes()
            );
            assert_eq!(opened(&campaign).1.events(), open.events());
        }

        let saved = format!("  %% splat session={first} %%\n");
        for (link, machine, owner) in [
            ("Session 2", "", Some(second.id)),
            ("Session 2", &*saved, Some(second.id)),
            ("Missing", "", None),
            ("Missing", &*saved, Some(first)),
        ] {
            let file = file.replace("Session 2", link) + machine;
            fs::write(path, &file).unwrap();
            let mut book = opened(&campaign).1;
            assert_eq!(book.events()[0].session, owner);
            for notes in ["B", "C"] {
                assert!(book.edit_event("a", |event| event.notes = notes.into()));
                book.save();
                assert_eq!(book.error, None);
                book = opened(&campaign).1;
                assert_eq!(book.events()[0].session, owner, "{file}");
                assert_eq!(book.events()[0].notes, notes);
                assert_eq!(book.flags.len(), usize::from(link == "Missing"));
                let expected = file.replace("Notes: A", &format!("Notes: {notes}"));
                assert_eq!(fs::read(path).unwrap(), expected.as_bytes());
            }
        }
    }

    #[test]
    fn a_link_update_and_its_undo_write_only_the_links() {
        let (_dirs, [campaign, other]) = two_campaigns();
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
        // Another program adds one more old link before the press.
        let more = format!("{}[[Timeline#^{id}|Long rest]]\n", before[1]);
        fs::write(&paths[1], &more).unwrap();
        sessions.update_event_links(&book, &id);
        assert_eq!(read(), [before[0].clone(), more], "an offer of 4 links");
        let why = "No links changed. A note changed on disk.";
        let refusal = |sessions: &Sessions| sessions.acts.refusal().map(str::to_owned);
        let read_first = format!("{why} Read the new offer first.");
        assert_eq!(refusal(&sessions), Some(read_first));
        let offer = sessions.event_link_offer(&book, &id).expect("an offer");
        assert_eq!(offer.label, "Update 5 links");
        fs::write(&paths[1], &before[1]).unwrap();
        sessions.refresh();
        let new = before
            .clone()
            .map(|text| text.replace("|Long rest]]", "|Rest at the mill]]"));
        // Another program changes all of the links first, so there is no new offer to read.
        let write = |texts: &[String; 2]| {
            let mut files = paths.iter().zip(texts);
            files
                .try_for_each(|(path, text)| fs::write(path, text))
                .unwrap();
        };
        write(&new);
        sessions.update_event_links(&book, &id);
        assert_eq!(refusal(&sessions).as_deref(), Some(why));
        write(&before);
        sessions.refresh();
        sessions.update_event_links(&book, &id);
        assert_eq!(read(), new);
        assert!(sessions.event_link_offer(&book, &id).is_none());
        let label = "Undo link update";
        let outside = new[1].replace("Rest at the mill", "Paid the ferryman");
        fs::write(&paths[1], &outside).unwrap();
        assert!(undo(&mut sessions, label).is_some());
        assert_eq!(read(), [before[0].clone(), outside.clone()]);
        // A note that left the folder keeps its name in the reason.
        let away = campaign.path.join("Away.md");
        fs::rename(&paths[1], &away).unwrap();
        sessions.refresh();
        let why = undo(&mut sessions, label).unwrap();
        assert!(
            why.contains(&crate::sessions::path_name(&paths[1])),
            "{why}"
        );
        fs::rename(&away, &paths[1]).unwrap();
        sessions.refresh();
        fs::write(&paths[1], &new[1]).unwrap();
        assert_eq!(undo(&mut sessions, label), None, "the rest");
        assert_eq!(read(), before);
        // A write that fails names its note, in the update and in its Undo.
        let failing = |on: bool| {
            use splat_content_ui::note_draft::FAILING_FILE;
            FAILING_FILE.set(on.then(|| (paths[0].clone(), 28)));
        };
        let file = crate::sessions::path_name(&paths[0]);
        failing(true);
        sessions.update_event_links(&book, &id);
        failing(false);
        assert_eq!(read(), [before[0].clone(), new[1].clone()]);
        assert!(says(&sessions, &format!("{file} was not written.")));
        sessions.update_event_links(&book, &id);
        assert_eq!(read(), new);
        failing(true);
        assert!(undo(&mut sessions, label).unwrap().contains(&file));
        failing(false);
        assert_eq!(read()[0], new[0]);
        assert_eq!(undo(&mut sessions, label), None);
        assert_eq!(read()[0], before[0]);
        fs::write(&paths[1], &before[1]).unwrap();
        sessions.refresh();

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

        // The next save fixes the heading. The link still needs an offer after a restart.
        let (sessions, mut book) = opened(&other);
        let first = book.add(Kind::Day, None);
        let road = book.add(Kind::Travel, None);
        book.edit_event(&road, |event| event.duration = "1 day".into());
        let day = book.add(Kind::Day, None);
        book.save();
        let path = book.path().unwrap();
        let story = fs::read_to_string(path)
            .unwrap()
            .replace("## Day 2", "## Day 3");
        fs::write(path, story).unwrap();
        let links = format!(
            "[[Timeline#^{day}|Day 3]] and [[Timeline#^{day}|Arrival]] and [[Timeline#^{first}|Day 3]]."
        );
        let note = note_in(sessions.folder.as_deref().unwrap(), 2, "", &links);
        let read = || fs::read_to_string(&note.path).unwrap();
        let before = read();
        book.reload();
        book.add(Kind::Event, None);
        book.save();
        let (mut sessions, mut book) = opened(&other);
        let offer = sessions.event_link_offer(&book, &day);
        assert_eq!(
            offer.map(|offer| offer.label).as_deref(),
            Some("Update 1 link")
        );
        sessions.update_event_links(&book, &day);
        assert_eq!(
            read(),
            before.replacen("|Day 3]]", "|Day 2]]", 1),
            "only the old day link"
        );
        let refused = undo(&mut sessions, label);
        assert_eq!(
            (refused, read()),
            (None, before),
            "restore the written day link"
        );

        sessions.select(Some(note.id));
        book.edit_event(&first, |event| event.title = "The ford".into());
        for (id, words, changes) in [
            (&day, "Day 3", true),
            (&day, "Day 2", false),
            (&first, "Day 3: The ford", true),
            (&first, "Day 3: Old name", false),
            (&first, "Day 1", true), // the title just changed
            (&day, "the third day", false),
            (&road, "Day 3", false),
        ] {
            sessions.gv_note_set(&format!("[[Timeline#^{id}|{words}]]"));
            let offered = sessions.event_link_offer(&book, id).is_some();
            assert_eq!(offered, changes, "day link {words}");
        }
        // The new title has a blank, which ends a definition. The one below it stays.
        book.renamed_links
            .insert(first.clone(), vec!["Ford".into()]);
        let note = |label: &str, gap: &str| {
            format!(
                "See [the map][map].\n\n[^1]: [[Timeline#^{first}|{label}]]\n{gap}[map]: Maps/Keep.md\n"
            )
        };
        let words = |sessions: &Sessions| sessions.draft.as_ref().unwrap().body.as_str().to_owned();
        sessions.gv_note_set(&note("Ford", ""));
        sessions.update_event_links(&book, &first);
        assert_eq!(words(&sessions), note("Day 1: The ford", "\n"));
        assert_eq!(undo(&mut sessions, label), None);
        assert_eq!(words(&sessions), note("Ford", ""));
    }

    pub(super) fn bridge_fight(run: Uuid) -> timeline::RunFact {
        timeline::RunFact {
            id: run,
            copied_from: None,
            name: "Bridge Ambush".into(),
            round: 2,
            state: timeline::RunState::Running,
            past_outcomes: Default::default(),
            act: Default::default(),
        }
    }

    #[test]
    fn the_session_being_played_is_one_test_for_the_log_stamp_and_the_party_bar() {
        for (date, fight, recording) in [
            (Some("2026-05-10"), false, false),
            (Some("2026-05-09"), true, false),
            (Some("2026-05-09"), false, true),
            (None, true, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let created = date.map(|date| {
                let new = NewNote {
                    number: 3,
                    title: "",
                    date,
                    campaign: "Test",
                    template: "",
                };
                create_note(dir.path(), &new).unwrap().id
            });
            let mut sessions = Sessions {
                running: fight.then(Uuid::new_v4),
                folder: Some(dir.path().to_owned()),
                ..Sessions::default()
            };
            sessions.refresh();
            let current = sessions.current();
            assert_eq!(current, created);
            sessions.follow_fight(&Book::default());
            if recording {
                let tool = crate::recording::Tool::Simulated;
                let started = sessions.begin_recording(current.unwrap(), tool, None);
                started.unwrap();
            }
            let played = fight || recording;
            let expected = match (played, current) {
                (false, _) => Played::No,
                (true, None) => Played::NoNote,
                (true, Some(id)) => Played::Session(id),
            };
            assert_eq!(sessions.played_session(), expected);
            assert_eq!(sessions.party_bar_shows(), played);
            let link = (played && current.is_some()).then(|| "[[Session 3]]".to_owned());
            assert_eq!(sessions.current_link(), link);
            sessions.party_bar = Some(!played);
            assert_eq!(sessions.party_bar_shows(), !played, "the DM's choice");
            assert_eq!(sessions.played_session(), expected);
            sessions.party_bar = None;
            if link.is_some() {
                sessions.running = None;
                sessions.follow_fight(&Book::default());
                sessions.stop_recording(&StateContext::new());
                assert_eq!(sessions.current_link(), link, "play goes on");
                assert!(sessions.gv_end_play());
                assert!(sessions.current_link().is_none() && !sessions.party_bar_shows());
            }
        }
    }

    #[test]
    fn recovered_conflicts_leave_the_forms_behind_them_intact() {
        let (_dirs, [a, _]) = two_campaigns();
        let (mut sessions, _) = opened(&a);
        sessions.select_template("Mine");
        sessions.gv_new_template(false);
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
        // Sync changes both files while the comparisons are open. Keep typing, then restart.
        let outside = format!("{outside} again");
        fs::write(&note, &outside).unwrap();
        fs::write(&path, "Their template again").unwrap();
        for template in [false, true] {
            let revision = sessions.editor_draft(template).unwrap().revision();
            sessions.draft_act(template, revision, DraftAct::Reload);
            let draft = sessions.editor_draft(template).unwrap();
            assert!(
                draft.state.is_conflict(),
                "a new version needs a new choice"
            );
            sessions.draft_act(template, revision, DraftAct::Reload);
            assert!(sessions.editor_draft(template).unwrap().state.is_conflict());
        }
        typed(sessions.draft.as_mut().unwrap(), " at dusk");
        typed(sessions.template_draft.as_mut().unwrap(), " for travel");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        drafts.restart();

        let (mut sessions, book) = opened(&a);
        sessions.recover(&mut drafts);
        let settle = |draft: &mut Option<Draft>, words: &str| {
            let draft = draft.as_mut().unwrap();
            assert!(draft.state.is_conflict() && draft.body.as_str() == words);
            draft.reload().unwrap();
        };
        sessions.keep_editing(CloseWork::Note);
        assert!(!sessions.gv_form_open());
        settle(&mut sessions.draft, "At the inn at dusk");
        sessions.keep_editing(CloseWork::Template);
        settle(&mut sessions.template_draft, "My template for travel");
        assert!(sessions.save_for_close(false, &book));
        assert_eq!(sessions.form.as_ref().unwrap().title, "New session");
        assert_eq!(sessions.gv_new_template_name(), None);
        assert_eq!(fs::read_to_string(note).unwrap(), outside);
        assert_eq!(fs::read_to_string(path).unwrap(), "Their template again");
        sessions.recover(&mut drafts);
        for key in [draft_key::SESSION_NOTE, draft_key::TEMPLATE_BODY] {
            assert!(!drafts.is_open(key));
        }
    }

    #[test]
    fn recovered_session_work_keeps_its_owner_and_the_details_it_opened_with() {
        let (_dirs, [a, b]) = two_campaigns();
        let ctx = StateContext::new();
        let (mut sessions, mut book) = opened(&a);
        let first = sessions.gv_selected_note().unwrap().clone();
        let second = note_in(&sessions.folder.clone().unwrap(), 2, "Second", "");
        let scene = |sessions: &mut Sessions, id: Uuid, words: &str| {
            sessions.scene_drafts.open(id);
            sessions.scene_drafts.set_words(words.to_owned());
        };
        let line = |sessions: &Sessions| {
            let line = sessions.scene_drafts.line();
            line.map(|(id, words)| (id, words.to_owned()))
        };
        let restart = |drafts: &mut splat_content::recovery::Drafts, campaign: &Campaign| {
            drafts.restart();
            let mut sessions = opened(campaign).0;
            sessions.recover(drafts);
            sessions
        };
        let protected = |sessions: &mut Sessions, words: &str, path: &str| {
            let drafts = sessions.draft_uses(&a.path, &Book::default());
            assert!(
                drafts
                    .iter()
                    .any(|d| d.path == path && d.words.contains(words)),
                "World rename missed {words:?} in {path:?}"
            );
        };
        scene(&mut sessions, first.id, "Meet the guide");
        sessions.refresh();
        assert_eq!(sessions.opens_with(), Some(second.id));
        let mut copy = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut copy);
        let folder = first.path.parent().unwrap();
        let away = folder.with_file_name("Away");
        let before = fs::read(&first.path).unwrap();
        for choose_other in [false, true] {
            fs::rename(folder, &away).unwrap();
            let mut offline = restart(&mut copy, &a);
            assert!(offline.folder_missing());
            assert_eq!(offline.lost_scene(first.id), Some("Meet the guide"));
            offline.recover(&mut copy);
            if choose_other {
                offline.open(second.id);
            }
            fs::rename(&away, folder).unwrap();
            offline.check_files();
            offline.poll(&ctx, Some(&a), &mut Book::default());
            offline.recover(&mut copy);
            if choose_other {
                assert_eq!(offline.gv_selected(), Some(second.id));
                assert!(offline.scene_field().is_none());
                offline.open(first.id);
            }
            assert_eq!(
                offline.gv_selected(),
                Some(first.id),
                "resume the active Scene"
            );
            if !choose_other {
                assert!(offline.agenda, "open Events for the recovered Scene");
            }
            assert_eq!(offline.scene_field(), Some((first.id, "Meet the guide")));
            assert_eq!(fs::read(&first.path).unwrap(), before);
        }
        sessions.open(second.id);
        scene(&mut sessions, second.id, "Cross the pass");
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Date, "2026-");
        sessions.open(first.id);
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "Third");
        protected(
            &mut sessions,
            "Cross the pass",
            "Sessions/Session 2 - Second.md",
        );
        protected(&mut sessions, "2026-", "Sessions/Session 2 - Second.md");
        protected(&mut sessions, "Third", "");
        sessions.open(second.id);
        sessions.gv_edit_details();
        assert_eq!(sessions.form.as_ref().unwrap().date, "2026-");
        protected(
            &mut sessions,
            "Meet the guide",
            "Sessions/Session 1 - One.md",
        );
        protected(&mut sessions, "Third", "");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        let mut outside = Draft::open(&second.path, second.id).unwrap();
        let act = outside.change_details(&second, "Elsewhere", &second.date, 2, (&*a.name).into());
        act.unwrap();
        let outside = fs::read(&second.path).unwrap();
        let mut sessions = restart(&mut drafts, &b);
        assert!(!sessions.has_unsent_forms(), "the drafts are campaign A's");
        sessions.poll(&ctx, Some(&a), &mut book);
        sessions.recover(&mut drafts);
        assert_eq!(line(&sessions), Some((second.id, "Cross the pass".into())));
        assert_eq!(sessions.form.as_ref().unwrap().date, "2026-");
        sessions.gv_form_set(FormField::Date, "2026-12-12");
        sessions.gv_form_create(&book, None);
        assert!(sessions.form.as_ref().unwrap().error.is_some());
        assert!(fs::read(&second.path).unwrap() == outside);
        sessions.gv_form_cancel();
        sessions.select(Some(first.id));
        assert_eq!(line(&sessions), Some((first.id, "Meet the guide".into())));
        sessions.scene_drafts.set_words(String::new());
        sessions.recover(&mut drafts);

        // Even the first scan after a restart can find the folder offline.
        let folder = second.path.parent().unwrap();
        let away = folder.with_file_name("Away");
        fs::rename(folder, &away).unwrap();
        let mut offline = restart(&mut drafts, &a);
        assert!(offline.folder_missing());
        assert_eq!(offline.lost_scene(second.id), Some("Cross the pass"));
        assert!(
            offline
                .drop_lost_scene(second.id, "Cross the pass")
                .is_none()
        );
        fs::rename(&away, folder).unwrap();

        // The second session's file is away: its scene waits and blocks nothing.
        fs::remove_file(&second.path).unwrap();
        let mut sessions = restart(&mut drafts, &a);
        assert!(!sessions.has_unsent_forms());
        protected(&mut sessions, "Cross the pass", "");
        sessions.gv_open_form();
        assert_eq!(sessions.form.as_ref().unwrap().title, "Third");
        sessions.gv_form_cancel();
        let removed = sessions
            .drop_lost_scene(second.id, "Cross the pass")
            .unwrap();
        assert!(sessions.put_scene_back(removed.clone()));
        fs::write(&second.path, outside).unwrap();
        sessions.refresh();
        sessions.select(Some(second.id));
        assert_eq!(line(&sessions), Some((second.id, "Cross the pass".into())));
        // A stale review cannot discard the scene once the file returns. New words win over Undo.
        assert!(
            sessions
                .drop_lost_scene(second.id, "Cross the pass")
                .is_none()
        );
        scene(&mut sessions, second.id, "Return by boat");
        assert!(!sessions.put_scene_back(removed));
        assert_eq!(line(&sessions), Some((second.id, "Return by boat".into())));
        sessions.scene_drafts.set_words(String::new());

        // The details follow a file that moved while Splat was closed.
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Title, "After the move");
        sessions.open(first.id);
        sessions.recover(&mut drafts);
        let moved = second.path.with_file_name("Moved.md");
        fs::rename(&second.path, &moved).unwrap();
        let mut sessions = restart(&mut drafts, &a);
        protected(&mut sessions, "After the move", "Sessions/Moved.md");
        sessions.open(second.id);
        sessions.gv_edit_details();
        let before = fs::read_to_string(&moved).unwrap();
        sessions.gv_form_create(&book, None);
        assert!(!sessions.gv_editing_details());
        let after = fs::read_to_string(&moved).unwrap();
        assert!(after.contains("After the move"));
        // Undo gives the exact file back. A title that the DM changed since stays, with a reason.
        let label = "Undo rename Session 2: After the move";
        let by_hand = after.replace("After the move", "By hand");
        fs::write(&moved, &by_hand).unwrap();
        assert!(undo(&mut sessions, label).is_some());
        assert_eq!(fs::read_to_string(&moved).unwrap(), by_hand);
        fs::write(&moved, after).unwrap();
        assert_eq!(undo(&mut sessions, label), None);
        assert_eq!(fs::read_to_string(&moved).unwrap(), before);

        // A different session's parked scene is independent of this title.
        scene(&mut sessions, first.id, "Follow the ferryman");
        sessions.scene_drafts.park();
        fs::write(&moved, &by_hand).unwrap();
        let redo = sessions.acts.next(true).unwrap();
        assert!(design::acts::undo(&mut sessions, |s| &mut s.acts, redo.id).is_some());
        assert_eq!(fs::read_to_string(&moved).unwrap(), by_hand);
        sessions.acts.take_refusal().unwrap();
        let (id, _, copy, _) = sessions.acts.copies().next().expect("the saved title");
        assert_eq!((id, &**copy), (redo.id, "After the move"));
        sessions.scene_drafts.open(first.id);
        assert_eq!(
            line(&sessions),
            Some((first.id, "Follow the ferryman".into()))
        );
        sessions.scene_drafts.park();
        fs::write(&moved, &before).unwrap();
        sessions.refresh();

        // Save again gives the note a new id. A waiting scene goes with it only when the old
        // session is nowhere in the folder.
        for renamed in [true, false] {
            let before = sessions.gv_selected_note().unwrap().clone();
            scene(&mut sessions, before.id, "Find the ford");
            sessions.scene_drafts.park();
            match renamed {
                true => fs::rename(&before.path, before.path.with_file_name("Here.md")).unwrap(),
                false => fs::remove_file(&before.path).unwrap(),
            }
            let draft = sessions.draft.as_mut().unwrap();
            typed(draft, "New words.\n");
            draft.save();
            draft.save_again();
            sessions.poll(&ctx, Some(&a), &mut book);
            let replacement = sessions.selected.unwrap();
            assert_ne!(before.id, replacement);
            sessions.scene_drafts.open(replacement);
            assert_eq!(line(&sessions).is_none(), renamed);
            if renamed {
                sessions.select(Some(before.id));
                sessions.scene_drafts.open(before.id);
            }
            let owner = sessions.selected.unwrap();
            assert_eq!(line(&sessions), Some((owner, "Find the ford".into())));
        }
    }

    #[test]
    fn restoring_details_waits_for_the_other_notes_first_save() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, _) = opened(&campaign);
        let first = sessions.gv_selected_note().unwrap().clone();
        let other = note_in(sessions.note_folder().unwrap(), 2, "Mill", "");
        sessions.refresh();
        sessions.gv_edit_details();
        sessions.gv_form_set(FormField::Title, "The ford");
        sessions.gv_form_cancel();
        let undo_title = "Undo discard of details for Session 1: One";
        sessions.open(other.id);
        let outside = format!("{}By hand.\n", fs::read_to_string(&other.path).unwrap());
        typed(sessions.draft.as_mut().unwrap(), "At the mill.");
        fs::write(&other.path, &outside).unwrap();
        assert!(undo(&mut sessions, undo_title).is_some());
        assert_eq!(sessions.gv_selected(), Some(other.id));
        assert!(sessions.form.is_none());
        let draft = sessions.draft.as_ref().unwrap();
        assert!(draft.body.ends_with("At the mill."));
        assert_eq!(draft.disk(), Some(outside.as_str()));
        sessions.draft_act(false, draft.revision(), DraftAct::Reload);
        assert_eq!(undo(&mut sessions, undo_title), None);
        assert_eq!(sessions.gv_selected(), Some(first.id));
        assert_eq!(sessions.form.as_ref().unwrap().title, "The ford");
        assert_eq!(fs::read_to_string(other.path).unwrap(), outside);
    }

    #[test]
    fn the_new_session_form_reads_its_template_at_the_press_and_keeps_to_its_campaign() {
        let (_dirs, [a, b]) = two_campaigns();
        let templates = |campaign: &Campaign| {
            let folder = super::super::open_folder(campaign).unwrap();
            folder.join(super::super::TEMPLATES)
        };
        let mine = templates(&a).join("Mine.md");
        let ctx = StateContext::new();
        let (mut sessions, mut book) = opened(&a);
        let open = |sessions: &mut Sessions, title: &str| {
            sessions.gv_open_form();
            sessions.gv_form_set(FormField::Template, "Mine");
            sessions.gv_form_set(FormField::Title, title);
        };
        open(&mut sessions, "Unsent");
        let mut drafts = splat_content::recovery::Drafts::new(Some(a.id));
        sessions.recover(&mut drafts);
        drafts.restart();
        let (mut sessions, _) = opened(&a);
        sessions.recover(&mut drafts);
        assert_eq!(sessions.form.as_ref().unwrap().title, "Unsent");
        assert_eq!(sessions.notes.len(), 1, "a recovered form makes no session");
        let folder = sessions.folder.clone();
        sessions.set_folder_text("Other");
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert_eq!(sessions.folder, folder, "the folder waits for the form");
        sessions.discard_folder();
        fs::write(&mine, "Changed outside").unwrap();
        sessions.gv_form_set(FormField::Number, " 2 ");
        let index = crate::lookup::ContentIndex::load(&[], Some(&a)).unwrap();
        let file = sessions.form_ready(Some(&index)).unwrap().unwrap();
        assert_eq!(file, "Session 2 - Unsent.md");
        // Mine has no number. It could be a World type until the campaign finishes opening.
        sessions.gv_form_create(&book, None);
        assert!(
            !folder.as_ref().unwrap().join(&file).exists(),
            "wait for the campaign’s World types before writing"
        );
        assert_eq!(sessions.form.as_ref().unwrap().title, "Unsent");
        let manifest = folder.as_ref().unwrap().join("Campaign.md");
        fs::copy(b.path.join("Campaign.md"), &manifest).unwrap();
        sessions.gv_form_create(&book, Some(&index));
        assert!(
            !folder.as_ref().unwrap().join(&file).exists(),
            "foreign folder"
        );
        assert_eq!(sessions.form.as_ref().unwrap().title, "Unsent");
        fs::remove_file(&manifest).unwrap();
        sessions.gv_form_create(&book, Some(&index));
        sessions.recover(&mut drafts);
        assert!(sessions.form.is_none() && drafts.is_empty());
        let mut made = sessions.notes.iter().filter(|note| note.title == "Unsent");
        let made = fs::read_to_string(&made.next().unwrap().path).unwrap();
        assert!(made.contains("Changed outside"), "{made}");
        // The next form starts at the last template. That template is gone at the press.
        open(&mut sessions, "Second");
        fs::remove_file(&mine).unwrap();
        sessions.gv_form_create(&book, Some(&index));
        assert_eq!(sessions.notes.len(), 2);
        assert_eq!(sessions.form.as_ref().unwrap().title, "Second");
        // The other campaign has a template of that name. Its form starts at the standard one.
        fs::create_dir_all(templates(&b)).unwrap();
        fs::write(templates(&b).join("Mine.md"), "B's own").unwrap();
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(sessions.form.is_none(), "a switch ends the form");
        sessions.gv_open_form();
        let standard = super::super::BUILT_IN_TEMPLATES[0].0;
        assert_eq!(sessions.form.as_ref().unwrap().template, standard);
        assert!(sessions.form_ready(None).unwrap().is_some(), "built-in");
    }

    #[test]
    fn a_repaired_campaign_restores_the_session_folder_and_keeps_a_typed_choice() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let folder = super::super::move_storage(&campaign, "Evenings").unwrap();
        let note = crate::sessions::list_notes(&folder).pop().unwrap();
        let recording = new_recording_path(&folder, note.id);
        fs::create_dir_all(recording.parent().unwrap()).unwrap();
        let audio = crate::recording::wav_bytes(&[100]);
        fs::write(&recording, &audio).unwrap();
        let file = campaign.path.join("Campaign.md");
        let valid = fs::read(&file).unwrap();
        fs::write(&file, "---\nsplat_id: [\n---\n").unwrap();
        let (mut sessions, mut book) = opened(&campaign);
        let check = |sessions: &mut Sessions, book: &mut Book| {
            sessions.check_files();
            sessions.poll(&StateContext::new(), Some(&campaign), book);
        };
        sessions.set_folder_text("Other evenings");
        check(&mut sessions, &mut book);
        assert!(sessions.folder_fault().unwrap().contains("Campaign.md"));
        assert!(sessions.notes.is_empty() && sessions.note_folder().is_none());
        assert_eq!(sessions.typed_folder(), "Other evenings");
        fs::write(&file, &valid).unwrap();
        check(&mut sessions, &mut book);
        assert_eq!(sessions.folder_fault(), None);
        assert_eq!(sessions.note_folder(), Some(folder.as_path()));
        assert_eq!(book.path().and_then(Path::parent), Some(folder.as_path()));
        assert_eq!(sessions.saved_folder(), "Evenings");
        assert_eq!(sessions.typed_folder(), "Other evenings");
        assert!(sessions.folder_unsaved());
        assert_eq!(sessions.gv_selected_note(), Some(&note));
        assert!(sessions.listed_template("Mine").is_some());
        assert_eq!(sessions.recordings.len(), 1);
        assert_eq!(sessions.recordings[0].path, recording);
        assert_eq!(fs::read(recording).unwrap(), audio);
        assert_eq!(fs::read(file).unwrap(), valid);
        assert!(!campaign.path.join("Other evenings").exists());
    }

    #[test]
    fn a_repaired_campaign_can_start_with_no_session_folder_setting() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(1), "North", dir.path());
        let file = dir.path().join("Campaign.md");
        let default = dir.path().join("Sessions");
        let evenings = dir.path().join("Evenings");
        fs::create_dir(&evenings).unwrap();
        let note = note_in(&evenings, 1, "Harbour", "");
        let document = super::super::CampaignDocument::new(&campaign).unwrap();
        let valid = document.text + "\nA storm is coming.\n";
        let selected = |name: &str| {
            valid.replacen("---\n", &format!("---\nsplat_session_folder: {name}\n"), 1)
        };
        let damaged = "---\nsplat_id: [\n---\n";
        let check = |sessions: &mut Sessions, book: &mut Book| {
            sessions.check_files();
            sessions.poll(&StateContext::new(), Some(&campaign), book);
        };
        // Even a folder named Sessions can be an explicit, offline choice.
        fs::write(&file, damaged).unwrap();
        let (mut sessions, mut book) = opened(&campaign);
        fs::write(&file, selected("Away")).unwrap();
        check(&mut sessions, &mut book);
        assert!(sessions.folder_missing() && !dir.path().join("Away").exists());
        assert_eq!(sessions.saved_folder(), "Away");
        assert_eq!(sessions.typed_folder(), "Away");
        assert!(!sessions.folder_unsaved());
        sessions.set_folder_text("Unsent");
        fs::write(&file, selected("Sessions")).unwrap();
        check(&mut sessions, &mut book);
        assert!(sessions.folder_missing() && !default.exists());
        assert_eq!(sessions.saved_folder(), "Sessions");
        assert_eq!(sessions.typed_folder(), "Unsent");
        fs::write(&file, &valid).unwrap();
        check(&mut sessions, &mut book);
        assert!(default.is_dir(), "the implicit folder is ready for notes");
        assert_eq!(sessions.note_folder(), Some(default.as_path()));
        assert_eq!(sessions.folder_fault(), None);
        assert_eq!(sessions.saved_folder(), "Sessions");
        assert_eq!(sessions.typed_folder(), "Unsent");
        assert!(sessions.folder_unsaved() && !dir.path().join("Unsent").exists());
        assert_eq!(fs::read_to_string(&file).unwrap(), valid);

        // The default folder exists, but the setting cannot be saved on first open.
        use std::os::unix::fs::PermissionsExt;
        let here = note_in(&default, 2, "Cove", "");
        let mode = dir.path().metadata().unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let (mut blocked, mut timeline) = opened(&campaign);
        fs::set_permissions(dir.path(), mode).unwrap();
        assert!(matches!(
            blocked.folder_error,
            Some(FolderFault::NotSaved(_))
        ));
        assert_eq!(
            blocked.folder_read_warning(),
            Some("Session folder not saved")
        );
        assert_eq!(blocked.folder_word(), Some("Session folder not saved"));
        check(&mut blocked, &mut timeline);
        assert_eq!(blocked.gv_selected_note(), Some(&here));
        assert_eq!(blocked.folder_read_warning(), None);
        assert_eq!(blocked.folder_word(), None);
        assert_eq!(fs::read_to_string(&file).unwrap(), valid);

        // A later failure to remember paths does not invalidate the notes just read.
        let second = note_in(&default, 3, "Cliffs", "");
        let mode = default.metadata().unwrap().permissions();
        fs::set_permissions(&default, fs::Permissions::from_mode(0o555)).unwrap();
        blocked.refresh();
        fs::set_permissions(&default, mode).unwrap();
        assert!(matches!(
            blocked.folder_error,
            Some(FolderFault::NotSaved(_))
        ));
        assert_eq!(blocked.folder_read_warning(), None);
        assert_eq!(blocked.folder_word(), None);
        assert_eq!(blocked.gv_note_of(second.id), Some(&second));
        assert_eq!(blocked.gv_selected_note(), Some(&here));

        // A file at the default path stops setup. The next check can still follow
        // a correction to the setting, or retry after the file moves away.
        if default.is_dir() {
            fs::rename(&default, dir.path().join("Earlier")).unwrap();
        }
        fs::write(&default, "Handwritten").unwrap();
        for first in [damaged, &valid] {
            fs::write(&file, first).unwrap();
            let (mut sessions, mut book) = opened(&campaign);
            fs::write(&file, &valid).unwrap();
            check(&mut sessions, &mut book);
            assert!(sessions.folder_missing() && sessions.note_folder().is_none());
            assert!(
                sessions
                    .folder_fault()
                    .is_some_and(|why| why.contains("Sessions"))
            );
            assert_eq!(fs::read_to_string(&default).unwrap(), "Handwritten");
            assert_eq!(fs::read_to_string(&file).unwrap(), valid);
            if first == damaged {
                fs::write(&file, selected("Evenings")).unwrap();
                check(&mut sessions, &mut book);
                assert_eq!(sessions.note_folder(), Some(evenings.as_path()));
                assert_eq!(sessions.gv_selected_note(), Some(&note));
                assert_eq!(sessions.typed_folder(), "Evenings");
                assert_eq!(fs::read_to_string(&default).unwrap(), "Handwritten");
            } else {
                fs::remove_file(&default).unwrap();
                check(&mut sessions, &mut book);
                assert_eq!(sessions.note_folder(), Some(default.as_path()));
                assert_eq!(sessions.folder_fault(), None);
                assert_eq!(fs::read_to_string(&file).unwrap(), valid);
            }
        }
    }

    #[test]
    fn saving_a_session_folder_keeps_an_outside_choice_and_the_typed_path() {
        for act in [FolderAct::Save, FolderAct::WithoutMoving] {
            let (_dirs, [campaign, _]) = two_campaigns();
            let old = crate::sessions::folder(&campaign).unwrap();
            if act == FolderAct::Save {
                fs::remove_dir_all(&old).unwrap();
                fs::create_dir(&old).unwrap();
            }
            let (mut sessions, book) = opened(&campaign);
            sessions.set_folder_text(" Nights ");
            assert_eq!(sessions.folder_question().is_none(), act == FolderAct::Save);
            crate::sessions::save_folder(&campaign, "Archive").unwrap();
            let file = campaign.path.join("Campaign.md");
            let outside = fs::read(&file).unwrap();
            sessions.folder_act(&book, act);
            assert_eq!(fs::read(&file).unwrap(), outside, "{act:?}");
            assert!(!campaign.path.join("Nights").exists());
            assert_eq!(sessions.typed_folder(), " Nights ");
            assert!(sessions.folder_unsaved());
            assert!(
                sessions
                    .folder_problem()
                    .is_some_and(|why| { why.contains("Campaign.md") && why.contains("Archive") })
            );
            assert_eq!(sessions.note_folder(), Some(old.as_path()));
            let archive = campaign.path.join("Archive");
            fs::remove_dir(&archive).unwrap();
            sessions.folder_act(&book, FolderAct::Review);
            assert!(sessions.folder_changed_outside(), "Review can retry");
            assert!(sessions.folder_question().is_none());
            assert_eq!(sessions.note_folder(), Some(old.as_path()));
            fs::create_dir(&archive).unwrap();
            sessions.folder_act(&book, FolderAct::Review);
            assert_eq!(sessions.note_folder(), Some(archive.as_path()));
            assert_eq!(sessions.typed_folder(), " Nights ");
            assert_eq!(fs::read(&file).unwrap(), outside);
            assert!(!sessions.folder_changed_outside());
        }
    }

    #[test]
    fn move_only_the_session_files_in_the_question() {
        let (_dirs, [_, campaign]) = two_campaigns();
        let (mut sessions, book) = opened(&campaign);
        let old = sessions.folder.clone().unwrap();
        let original = sessions.notes[0].path.clone();
        let target = campaign.path.join("Nights");
        sessions.set_folder_text("Nights");
        assert!(
            sessions
                .folder_question()
                .unwrap()
                .contains("keeps 1 file.")
        );
        let archive = crate::sessions::save_folder(&campaign, "Archive").unwrap();
        let first = note_in(&archive, 2, "Mill", "");
        let second = note_in(&archive, 3, "Ford", "");
        sessions.folder_act(&book, FolderAct::Move);
        assert!(first.path.exists() && second.path.exists() && original.exists());
        assert!(!target.exists() && !says(&sessions, "Moved 1 file"));
        assert_eq!(crate::sessions::folder(&campaign).unwrap(), archive);
        assert!(
            sessions
                .folder_problem()
                .is_some_and(|why| why.contains("Archive"))
        );

        // Another session replaces the reviewed one. The folder and count are unchanged.
        crate::sessions::save_folder(&campaign, "Sessions").unwrap();
        let (mut sessions, book) = opened(&campaign);
        sessions.set_folder_text("Nights");
        assert!(
            sessions
                .folder_question()
                .unwrap()
                .contains("keeps 1 file.")
        );
        fs::remove_file(&original).unwrap();
        let newer = note_in(&old, 4, "Gate", "");
        sessions.folder_act(&book, FolderAct::Move);
        assert!(newer.path.exists() && !target.exists());
        assert!(
            sessions
                .folder_problem()
                .is_some_and(|why| why.contains("choose again"))
        );
        assert_eq!(crate::sessions::folder(&campaign).unwrap(), old);

        // Replacing the contents at the same path also ends the choice.
        sessions.folder_question().unwrap();
        let text = fs::read_to_string(&newer.path).unwrap();
        fs::write(&newer.path, format!("{text}\nAn outside edit.")).unwrap();
        sessions.refresh();
        sessions.folder_act(&book, FolderAct::Move);
        assert!(newer.path.exists() && !target.exists());
        assert!(
            sessions
                .folder_problem()
                .is_some_and(|why| why.contains("choose again"))
        );

        // A failed move belongs to the set that was reviewed. A scan of a new set
        // must say so even when the count is unchanged.
        sessions.folder_question().unwrap();
        fs::create_dir(&target).unwrap();
        let obstacle = target.join(newer.path.file_name().unwrap());
        fs::write(&obstacle, "Keep this.").unwrap();
        sessions.folder_act(&book, FolderAct::Move);
        let refused = sessions.folder_problem().unwrap();
        assert!(refused.contains("already exists"), "{refused}");
        sessions.refresh();
        sessions.folder_question().unwrap();
        assert_eq!(sessions.folder_problem().as_deref(), Some(refused.as_str()));
        assert_eq!(fs::read_to_string(&obstacle).unwrap(), "Keep this.");
        fs::remove_file(&obstacle).unwrap();
        fs::remove_file(&newer.path).unwrap();
        let newer = note_in(&old, 5, "Harbour", "");
        sessions.refresh();
        assert!(
            sessions
                .folder_question()
                .unwrap()
                .contains("keeps 1 file.")
        );
        let why = sessions.folder_problem().unwrap();
        assert!(
            why.contains("choose again") && !why.contains("already exists"),
            "{why}"
        );

        // Typing another destination also ends that choice.
        sessions.folder_question().unwrap();
        sessions.set_folder_text("Later");
        sessions.folder_act(&book, FolderAct::Move);
        assert!(newer.path.exists() && !campaign.path.join("Later").exists());
        assert!(sessions.folder_question().unwrap().contains("Later"));
        let file = campaign.path.join("Campaign.md");
        let outside = format!("{}\nMy other change.\n", fs::read_to_string(&file).unwrap());
        fs::write(&file, outside).unwrap();
        sessions.folder_act(&book, FolderAct::Move);
        assert!(says(&sessions, "Moved 1 file to Later."));
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("My other change.")
        );
        assert!(!newer.path.exists() && first.path.exists() && second.path.exists());

        // The destination goes offline after Beacon and Harbour arrive.
        // Island cannot move, and neither earlier note can be put back.
        use splat_campaign::changes::{Concern, Seen};
        let later = campaign.path.join("Later");
        let harbour = later.join(newer.path.file_name().unwrap());
        let words = fs::read(&harbour).unwrap();
        let beacon = note_in(&later, 4, "Beacon", "").path;
        let last = note_in(&later, 6, "Island", "");
        sessions.refresh();
        sessions.set_folder_text("Nights");
        let check_files = |sessions: &mut Sessions, expected: &str| {
            let question = sessions.folder_question().unwrap();
            assert!(question.contains(expected), "{question}");
        };
        check_files(&mut sessions, "keeps 3 files.");
        let index = later.join(splat_campaign::file_batch::owned::NOTE_PATHS);
        assert!(index.is_file());
        let disconnect: Concern = |change| {
            let folder = change.path.parent().unwrap();
            fs::rename(folder, folder.with_file_name("Offline")).unwrap();
            fs::write(folder, "Unavailable").unwrap();
            true
        };
        let arrival = target.join(harbour.file_name().unwrap());
        let watch = Seen::begin([(arrival.as_path(), disconnect)]);
        sessions.folder_act(&book, FolderAct::Move);
        assert!(!watch.holds());
        drop(watch);
        let stranded = campaign
            .path
            .join("Offline")
            .join(harbour.file_name().unwrap());
        assert_eq!(fs::read(&stranded).unwrap(), words);
        assert!(!harbour.exists() && last.path.exists());
        let why = sessions.folder_problem().unwrap();
        assert!(
            why.contains("Harbour") && why.contains("Beacon") && why.contains("Move it back"),
            "{why}"
        );
        // The click draws the question before the next scan rebuilds the index.
        check_files(&mut sessions, "keeps 1 file.");
        assert!(!index.exists());
        sessions.refresh();
        assert!(index.is_file());
        check_files(&mut sessions, "keeps 1 file.");
        assert_eq!(sessions.folder_problem().as_deref(), Some(why.as_str()));

        fs::rename(&stranded, &harbour).unwrap();
        sessions.refresh();
        check_files(&mut sessions, "keeps 2 files.");
        assert!(sessions.folder_problem().unwrap().contains("choose again"));
        let changed = sessions.folder_problem().unwrap();
        assert!(
            changed.starts_with(&why),
            "Beacon is still missing: {changed}"
        );
        let offline = campaign.path.join("Offline");
        fs::rename(offline.join(beacon.file_name().unwrap()), &beacon).unwrap();
        sessions.refresh();
        check_files(&mut sessions, "keeps 3 files.");
        assert_eq!(sessions.folder_problem().as_deref(), Some(changed.as_str()));
        sessions.set_folder_text("Harbour nights");
        assert!(sessions.folder_problem().is_none());
    }

    #[test]
    fn discarding_a_folder_edit_switches_sessions_and_timeline_together() {
        let (_dirs, [campaign, _]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let old = sessions.folder.clone().unwrap();
        let previous = sessions.gv_selected();
        sessions.set_folder_text("../invalid");
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "Unsent");
        let archive = crate::sessions::save_folder(&campaign, "Archive").unwrap();
        let note = note_in(&archive, 2, "Mill", "");
        let file = campaign.path.join("Campaign.md");
        let outside = fs::read(&file).unwrap();
        let discard = |sessions: &mut Sessions, book: &mut Book| {
            sessions.discard_folder();
            sessions.poll(&StateContext::new(), Some(&campaign), book);
        };
        discard(&mut sessions, &mut book);
        assert_eq!(sessions.typed_folder(), "../invalid");
        assert_eq!(sessions.saved_folder(), "Sessions");
        assert_eq!(sessions.gv_selected(), previous);
        assert_eq!(book.path().and_then(Path::parent), Some(old.as_path()));
        assert_eq!(sessions.form.as_ref().unwrap().title, "Unsent");
        assert!(sessions.folder_problem().is_some_and(|why| {
            why.contains("Sessions") && why.contains("Archive") && why.contains("form")
        }));
        sessions.gv_form_cancel();
        // Sync can deliver the setting before the folder, or leave the campaign
        // unreadable. Neither fault needs a pending edit to the folder field.
        let away = campaign.path.join("Away");
        fs::rename(&archive, &away).unwrap();
        sessions.folder_act(&book, FolderAct::Save);
        assert!(sessions.folder_changed_outside());
        sessions.folder_act(&book, FolderAct::Review);
        assert_eq!(sessions.typed_folder(), "../invalid");
        assert!(sessions.folder_unsaved());
        for reason in ["Archive", "Campaign.md"] {
            if reason == "Campaign.md" {
                fs::write(&file, "---\nsplat_id: [\n---\n").unwrap();
            }
            let before = fs::read(&file).unwrap();
            sessions.set_folder_text("Nights");
            discard(&mut sessions, &mut book);
            assert_eq!(sessions.typed_folder(), "Sessions");
            assert!(!sessions.folder_unsaved());
            assert!(!sessions.folder_save(&book, None).failed);
            assert!(sessions.folder_question().is_none());
            let why = sessions.folder_problem().unwrap();
            assert!(
                why.contains("Still using Sessions") && why.contains(reason),
                "{why}"
            );
            assert_eq!(sessions.note_folder(), Some(old.as_path()));
            assert_eq!(sessions.gv_selected(), previous);
            assert_eq!(book.path().and_then(Path::parent), Some(old.as_path()));
            assert_eq!(fs::read(&file).unwrap(), before);
            assert!(!archive.exists());
        }
        fs::write(&file, &outside).unwrap();
        fs::rename(&away, &archive).unwrap();
        sessions.set_folder_text("../invalid");
        discard(&mut sessions, &mut book);
        assert_eq!(sessions.typed_folder(), "Archive");
        assert_eq!(sessions.saved_folder(), "Archive");
        assert_eq!(sessions.note_folder(), Some(archive.as_path()));
        assert_eq!(sessions.gv_selected_note(), Some(&note));
        assert_eq!(book.path().and_then(Path::parent), Some(archive.as_path()));
        assert!(!sessions.folder_unsaved());
        assert_eq!(fs::read(file).unwrap(), outside);
    }

    #[test]
    fn reconnecting_an_offline_folder_follows_the_details_owner() {
        for same in [true, false] {
            let (_dirs, [campaign, _]) = two_campaigns();
            let (mut sessions, book) = opened(&campaign);
            let folder = sessions.note_folder().unwrap().to_owned();
            let first = sessions.gv_selected_note().unwrap().clone();
            let other = note_in(&folder, 2, "Mill", "");
            sessions.gv_open_form();
            sessions.gv_form_set(FormField::Title, "Unsent");
            sessions.open(first.id);
            sessions.gv_edit_date();
            sessions.gv_form_set(FormField::Date, "2026-02-");
            let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
            sessions.recover(&mut drafts);
            let moved = campaign.path.join("Moved");
            fs::rename(&folder, &moved).unwrap();
            if !same {
                fs::remove_file(moved.join(first.path.file_name().unwrap())).unwrap();
            }
            let other = moved.join(other.path.file_name().unwrap());
            let before = fs::read(&other).unwrap();
            if !same {
                drafts.restart();
                sessions = opened(&campaign).0;
                sessions.recover(&mut drafts);
            } else {
                sessions.refresh();
            }
            assert_eq!(sessions.form.as_ref().unwrap().date, "2026-02-");
            sessions.set_folder_text("Moved");
            sessions.folder_act(&book, FolderAct::Save);
            assert_eq!(sessions.note_folder(), Some(moved.as_path()));
            assert_eq!(sessions.held_new().unwrap().title, "Unsent");
            assert_eq!(sessions.gv_editing_details(), same);
            sessions.keep_editing(CloseWork::Form(Some(first.id)));
            assert_eq!(sessions.form.as_ref().unwrap().date, "2026-02-");
            if !same {
                sessions.gv_form_cancel();
                assert!(sessions.form.is_none());
                let discard = "Undo discard of details for Session 1: One";
                assert_eq!(undo(&mut sessions, discard), None);
                let restored = sessions.form.as_ref().unwrap();
                assert_eq!(restored.owner(), Some(first.id));
                assert_eq!(restored.date, "2026-02-");
                assert_eq!(sessions.held_new().unwrap().title, "Unsent");
            }
            sessions.gv_form_set(FormField::Date, "2026-02-01");
            sessions.gv_form_create(&book, None);
            assert_eq!(sessions.form.is_none(), same);
            assert_eq!(fs::read(other).unwrap(), before);
            assert!(!folder.exists());
        }
    }

    #[test]
    fn only_a_missing_session_folder_can_switch_without_a_listing() {
        let (_dirs, [_, campaign]) = two_campaigns();
        let (mut sessions, mut book) = opened(&campaign);
        let old = sessions.folder.clone().unwrap();
        let moved = campaign.path.join("Moved");
        let id = sessions.gv_selected().unwrap();
        sessions.set_folder_text("Moved");
        fs::create_dir(&moved).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let permissions = old.metadata().unwrap().permissions();
            fs::set_permissions(&old, fs::Permissions::from_mode(0o300)).unwrap();
            sessions.refresh();
            let blocked = !sessions.folder_save(&book, None).can_save();
            sessions.folder_act(&book, FolderAct::Save);
            fs::set_permissions(&old, permissions).unwrap();
            assert!(blocked && sessions.folder_unsaved());
            assert_eq!(crate::sessions::folder(&campaign).unwrap(), old);
        }
        fs::remove_dir(&moved).unwrap();
        fs::rename(&old, &moved).unwrap();
        sessions.refresh();
        sessions.set_folder_text("Typo");
        sessions.folder_act(&book, FolderAct::Save);
        assert!(!campaign.path.join("Typo").exists());
        assert_eq!(
            crate::sessions::folder_setting(&campaign).unwrap(),
            "Sessions"
        );
        sessions.set_folder_text("Moved");
        assert!(sessions.folder_save(&book, None).can_save());
        sessions.folder_act(&book, FolderAct::Save);
        sessions.poll(&StateContext::new(), Some(&campaign), &mut book);
        assert_eq!(sessions.note_folder(), Some(moved.as_path()));
        assert_eq!(sessions.gv_selected(), Some(id));
        assert_eq!(book.path().and_then(Path::parent), Some(moved.as_path()));
        assert_eq!(crate::sessions::folder_setting(&campaign).unwrap(), "Moved");
        assert!(!old.exists());
    }

    #[test]
    fn a_folder_move_a_lost_folder_and_an_empty_folder() {
        let (_dirs, [a, b]) = two_campaigns();
        let ctx = StateContext::new();
        let (mut sessions, mut book) = opened(&a);
        let moved = a.path.join("Moved");
        let old = sessions.folder.clone().unwrap();
        let note = sessions.notes[0].clone();
        fs::create_dir(old.join("Archive")).unwrap();
        let link = old.join("Archive/One.md");
        std::os::unix::fs::symlink(&note.path, &link).unwrap();
        sessions.refresh();
        assert_eq!(
            sessions.notes.as_slice(),
            std::slice::from_ref(&note),
            "reading skips links"
        );
        sessions.set_folder_text("Moved");
        assert_eq!(
            sessions.folder_question().unwrap(),
            "The folder “Sessions” keeps 2 files and 1 symbolic link. If you save without moving, Splat only shows files from “Moved”. The session list skips linked files and folders. Archive/One.md is a link to another file or folder. Move it by hand first."
        );
        sessions.folder_act(&book, FolderAct::Move);
        let why = sessions
            .folder_problem()
            .expect("A linked note must stop the move");
        assert!(why.contains("Archive/One.md is a link"), "{why}");
        assert_eq!(crate::sessions::folder(&a).unwrap(), old);
        assert!(link.is_symlink() && note.path.exists() && !moved.exists());
        fs::remove_file(link).unwrap();
        sessions.refresh();
        assert!(
            sessions
                .folder_question()
                .unwrap()
                .contains("keeps 2 files.")
        );
        fs::create_dir_all(moved.join("Templates")).unwrap();
        let manifest = moved.join("Templates/Campaign.md");
        fs::copy(b.path.join("Campaign.md"), &manifest).unwrap();
        sessions.folder_act(&book, FolderAct::Move);
        assert!(
            note.path.exists(),
            "Move changed files before checking the destination"
        );
        assert_eq!(fs::read(old.join("Templates/Mine.md")).unwrap(), b"Mine");
        assert!(sessions.folder_problem().unwrap().contains("Mine.md"));
        fs::remove_file(&manifest).unwrap();
        sessions.folder_act(&book, FolderAct::Move);
        assert!(says(&sessions, "Moved 2 files to Moved."));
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
        // The system refuses to list the folder.
        let mode = |mode| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&moved, fs::Permissions::from_mode(mode)).unwrap();
        };
        let draft = sessions.draft.as_mut().unwrap();
        let file = draft.path.clone();
        let saved = fs::read(&file).unwrap();
        typed(draft, "The bridge stands.");
        mode(0o300);
        sessions.refresh();
        sessions.check_files();
        sessions.poll(&ctx, Some(&a), &mut book);
        mode(0o700);
        assert_eq!(sessions.notes.len(), 1, "the last rows stay");
        let problem = sessions.folder_problem().expect("a fault");
        assert!(problem.contains("Moved"), "{problem}");
        let draft = sessions.draft.as_ref().unwrap();
        assert!(draft.unsaved() && draft.body.ends_with("The bridge stands."));
        assert_eq!(fs::read(&file).unwrap(), saved);
        sessions.check_files();
        sessions.poll(&ctx, Some(&a), &mut book);
        assert_eq!(sessions.gv_selected(), Some(note.id));
        assert_eq!(sessions.folder_fault(), None);
        sessions.flush();
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("The bridge stands.")
        );
        // Even the same path needs a new read in a different campaign.
        assert!(sessions.listed_template("Mine").is_some());
        assert!(sessions.folder_read.note_print(&file).is_some());
        crate::sessions::save_folder(&b, moved.to_str().unwrap()).unwrap();
        mode(0o300);
        sessions.poll(&ctx, Some(&b), &mut book);
        mode(0o700);
        assert_eq!(sessions.folder.as_deref(), Some(moved.as_path()));
        assert!(sessions.folder_missing());
        assert!(sessions.gv_list().rows.is_empty());
        assert!(sessions.templates().is_empty());
        assert!(sessions.folder_read.note_print(&file).is_none());
        sessions.poll(&ctx, Some(&a), &mut book);
        // A sync brings a session while a form is open, and takes one away in play.
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "Ford");
        let synced = note_in(&moved, 9, "Mill", "").path;
        sessions.scan_folder();
        assert_eq!(sessions.notes.len(), 2, "the list has the new session");
        assert_eq!(sessions.form.as_ref().unwrap().title, "Ford");
        sessions.form = None;
        fs::remove_file(synced).unwrap();
        sessions.read_folder();
        let one = sessions.notes[0].clone();
        sessions.select(Some(one.id));
        assert!(sessions.play_shown(one.id, &book).is_ok());
        let words = fs::read(&one.path).unwrap();
        fs::remove_file(&one.path).unwrap();
        sessions.read_folder();
        assert!(matches!(sessions.gv_panel(), NotesPanel::NoCurrent));
        fs::write(&one.path, &words).unwrap();
        sessions.read_folder();
        assert!(sessions.gv_end_play());
        // Its play waits, and its file goes away. It comes back while the form of a new session
        // is open.
        assert!(sessions.play_shown(one.id, &book).is_ok());
        sessions.target(EventTarget::Latest);
        sessions.select(Some(one.id));
        fs::remove_file(&one.path).unwrap();
        sessions.read_folder();
        assert!(sessions.selected == Some(one.id) && sessions.draft.is_none());
        sessions.gv_open_form();
        fs::write(&one.path, words).unwrap();
        sessions.scan_folder();
        assert!(sessions.form.is_some() && sessions.draft.is_some());
        sessions.form = None;
        sessions.target(EventTarget::Playing(one.id));
        assert!(sessions.gv_end_play());

        fs::create_dir_all(a.path.join("Empty")).unwrap();
        sessions.set_folder_text("Empty");
        sessions.select_template("Mine");
        typed(sessions.template_draft.as_mut().unwrap(), " The river.");
        super::super::FAILING_WRITES.set(Some(28));
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        super::super::FAILING_WRITES.set(None);
        let kept = sessions.folder.as_ref() == Some(&moved);
        assert!(kept, "a template that is not saved stays with its folder");
        // The reason stays through each read of the folder, until the DM changes the field, discards
        // or presses again. The page of the sessions says only what the read found.
        let refused = |sessions: &Sessions| {
            let why = sessions.folder_problem();
            why.is_some_and(|why| why.starts_with("Not changed."))
        };
        for ends in ["the field", "discard", "a press"] {
            sessions.refresh();
            assert!(
                refused(&sessions) && sessions.folder_fault().is_none(),
                "{ends}"
            );
            assert!(sessions.folder_save(&book, None).failed, "{ends}");
            match ends {
                "the field" => sessions.set_folder_text("Other"),
                "discard" => {
                    sessions.discard_folder();
                    sessions.poll(&ctx, Some(&a), &mut book);
                }
                _ => break,
            }
            assert_eq!(sessions.folder_problem(), None, "{ends}");
            sessions.set_folder_text("Empty");
            super::super::FAILING_WRITES.set(Some(28));
            typed(sessions.template_draft.as_mut().unwrap(), " ");
            sessions.folder_act(&book, FolderAct::WithoutMoving);
            super::super::FAILING_WRITES.set(None);
        }
        sessions.flush();
        let template = moved.join(super::super::TEMPLATES).join("Mine.md");
        assert_eq!(fs::read_to_string(template).unwrap(), "Mine The river.  ");
        sessions.refresh();
        sessions.folder_question().unwrap();
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert_eq!(sessions.folder, Some(a.path.join("Empty")));
        assert_eq!(sessions.folder_problem(), None);
        assert!(sessions.notes.is_empty() && sessions.draft.is_none());
        assert!(sessions.links().is_empty());

        // One file becomes one link. The total stays the same, but the choice changes.
        let empty = a.path.join("Empty");
        let link = empty.join("One.md");
        fs::copy(&one.path, &link).unwrap();
        sessions.refresh();
        sessions.set_folder_text("Elsewhere");
        let question = sessions.folder_question();
        assert!(question.unwrap().contains("keeps 1 file."));
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&one.path, &link).unwrap();
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert!(sessions.folder_problem().unwrap().contains("choose again"));
        assert_eq!(crate::sessions::folder(&a).unwrap(), empty);
        let elsewhere = a.path.join("Elsewhere");
        assert!(!elsewhere.exists());

        // A link alone must offer the choice. Only an explicit save leaves it behind.
        assert_eq!(
            sessions.folder_question().unwrap(),
            "The folder “Empty” keeps 1 symbolic link. If you save without moving, Splat only shows files from “Elsewhere”. The session list skips linked files and folders. One.md is a link to another file or folder. Move it by hand first."
        );
        sessions.folder_act(&book, FolderAct::Save);
        assert_eq!(crate::sessions::folder(&a).unwrap(), empty);
        assert!(!elsewhere.exists());
        sessions.folder_act(&book, FolderAct::WithoutMoving);
        assert_eq!(
            crate::sessions::folder(&a).unwrap(),
            elsewhere,
            "Save without moving must leave a linked note in place"
        );
        assert!(sessions.folder_problem().is_none());
        assert!(link.is_symlink() && one.path.exists() && !elsewhere.join("One.md").exists());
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
        sessions.say_where_the_run_stays(new, &book);
        let question = |sessions: &Sessions| {
            let mut asked = sessions.acts_here().filter(|act| !act.offers.is_empty());
            let move_it = asked.next().map(|act| {
                assert!(matches!(act.attention, Some(design::Tone::Info)));
                act.offers[0].1.clone()
            });
            assert!(asked.next().is_none(), "one question");
            move_it
        };
        assert!(question(&sessions).is_some(), "the question of the fight");
        sessions.acts.say(new, "Carried over the recap.");
        sessions.follow_run_that_stays(&book);
        assert!(question(&sessions).is_some(), "another act leaves it");
        let fight = book.open_fight.take();
        sessions.follow_run_that_stays(&book);
        assert!(question(&sessions).is_none(), "a closed fight cannot move");
        book.open_fight = fight;
        sessions.say_where_the_run_stays(new, &book);
        question(&sessions).unwrap()(&mut sessions);
        sessions.move_run_here(&mut book);
        sessions.follow_run_that_stays(&book);
        assert!(question(&sessions).is_none(), "the answer ends it");
        assert_eq!(book.events()[0].session, Some(new));
        let id = sessions.event_act.expect("its Undo");
        design::acts::undo(&mut book, |book| &mut book.acts, id);
        assert_eq!(book.events()[0].session, Some(old));
    }

    #[test]
    fn the_left_panel_keeps_its_view_and_its_campaign() {
        let (_dirs, [a, b]) = two_campaigns();
        let ctx = StateContext::new();
        let (mut sessions, mut book) = opened(&a);
        sessions.set_panel(PanelState::Auto);
        // A wide window opens the panel by itself. Outline stands in for Compare without a note
        // to compare.
        sessions.gv_init_panel(false);
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
        note_in(&sessions.folder.clone().unwrap(), 2, "Second", "");
        sessions.refresh();
        sessions.gv_init_panel(true);
        assert_eq!(sessions.gv_left_panel(), (Panel::Compare, true));
        sessions.toggle_list();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, true));
        sessions.toggle_agenda();
        assert!(sessions.agenda_open() && sessions.list_open());
        sessions.gv_toggle_panel();
        let kept = serde_json::to_vec(&sessions.notebooks).unwrap();
        let mut sessions = Sessions {
            notebooks: serde_json::from_slice(&kept).unwrap(),
            ..Sessions::default()
        };
        sessions.poll(&ctx, Some(&a), &mut book);
        assert_eq!(sessions.gv_left_panel(), (Panel::List, false), "a restart");
        sessions.gv_toggle_panel();
        sessions.poll(&ctx, Some(&b), &mut book);
        assert!(!sessions.list_open(), "another campaign has its own panel");
        sessions.poll(&ctx, Some(&a), &mut book);
        assert!(sessions.list_open());
        // With no session open the list shows, and the choice stays.
        sessions.gv_choose_panel(Panel::Outline);
        sessions.gv_toggle_panel();
        let id = sessions.selected.take();
        assert_eq!(sessions.gv_left_panel(), (Panel::List, true));
        sessions.selected = id;
        assert_eq!(sessions.gv_left_panel(), (Panel::Outline, false));
    }

    #[test]
    fn use_the_rest_with_no_note_left_gives_no_empty_warning() {
        let offer = |sessions: &Sessions| {
            let mut offers = sessions.acts.newest_first().flat_map(|act| &act.offers);
            let found = offers.find(|(label, _)| label == "Use the rest as sessions");
            found.map(|(_, run)| run.clone())
        };
        for action in [
            "repair",
            "remove",
            "change",
            "rename before retry",
            "rename",
            "rename after retry",
        ] {
            let (_dirs, [campaign, _]) = two_campaigns();
            if action.starts_with("rename") {
                super::super::save_folder(&campaign, "Vault").unwrap();
            }
            let (mut sessions, mut book) = opened(&campaign);
            let folder = sessions.folder.clone().unwrap();
            // Splat cannot add its properties to a list, so this note is left over.
            let left = folder.join("Session 2 - Mill.md");
            let bell = folder.join("Session 3 - Bell.md");
            let ford = folder.join("Session 1 - Ford.md");
            let retry = action.ends_with("retry");
            if retry {
                fs::write(&ford, "---\n- a list\n---\nWe crossed.\n").unwrap();
            }
            fs::write(&left, "---\n- a list\n---\nThe wheel stopped.\n").unwrap();
            fs::write(&bell, "The bell rang.\n").unwrap();
            sessions.refresh();
            sessions.use_old_notes();
            assert!(offer(&sessions).is_some(), "notes are left");
            let first = fs::read_to_string(&bell).unwrap();
            assert!(first.contains("session_id: "));

            if action.starts_with("rename") {
                let original_import = sessions.acts.next(false).unwrap().id;
                let other = folder.join("Weather.md");
                fs::write(&other, "Rain all night.\n").unwrap();
                if retry {
                    fs::write(&ford, "We crossed.\n").unwrap();
                }
                if action == "rename after retry" {
                    offer(&sessions).unwrap()(&mut sessions);
                    assert!(fs::read_to_string(&ford).unwrap().contains("session_id: "));
                }
                let renamed = folder.join("Session 4 - Mill.md");
                let words = "The wheel stopped.\n";
                fs::write(&left, words).unwrap();
                fs::rename(&left, &renamed).unwrap();
                offer(&sessions).unwrap()(&mut sessions);
                if action == "rename before retry" {
                    assert!(fs::read_to_string(&ford).unwrap().contains("session_id: "));
                }
                let why = sessions.acts.refusal().expect("explain the skipped note");
                assert!(why.contains("No reviewed note remains"), "{why}");
                assert!(why.contains("Undo use as sessions"), "{why}");
                assert!(why.contains("Session 4 - Mill.md"), "{why}");
                if retry {
                    assert!(why.contains("undo each import"), "{why}");
                    assert!(why.contains("changes made between imports"), "{why}");
                }
                assert!(offer(&sessions).is_none());
                assert_eq!(fs::read_to_string(&renamed).unwrap(), words);
                assert_eq!(fs::read_to_string(&bell).unwrap(), first);
                assert_eq!(
                    undo_identity(&mut sessions, &mut book, "Undo use as sessions"),
                    None
                );
                if retry {
                    assert!(!sessions.gv_none_yet());
                    assert_eq!(fs::read_to_string(&ford).unwrap(), "We crossed.\n");
                    assert_eq!(fs::read_to_string(&bell).unwrap(), first);
                    // The earlier import is still a separate keyboard step.
                    let step = sessions.acts.next(false).unwrap();
                    assert_eq!(step.id, original_import);
                    assert_eq!(
                        design::acts::undo(&mut sessions, |s| &mut s.acts, step.id),
                        None
                    );
                    sessions.answer_identity_undo(&mut book, SavedRuns::default);
                }
                assert!(sessions.gv_none_yet());
                assert_eq!(sessions.old_notes().count(), if retry { 3 } else { 2 });
                assert_eq!(fs::read_to_string(&bell).unwrap(), "The bell rang.\n");
                assert_eq!(fs::read_to_string(&other).unwrap(), "Rain all night.\n");
                assert_eq!(fs::read_to_string(&renamed).unwrap(), words);
                continue;
            }

            // The DM removes the file in another program.
            if action == "remove" {
                fs::remove_file(&left).unwrap();
                sessions.refresh();
                offer(&sessions).unwrap()(&mut sessions);
                let why = "No note is left to use as a session.";
                assert_eq!(sessions.acts.refusal(), Some(why));
                assert!(offer(&sessions).is_none());
                continue;
            }

            if action == "change" {
                offer(&sessions).unwrap()(&mut sessions);
                assert!(offer(&sessions).is_some(), "retry before repair");
            }
            let rules = folder.join("12 - Rules.md");
            let outside = "Never split the party.\n";
            let repaired = if action == "repair" {
                "The wheel stopped.\n"
            } else {
                "---\n'session_title': The flood\nsession_number: 17\nsession_date: soon\n---\nWater rose.\n"
            };
            fs::write(&left, repaired).unwrap();
            fs::write(&rules, outside).unwrap();
            sessions.refresh();
            offer(&sessions).unwrap()(&mut sessions);
            if action == "change" {
                assert_eq!(fs::read_to_string(&left).unwrap(), repaired);
                let why = sessions.acts.refusal().unwrap_or_default();
                for words in ["Session 2 - Mill.md", "17", "soon", "The flood"] {
                    assert!(why.contains(words), "{why}");
                }
                offer(&sessions).unwrap()(&mut sessions);
            }
            assert!(offer(&sessions).is_none());
            assert_eq!(fs::read_to_string(&rules).unwrap(), outside);
            let reopened = opened(&campaign).0;
            let note = reopened
                .gv_notes()
                .iter()
                .find(|note| note.path == left)
                .unwrap();
            let expected = if action == "repair" {
                (2, "Mill", "")
            } else {
                (17, "The flood", "soon")
            };
            assert_eq!((note.number, &*note.title, &*note.date), expected);
            let label = "Undo use as sessions";
            assert_eq!(undo_identity(&mut sessions, &mut book, label), None);
            assert_eq!(fs::read_to_string(&left).unwrap(), repaired);
            assert_eq!(fs::read_to_string(&bell).unwrap(), first);
            assert_eq!(fs::read_to_string(&rules).unwrap(), outside);
        }
    }
}
