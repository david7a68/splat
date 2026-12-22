//! Toolkit-free views and actions for the GPUI Session page (`src/gui/pages/sessions/`).
//! Actions shared with the rest of Sessions live in `page.rs`.
use super::plan::Target;
use super::{
    AlertKind, Consent, DraftState, Form, Note, Plan, ProcessingMove, ProcessingSettings,
    RECORDED_CONTEXT, SessionAct, Sessions, Template, TemplateDelete, TemplateRead, View,
};
use super::{ProcessBlock, RecordingDestination, SettingsLink};
use crate::design::outcome::{PaneFrame, Press, plain};
use crate::resolved::Resolved;
use crate::state_context::StateContext;
use crate::timeline::Book;
use splat_campaign::file_batch::Print;
use splat_content_ui::note_editor::FreshLine;
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Joining, Snapshot};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

pub struct FormView {
    pub editing: Option<Uuid>,
    pub number: String,
    pub title: String,
    pub date: String,
    pub template: String,
    pub error: Option<String>,
    pub changed: bool,
    pub creation: crate::design::layout::Creation<String>,
    pub focus_title: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum FormField {
    Number,
    Title,
    Date,
    Template,
}

pub type FooterPress = Press<SessionAct>;

pub type FooterLine = plain::PlainLine<SessionAct>;

#[derive(Clone)]
pub struct ListRow {
    pub id: Uuid,
    pub title: String,
    pub file: Option<String>,
    pub detail: String,
    pub excerpt: Option<String>,
    pub state: Option<super::RecordingStatus>,
    pub current: bool,
    pub selected: bool,
    pub unsaved: bool,
    pub spoken: Option<String>,
}

#[derive(Clone, PartialEq)]
pub struct ListKey {
    notes: crate::design::memo::Revision,
    words: u64,
    search: String,
}

pub struct ListModel {
    rows: Vec<usize>,
    excerpts: Vec<std::cell::OnceCell<Option<String>>>,
    query: String,
    twins: std::sync::Arc<std::collections::HashSet<Uuid>>,
    pub nothing_found: bool,
    pub made: u64,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static LIST_MADE: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

impl ListModel {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

pub struct Titles {
    places: Arc<std::collections::HashMap<Uuid, usize>>,
    twins: Arc<std::collections::HashSet<Uuid>>,
}

impl Titles {
    pub fn place(&self, id: Uuid) -> Option<usize> {
        self.places.get(&id).copied()
    }

    pub fn matching(&self, sessions: &Sessions, words: &str) -> Option<Vec<usize>> {
        let ids = sessions.folder_read.search(words)?;
        let mut rows: Vec<_> = ids.into_iter().filter_map(|id| self.place(id)).collect();
        rows.sort_unstable();
        Some(rows)
    }

    pub fn twin_path(&self, sessions: &Sessions, note: &Note) -> Option<String> {
        self.twins.contains(&note.id).then(|| {
            let folder = sessions.folder.as_deref();
            folder
                .and_then(|dir| note.path.strip_prefix(dir).ok())
                .unwrap_or(&note.path)
                .to_string_lossy()
                .into_owned()
        })
    }
}

impl Sessions {

    pub fn gv_list_search(&self) -> &str {
        &self.list_search
    }

    pub fn gv_set_list_search(&mut self, words: &str) {
        words.clone_into(&mut self.list_search);
    }

    pub fn gv_list(&mut self) -> std::rc::Rc<ListModel> {
        let key = ListKey {
            notes: self.notes.revision(),
            words: self.folder_read.words_revision(),
            search: self.list_search.trim().to_lowercase(),
        };
        if let Some((kept, model)) = &self.list_model
            && *kept == key
        {
            return std::rc::Rc::clone(model);
        }
        #[cfg(any(test, feature = "test-support"))]
        LIST_MADE.with(|made| {
            let (models, rows) = made.get();
            made.set((models + 1, rows));
        });
        let titles = self.gv_titles();
        let found = titles.matching(self, &key.search);
        let filtered = found.is_some();
        let rows = found.unwrap_or_else(|| (0..self.notes.len()).collect());
        self.list_builds += 1;
        let model = std::rc::Rc::new(ListModel {
            made: self.list_builds,
            nothing_found: filtered && rows.is_empty(),
            excerpts: if filtered {
                vec![std::cell::OnceCell::new(); rows.len()]
            } else {
                Vec::new()
            },
            query: key.search.clone(),
            rows,
            twins: titles.twins,
        });
        self.list_model = Some((key, std::rc::Rc::clone(&model)));
        model
    }

    pub(super) fn next_in_list(&mut self, id: Uuid) -> Option<Uuid> {
        let list = self.gv_list();
        let index = *self.note_places().get(&id)?;
        let after = list.rows.partition_point(|&at| at <= index);
        let before = list.rows.partition_point(|&at| at < index);
        let at = list
            .rows
            .get(after)
            .or_else(|| list.rows[..before].last())?;
        Some(self.notes[*at].id)
    }

    pub fn gv_titles(&mut self) -> Titles {
        let notes = &self.notes;
        let twins = std::sync::Arc::clone(self.list_twins.get_or(notes.revision(), || {
            let mut count: std::collections::HashMap<(String, &str), usize> =
                std::collections::HashMap::with_capacity(notes.len());
            for note in notes.iter() {
                *count.entry((note.label(), note.date.as_str())).or_default() += 1;
            }
            std::sync::Arc::new(
                notes
                    .iter()
                    .filter(|note| count[&(note.label(), note.date.as_str())] > 1)
                    .map(|note| note.id)
                    .collect(),
            )
        }));
        Titles {
            places: self.note_places().clone(),
            twins,
        }
    }

    pub fn gv_search_revision(&self) -> u64 {
        self.folder_read.words_revision()
    }

    pub(super) fn note_places(&mut self) -> &Arc<std::collections::HashMap<Uuid, usize>> {
        let notes = &self.notes;
        self.ids.get_or(notes.revision(), || {
            #[cfg(any(test, feature = "test-support"))]
            super::NOTE_SCANS.with(|scans| scans.set(scans.get() + 1));
            Arc::new(
                notes
                    .iter()
                    .enumerate()
                    .rev()
                    .map(|(at, note)| (note.id, at))
                    .collect(),
            )
        })
    }

    pub fn gv_list_playing(&mut self) -> Option<Uuid> {
        if self.destination().flatten().is_some() {
            self.note_places();
        }
        self.current()
    }

    pub fn gv_list_row(
        &self,
        model: &ListModel,
        row: usize,
        current: Option<Uuid>,
    ) -> Option<ListRow> {
        let note = self.notes.get(*model.rows.get(row)?)?;
        let mut shown = self.list_row(note, model.twins.contains(&note.id), current);
        if let Some(slot) = model.excerpts.get(row) {
            shown.excerpt = slot
                .get_or_init(|| self.folder_read.excerpt(note, &model.query))
                .clone();
        }
        Some(shown)
    }

    pub fn gv_list_selected(&mut self, model: &ListModel) -> Option<usize> {
        let selected = self.selected?;
        let place = *self.note_places().get(&selected)?;
        model.rows.binary_search(&place).ok()
    }

    pub fn gv_excerpt(&self, note: &Note, query: &str) -> Option<String> {
        self.folder_read.excerpt(note, query)
    }

    pub fn gv_body_term(&mut self, id: Uuid, query: &str) -> Option<String> {
        crate::sessions::folder_read::body_term(self.gv_note_of(id)?, &query.to_lowercase())
            .map(str::to_owned)
    }

    pub fn gv_show_list_match(&mut self, id: Uuid) {
        self.gv_show_match(id, &self.list_search.clone());
    }

    pub fn gv_show_match(&mut self, id: Uuid, query: &str) {
        if self.selected != Some(id) || self.gv_locked() || query.trim().is_empty() {
            return;
        }
        if let Some(needle) = self.gv_body_term(id, query)
            && let Some(draft) = &self.draft
            && let Some((at, _)) =
                crate::sessions::folder_read::matching_line(&draft.body.shared(), &needle)
        {
            self.gv_show_in_note(at);
        }
    }

    pub fn gv_show_excerpt(&mut self, id: Uuid, excerpt: &crate::lookup::panel_view::Excerpt) {
        if self.selected != Some(id) || self.gv_locked() {
            return;
        }
        let (Some(note), Some(draft)) = (self.gv_selected_note(), &self.draft) else {
            return;
        };
        let text = draft.body.as_str();
        let body = super::without_own_heading(text, note, self.campaign_name());
        if let Some(at) = super::excerpt_source(body, excerpt) {
            self.gv_show_in_note(text.len() - body.len() + at);
        }
    }

    pub fn gv_list_id(&self, model: &ListModel, row: usize) -> Option<Uuid> {
        Some(self.notes.get(*model.rows.get(row)?)?.id)
    }


    pub fn gv_templates_shown(&self) -> bool {
        self.view == View::Templates
    }

    pub fn gv_show_templates(&mut self) {
        self.view = View::Templates;
    }

    pub fn gv_show_notes(&mut self) {
        self.view = View::Notes;
    }

    pub fn gv_notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn gv_notes_revision(&self) -> crate::design::memo::Revision {
        self.notes.revision()
    }

    pub fn gv_templates(&self) -> &[Template] {
        &self.templates
    }

    pub fn gv_selected(&self) -> Option<Uuid> {
        self.selected
    }

    fn copy_action(&self, expected: Uuid, path: &Path) -> BannerAct {
        BannerAct::Separate(crate::sessions::SessionCopy {
            campaign: self.campaign_id(),
            folder: self.page().root,
            path: path.to_owned(),
            expected,
        })
    }

    pub fn gv_delete_copy(&self, at: usize) -> Option<BannerAct> {
        let ask = &self.delete_ask()?.target;
        let (path, _) = ask.files.get(at)?;
        (at > 0).then(|| self.copy_action(ask.id, path))
    }

    pub fn gv_selected_note(&self) -> Option<&Note> {
        let id = self.selected?;
        if let Some(places) = self.ids.get(self.notes.revision()) {
            return self.notes.get(*places.get(&id)?);
        }
        #[cfg(any(test, feature = "test-support"))]
        super::NOTE_SCANS.with(|scans| scans.set(scans.get() + 1));
        self.notes.iter().find(|note| note.id == id)
    }

    pub fn gv_note_of(&mut self, id: Uuid) -> Option<&Note> {
        let at = *self.note_places().get(&id)?;
        self.notes.get(at)
    }

    pub fn gv_form_open(&self) -> bool {
        self.gv_form_heading().is_some()
    }

    pub fn gv_form_heading(&self) -> Option<&'static str> {
        let form = self.form.as_ref().filter(|_| !self.gv_locked())?;
        Some(if form.editing.is_some() {
            "Unsaved changes"
        } else {
            "New session"
        })
    }

    pub fn gv_new_template_open(&self) -> bool {
        self.new_template.is_some()
    }

    pub fn gv_locked(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(super::Draft::needs_attention)
    }

    pub fn gv_editing_details(&self) -> bool {
        self.view == View::Notes
            && self.gv_form_open()
            && self
                .form
                .as_ref()
                .and_then(|form| form.editing.as_ref())
                .is_some_and(|note| Some(note.id) == self.selected)
            && self.session_open()
            && !self.folder_missing()
    }

    pub fn gv_new_template(&mut self) {
        self.templates_list_only = false;
        if self.new_template.is_none() {
            self.new_template = Some(self.other_template.take().unwrap_or_default());
        }
        self.template_error = None;
    }

    pub fn gv_folder_fault(&self) -> String {
        self.folder_error.as_ref().map_or_else(
            || "The session folder is not available.".to_owned(),
            |fault| String::from(fault.clone()),
        )
    }

    pub fn gv_follow_context(&mut self) {
        if let Some(previous) = self.before_panel.take()
            && self.gv_note_of(previous).is_some()
            && !self.gv_locked()
        {
            self.select(Some(previous));
        }
        let context = (self.selected, self.view);
        if self
            .notice_context
            .is_some_and(|previous| previous != context)
        {
            self.clear_notice();
        }
        self.notice_context = Some(context);
    }


    pub fn gv_form(&mut self) -> Option<FormView> {
        let focus_title = self
            .focus_form
            .take_if(|field| matches!(field, FormField::Title))
            .is_some();
        let form = self.form.as_ref()?;
        Some(FormView {
            changed: form.changed(),
            editing: form.editing.as_ref().map(|note| note.id),
            number: form.number.clone(),
            title: form.title.clone(),
            date: form.date.clone(),
            template: form.template.clone(),
            error: form.error.clone(),
            creation: form.creation(&self.templates, self.folder.as_deref()),
            focus_title,
        })
    }

    pub fn gv_step_date(&mut self, forward: bool) {
        if let Some(form) = &mut self.form
            && let Some(date) = splat_content_ui::note_template::Date::parse(&form.date)
        {
            form.date = date.stepped(forward);
        }
    }

    pub fn gv_form_set(&mut self, field: FormField, words: &str) {
        let Some(form) = &mut self.form else {
            return;
        };
        let slot = match field {
            FormField::Number => &mut form.number,
            FormField::Title => &mut form.title,
            FormField::Date => &mut form.date,
            FormField::Template => &mut form.template,
        };
        words.clone_into(slot);
    }

    pub fn gv_form_create(&mut self, book: &Book) {
        if let Some(form) = self.form.take() {
            self.form = self.press_create(form, book);
        }
    }

    pub fn gv_date_field(&mut self) -> Option<(&str, bool)> {
        let form = self.form.as_ref()?;
        let focus = self
            .focus_form
            .take_if(|field| matches!(field, FormField::Date))
            .is_some();
        Some((&form.date, focus))
    }

    pub fn gv_edit_date(&mut self) {
        self.gv_edit_details();
        if let Some(form) = &mut self.form {
            form.date_only = form.number == form.opened[0] && form.title == form.opened[1];
        }
        self.focus_form = Some(FormField::Date);
    }

    pub fn gv_date_only(&self) -> bool {
        self.form.as_ref().is_some_and(|form| form.date_only)
    }

    pub fn gv_parked_date(&self) -> bool {
        self.selected.is_some_and(|id| {
            self.parked_dates
                .get_or_init(|| {
                    self.other_forms
                        .iter()
                        .filter(|form| form.date != form.opened[2])
                        .filter_map(|form| form.editing.as_ref().map(|note| note.id))
                        .collect()
                })
                .contains(&id)
        })
    }

    pub fn gv_edit_details(&mut self) {
        self.focus_form = Some(FormField::Title);
        if !self.resume_form(self.selected)
            && let Some(note) = self.gv_selected_note()
        {
            self.form = Some(
                Form {
                    editing: Some(note.clone()),
                    date_only: false,
                    number: note.number.to_string(),
                    title: note.title.clone(),
                    date: note.date.clone(),
                    template: String::new(),
                    error: None,
                    opened: Default::default(),
                }
                .opened(),
            );
        }
        if let Some(form) = &mut self.form {
            form.date_only = false;
        }
    }


    fn list_row(&self, note: &Note, twin: bool, current: Option<Uuid>) -> ListRow {
        #[cfg(any(test, feature = "test-support"))]
        LIST_MADE.with(|made| {
            let (models, rows) = made.get();
            made.set((models, rows + 1 + self.alerts.len()));
        });
        let live = self.live.as_ref().map(|live| live.session);
        let job = self.processing.job().map(|(_, session)| session);
        let state = if live == Some(note.id) || job == Some(note.id) {
            self.rail_recording_status()
        } else {
            self.alerts
                .iter()
                .rev()
                .find(|alert| alert.session == note.id)
                .map(|alert| {
                    let cancelled = alert.kind == AlertKind::Cancelled;
                    let c = crate::design::colors();
                    super::RecordingStatus::one(crate::design::Status {
                        icon: if cancelled {
                            crate::design::icons::WARN
                        } else {
                            crate::design::icons::ERROR
                        },
                        word: if cancelled {
                            "Cancelled"
                        } else if alert.kind.recording() {
                            "Stopped"
                        } else {
                            "Failed"
                        },
                        color: if cancelled {
                            c.result.warning
                        } else {
                            c.result.error
                        },
                    })
                })
        };
        let result = self
            .processing
            .completed()
            .filter(|result| state.is_none() && result.session == note.id)
            .map(super::CompletedProcessing::status);
        let spoken = result.as_ref().map(|status| status.word.to_owned());
        let state = state.or_else(|| {
            result.map(|status| {
                super::RecordingStatus::one(crate::design::Status {
                    word: "Processed",
                    ..status
                })
            })
        });
        ListRow {
            id: note.id,
            title: note.label(),
            file: twin.then(|| {
                note.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            }),
            detail: note.date.clone(),
            excerpt: None,
            state,
            current: current == Some(note.id),
            selected: self.selected == Some(note.id),
            unsaved: self
                .unsaved_note()
                .is_some_and(|draft| draft.path == note.path),
            spoken,
        }
    }

    pub fn gv_choose(&mut self, id: Uuid) {
        self.leave_form();
        self.select(Some(id));
    }


    pub fn gv_recording_count(&self) -> usize {
        self.recordings.len()
    }

    pub fn gv_note_outline(&self) -> Option<(Snapshot, usize)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.word_count()))
    }

    pub fn gv_show_in_note(&mut self, at: usize) {
        let Some(session) = self.selected else {
            return;
        };
        self.caret_to_show = self
            .draft
            .as_ref()
            .and_then(|draft| draft.body.place_now(at..at))
            .map(|place| (session, place));
        if self.caret_to_show.is_some() {
            self.refocus_note = true;
        }
    }

    pub fn gv_cancel_note_jump(&mut self) {
        self.caret_to_show = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn gv_fail_note_writes(&mut self, code: Option<i32>) {
        let file = self.draft.as_ref().map(|draft| draft.path.clone());
        splat_content_ui::note_draft::FAILING_FILE.set(file.zip(code));
    }

    pub fn gv_draft_state(&self) -> Option<&DraftState> {
        self.draft.as_ref().map(|draft| &draft.state)
    }

    pub fn gv_draft_name(&self) -> Option<String> {
        self.draft.as_ref().map(|draft| {
            draft
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
    }

    pub fn gv_note_status(&self) -> Option<crate::design::Status<'static>> {
        self.draft
            .as_ref()
            .map(|draft| Self::note_state_status(&draft.state))
    }

    pub fn gv_has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub fn gv_conflict(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.state.is_conflict())
    }

    pub fn gv_session_footer(
        &mut self,
        frame: &PaneFrame,
        settings: &ProcessingSettings,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Vec<FooterLine> {
        let Some(note) = self.gv_selected_note().cloned() else {
            return Vec::new();
        };
        let messages = self.session_messages(frame, settings, book, plan, &note);
        messages.into_plain()
    }

    pub fn gv_draft_footer(&mut self, frame: &PaneFrame, template: bool) -> Vec<FooterLine> {
        let messages = self.draft_messages(frame, template);
        messages.into_plain()
    }
}

pub enum RecordControl {
    Stop {
        name: String,
    },
    Finishing {
        restart: bool,
    },
    Record {
        blocked: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRequest {
    pub session: Uuid,
    pub switch_from: Option<Uuid>,
    pub fight: Option<Uuid>,
    input: Option<String>,
}

pub const MIC_WAITING: &str = "Waiting for sound";
pub const MIC_HEARING: &str = "Hearing sound";
pub const MIC_QUIET: &str = "Quiet";

pub enum RecordLine {
    None,
    Live {
        status: super::RecordingStatus,
        words: String,
        owner: Option<String>,
        detail: String,
        silent: bool,
    },
    Confirm {
        words: String,
        tone: crate::design::Tone,
        play_this_one: bool,
        request: RecordRequest,
        storage: String,
    },
}

pub struct LastTimeView {
    pub id: Uuid,
    pub label: String,
    pub preview: String,
    pub full: String,
    pub carry: Option<Result<(String, String), String>>,
}

#[derive(Default)]
pub enum Comparison {
    #[default]
    Empty,
    Read(Print, Arc<str>),
    Failed(Print, u64),
}

impl Sessions {
    pub fn gv_compare(&self, note: &Note, cache: &mut Comparison) -> Option<Arc<str>> {
        let print = self.folder_read.note_print(&note.path)?;
        if let Some((_, Some(last))) = &self.last_time
            && last.id == note.id
            && last.print == print
            && let Some((_, words)) = self.gv_previous_body()
        {
            return Some(words);
        }
        let scan = self.folder_read.scans();
        match cache {
            Comparison::Read(seen, words) if *seen == print => return Some(words.clone()),
            Comparison::Failed(seen, at) if *seen == print && *at == scan => return None,
            _ => {}
        }
        *cache = Comparison::Failed(print, scan);
        let text = std::fs::read_to_string(&note.path)
            .ok()
            .filter(|text| Print::of(text.as_bytes()) == print)?;
        let body = crate::sessions::body_of(&text);
        let body: Arc<str> = splat_content_ui::note_editor::normalise_line_endings(body).into();
        *cache = Comparison::Read(print, body.clone());
        Some(body)
    }

    pub fn gv_previous_body(&self) -> Option<(&str, Arc<str>)> {
        let (owner, last) = self.last_time.as_ref()?;
        if Some(*owner) != self.selected {
            return None;
        }
        let last = last.as_ref()?;
        Some((&last.label, last.body.clone()))
    }

    pub fn gv_record_control(&self, settings: &ProcessingSettings) -> RecordControl {
        if let Some(live) = &self.live {
            if live.recorder.finishing() {
                return RecordControl::Finishing {
                    restart: live.recorder.restarting(),
                };
            }
            let name = if Some(live.session) == self.selected {
                "Stop recording".to_owned()
            } else {
                format!("Stop recording of {}", live.label)
            };
            return RecordControl::Stop { name };
        }
        RecordControl::Record {
            blocked: self.record_blocked(settings),
        }
    }

    pub fn gv_ask_to_record(&mut self) {
        self.consent = Consent::Requested;
    }

    pub fn gv_consent_requested(&self) -> bool {
        self.consent == Consent::Requested
    }

    pub fn gv_record_popup(&mut self, open: bool) -> bool {
        let opening = open && self.consent != Consent::Shown;
        self.consent = if open {
            Consent::Shown
        } else {
            Consent::Closed
        };
        opening
    }

    pub fn gv_record_line(&mut self, settings: &ProcessingSettings) -> RecordLine {
        use crate::recording::Health;
        if let Some(live) = self.live.as_ref() {
            let time = super::clock(live.recorder.seconds());
            let status = self.recording_status();
            return match (live.recorder.health(), status) {
                (_, None) => RecordLine::None,
                (health, Some(status)) => {
                    let word = match health {
                        _ if live.recorder.finishing() => "Finishing the file",
                        Health::Starting => MIC_WAITING,
                        Health::Stalled | Health::Stopped(_)
                            if self.folder_missing() || !live.recorder.path().is_file() =>
                        {
                            "Check the session folder"
                        }
                        Health::Stalled | Health::Stopped(_) => "Check the microphone",
                        Health::Silent => "Silent for over a minute",
                        _ if live.recorder.heard_just_now() => MIC_HEARING,
                        _ => MIC_QUIET,
                    };
                    let silent = !live.recorder.finishing() && *health == Health::Silent;
                    RecordLine::Live {
                        status,
                        words: if silent {
                            status.word.to_owned()
                        } else {
                            format!("{} {time}", status.word)
                        },
                        owner: (Some(live.session) != self.selected).then(|| live.label.clone()),
                        detail: if silent {
                            format!("{word} · {time} recorded")
                        } else {
                            word.to_owned()
                        },
                        silent,
                    }
                }
            };
        }
        if self.live.is_some() || self.consent == Consent::Closed {
            return RecordLine::None;
        }
        let Some(request) = self.record_request(settings) else {
            return RecordLine::None;
        };
        let today = self.today();
        let Some(note) = self.gv_selected_note() else {
            return RecordLine::None;
        };
        let label = note.label();
        let dated = self.dated_before_today(note, &today);
        let other = if let Some(id) = request.switch_from {
            let active = self.gv_note_of(id).map_or_else(
                || "the missing session".to_owned(),
                |note| format!("“{}”", note.label()),
            );
            if request.fight.is_some() {
                format!(
                    "The fight is in {active}. Record that session or pause the fight before switching to “{label}”."
                )
            } else {
                format!(
                    "You are playing {active}. Switching to “{label}” moves play and new notes there."
                )
            }
        } else {
            format!(
                "Record “{label}”.{}",
                dated
                    .as_ref()
                    .map_or_else(String::new, |words| format!(" {}", words.as_str()))
            )
        };
        let Some(folder) = self.folder.as_ref() else {
            return RecordLine::None;
        };
        let microphone = settings.recording_input_label();
        RecordLine::Confirm {
            words: format!(
                "{other} Tell everyone first. Microphone: {microphone}. Audio stays in Recordings until you choose Process. Press Ctrl+Shift+R to stop."
            ),
            storage: folder
                .join(crate::sessions::RECORDINGS)
                .display()
                .to_string(),
            tone: if request.switch_from.is_some() || dated.is_some() {
                super::NotTonight::TONE
            } else {
                crate::design::Tone::Info
            },
            play_this_one: dated.is_some()
                && self.selected == self.current()
                && request.switch_from.is_none(),
            request,
        }
    }

    pub fn record_request(&self, settings: &ProcessingSettings) -> Option<RecordRequest> {
        if self.consent == Consent::Closed || self.live.is_some() {
            return None;
        }
        let session = self.selected?;
        let owner = if self.running.is_some() {
            self.run_destination()
        } else {
            self.explicit_play()
        };
        Some(RecordRequest {
            session,
            switch_from: owner.filter(|id| *id != session),
            fight: self.running,
            input: settings.input().map(str::to_owned),
        })
    }

    pub fn gv_start_recording(
        &mut self,
        settings: &ProcessingSettings,
        shown: &RecordRequest,
        session: Uuid,
    ) {
        if self.record_request(settings).as_ref() != Some(shown)
            || (shown.session != session && shown.switch_from != Some(session))
            || self.gv_note_of(session).is_none()
        {
            return;
        }
        self.consent = Consent::Closed;
        if let Some(error) = self.record_blocked(settings) {
            self.say(crate::design::Tone::Error, error, None);
        } else if let Err(error) = self.start_recording(settings, session) {
            self.say(crate::design::Tone::Error, error, None);
        }
    }

    fn record_again(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
        ctx: &StateContext,
    ) -> Result<(), String> {
        if let Some(live) = &self.live {
            if live.session == session && live.recorder.stalled() {
                if self.folder_missing() || !live.recorder.path().is_file() {
                    return Err("Stop recording and check the session folder.".into());
                }
                settings.ready_recorder()?;
                self.gv_stop_recording(ctx);
                return self.start_recording(settings, session);
            }
            return Err("Stop recording first.".into());
        }
        self.select(Some(session));
        if self.selected != Some(session) {
            return Err("Finish editing the open note first.".into());
        }
        self.view = View::Notes;
        self.wants_sessions_page = true;
        self.gv_ask_to_record();
        Ok(())
    }

    pub fn gv_not_now(&mut self) {
        self.consent = Consent::Closed;
    }

    pub fn gv_last_time(&mut self, book: &Book, plan: &Plan<'_>) -> Option<LastTimeView> {
        if self.gv_editing_group_here(plan.group_open) {
            return None;
        }
        let session = self.see_last_time(book, plan)?;
        let carry = if self.preparing(session, book) {
            self.carry_offer()
        } else {
            None
        };
        let (_, Some(last)) = self.last_time.as_ref()? else {
            return None;
        };
        let full = format!(
            "Last time: {} — {}",
            last.label,
            last.what_happened
                .as_deref()
                .unwrap_or("Nothing written yet.")
        );
        let preview = last
            .what_happened
            .as_deref()
            .and_then(|words| words.lines().find(|line| !line.trim().is_empty()))
            .unwrap_or("")
            .to_owned();
        Some(LastTimeView {
            id: last.id,
            label: last.label.clone(),
            preview,
            full,
            carry,
        })
    }

    pub fn gv_open_session(&mut self, id: Uuid) {
        self.select(Some(id));
    }

    pub fn gv_carry_over(&mut self, previous: Uuid, plan: &Plan<'_>, book: &Book) {
        if let Some(session) = self.selected {
            self.carry_over(session, previous, plan, book);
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
        file: &super::plan::AddFile,
        plan: &Plan<'_>,
    ) -> Result<(), String> {
        let link = super::plan::plan_link_to(plan, group, file)?;
        self.add_link_to_plan(&link)
    }
}

#[derive(Clone, Debug)]
pub enum BannerAct {
    StalledRecord,
    StalledOpen,
    StalledStop,
    AlertRetry {
        session: Uuid,
        path: PathBuf,
        destination: Option<String>,
        settings_link: Option<SettingsLink>,
    },
    ChooseInput,
    AlertRecord(usize),
    AlertOpen(Uuid, Option<PathBuf>),
    AlertDismiss(usize),
    NoticeDismiss,
    Separate(crate::sessions::SessionCopy),
    CopyDraft {
        template: bool,
        revision: BodyRevision,
    },
    Draft {
        template: bool,
        revision: u64,
        act: super::DraftAct,
    },
}

pub struct BannerMessage {
    pub tone: crate::design::Tone,
    pub words: String,
    pub hover: Option<String>,
    pub choices: Vec<BannerChoice>,
}

pub struct BannerChoice {
    pub words: String,
    pub kind: plain::ChoiceForm,
    pub blocked: Option<String>,
    pub act: BannerAct,
}

pub struct Banner {
    pub messages: Vec<BannerMessage>,
}

fn choice(words: &str, kind: plain::ChoiceForm, act: BannerAct) -> BannerChoice {
    BannerChoice {
        words: words.to_owned(),
        kind,
        blocked: None,
        act,
    }
}

fn draft_warning(draft: &super::Draft, name: Option<&str>, template: bool) -> Vec<BannerMessage> {
    use super::{DraftAct, Dropped};
    use crate::design::Tone;
    use plain::ChoiceForm as Kind;
    let subject = if template {
        let name = draft.path.file_stem().unwrap_or_default().to_string_lossy();
        Some(format!("Template “{name}”"))
    } else {
        name.map(|name| format!("The note of {name}"))
    };
    let words = |text: &str| super::owned_words(subject.as_deref(), text);
    let mut messages = Vec::new();
    if let Some(error) = draft.save_again_error() {
        messages.push(BannerMessage {
            tone: Tone::Error,
            words: words(error),
            hover: None,
            choices: Vec::new(),
        });
    }
    let act = |act| BannerAct::Draft {
        template,
        revision: draft.revision(),
        act,
    };
    let message = match &draft.state {
        DraftState::Conflict { .. } => {
            let message = words(if template {
                "This note changed on disk. Compare both copies. You can undo a reload."
            } else {
                "This note changed on disk. Keep writing in your local draft. You can undo a reload. Choose before you open another session."
            });
            Some((
                Tone::Warning,
                message,
                vec![
                    choice(
                        "Copy my draft",
                        Kind::Choice,
                        BannerAct::CopyDraft {
                            template,
                            revision: draft.body.revision(),
                        },
                    ),
                    choice(
                        crate::design::RELOAD_DRAFT,
                        Kind::Choice,
                        act(DraftAct::Reload),
                    ),
                    choice(
                        crate::design::OVERWRITE_DRAFT,
                        Kind::Choice,
                        act(DraftAct::Overwrite),
                    ),
                ],
            ))
        }
        DraftState::Missing { .. } if matches!(draft.dropped, Some(Dropped::Discarded(_))) => {
            Some((
                Tone::Warning,
                words(super::DISCARDED_GONE),
                vec![choice(
                    "Save these words as a new file",
                    Kind::Choice,
                    act(DraftAct::SaveAgain),
                )],
            ))
        }
        DraftState::Missing { moved_to, .. } => {
            let moved = moved_to.as_ref().map(|path| {
                path.strip_prefix(&draft.search_folder)
                    .unwrap_or(path)
                    .display()
                    .to_string()
            });
            let mut choices = Vec::new();
            if let Some(moved) = &moved {
                choices.push(choice(
                    &format!("Save my draft to {moved}"),
                    Kind::Choice,
                    act(DraftAct::SaveMoved),
                ));
            }
            choices.push(choice(
                "Save my draft as a new file",
                Kind::Choice,
                act(DraftAct::SaveAgain),
            ));
            choices.push(choice("Discard", Kind::Lose, act(DraftAct::Discard)));
            Some((
                Tone::Warning,
                words(&super::missing_note_words(moved)),
                choices,
            ))
        }
        DraftState::Failed(_) => Some((
            Tone::Error,
            words(&draft.problem().unwrap_or_default()),
            vec![choice(
                "Try to save again",
                Kind::Choice,
                act(DraftAct::Save),
            )],
        )),
        _ => None,
    };
    if let Some((tone, words, choices)) = message {
        messages.push(BannerMessage {
            tone,
            words,
            hover: None,
            choices,
        });
    }
    messages
}

impl Sessions {
    pub fn gv_banner(&self, settings: &ProcessingSettings) -> Option<Banner> {
        use crate::design::Tone;
        use plain::ChoiceForm as Kind;
        let primary_owner = self.banner_primary_owner(settings);
        let stalled = self.stalled_elsewhere();
        if stalled.is_none()
            && self.alerts.iter().all(|alert| self.alert_row_here(alert))
            && !self.has_banner_notices()
        {
            return None;
        }
        let mut messages = Vec::new();
        if let Some(live) = stalled {
            let mut choices = Vec::new();
            let words = if self.folder_missing() || !live.recorder.path().is_file() {
                format!(
                    "The recording of “{}” stopped saving audio. Stop recording and check the session folder.",
                    live.label
                )
            } else {
                let record = if primary_owner == Some(usize::MAX) {
                    Kind::Primary
                } else {
                    Kind::Choice
                };
                let advice = match settings.ready_recorder() {
                    Ok(_) => {
                        choices.push(choice("Record again", record, BannerAct::StalledRecord));
                        "Record again starts a new file."
                    }
                    Err(reason) => {
                        choices.push(choice("Choose an input", record, BannerAct::ChooseInput));
                        reason
                    }
                };
                format!(
                    "The recording of “{}” stopped saving audio. The first {} are kept. {advice}",
                    live.label,
                    super::spoken_length(live.recorder.seconds())
                )
            };
            if !self.on_page || self.selected != Some(live.session) {
                choices.push(choice(
                    "Open in Session",
                    Kind::Choice,
                    BannerAct::StalledOpen,
                ));
            }
            if !self.on_page {
                choices.push(choice(
                    "Stop recording",
                    Kind::Choice,
                    BannerAct::StalledStop,
                ));
            }
            messages.push(BannerMessage {
                tone: Tone::Error,
                words,
                hover: None,
                choices,
            });
        }
        for (index, alert) in self.alerts.iter().enumerate() {
            if self.alert_row_here(alert) {
                continue;
            }
            let banner_primary = primary_owner == Some(index);
            let missing_input = !self.folder_missing()
                && alert.kind == AlertKind::Stopped
                && (settings.input_missing() || alert.missing_input());
            let words = if alert.kind == AlertKind::Stopped {
                let recovery = if self.folder_missing() {
                    "Check the session folder before recording again."
                } else {
                    super::recording_recovery(missing_input)
                };
                format!("{} {recovery}", alert.words)
            } else if let Some(problem) = alert
                .retry
                .as_ref()
                .and_then(|retry| retry.note_problem.as_ref())
            {
                format!(
                    "{} {problem} Nothing was sent.",
                    crate::processing::without_retry_advice(&alert.words)
                )
            } else {
                alert.words.clone()
            };
            let blocker = alert.retry.as_ref().and_then(|retry| {
                self.processing_blocked(&retry.path, retry.audio, retry.summary, settings)
            });
            let words =
                if blocker.is_some() || alert.retry.as_ref().is_some_and(|retry| retry.summary) {
                    crate::processing::without_retry_advice(&words)
                } else if let Some(retry) = &alert.retry
                    && Some(alert.session) != self.selected
                {
                    words
                        .replace(
                            crate::processing::WAIT_ADVICE,
                            &format!("Wait, then choose {}.", retry.label),
                        )
                        .replace(
                            crate::processing::CONTINUE_ADVICE,
                            &format!("Choose {} to continue.", retry.label),
                        )
                } else {
                    words
                };
            let here = self.recordings_here(alert.session);
            let can_record =
                alert.kind == AlertKind::Stopped && self.live.is_none() && !self.folder_missing();
            let record_blocked = can_record.then(|| self.record_blocked(settings)).flatten();
            #[derive(PartialEq)]
            enum Primary {
                Input,
                Retry,
                Record,
            }
            let primary = if !banner_primary {
                None
            } else if missing_input {
                Some(Primary::Input)
            } else if alert.retry.is_some() {
                Some(Primary::Retry)
            } else if can_record && record_blocked.is_none() {
                Some(Primary::Record)
            } else {
                None
            };
            let kind = |which: Primary| {
                if primary == Some(which) {
                    Kind::Primary
                } else {
                    Kind::Choice
                }
            };
            let mut choices = Vec::new();
            if missing_input {
                choices.push(choice(
                    "Choose an input",
                    kind(Primary::Input),
                    BannerAct::ChooseInput,
                ));
            }
            if let Some(retry) = &alert.retry {
                let destination = (!retry.summary && retry.path.exists()).then(|| {
                    super::recording_destination(
                        settings,
                        retry.audio,
                        Some(alert.session) == self.selected,
                    )
                });
                let label = if retry.summary {
                    "Review replacement…".to_owned()
                } else if Some(alert.session) == self.selected {
                    "Continue processing".to_owned()
                } else {
                    retry.label.clone()
                };
                let reason = blocker;
                let blocked = reason.as_ref().map(ProcessBlock::words);
                let mut choice = choice(
                    &label,
                    kind(Primary::Retry),
                    BannerAct::AlertRetry {
                        session: alert.session,
                        path: retry.path.clone(),
                        destination,
                        settings_link: reason.and_then(ProcessBlock::settings_link),
                    },
                );
                choice.blocked = blocked;
                choices.push(choice);
            }
            if can_record {
                let mut again = choice(
                    "Record again",
                    kind(Primary::Record),
                    BannerAct::AlertRecord(index),
                );
                again.blocked = record_blocked;
                choices.push(again);
            }
            if !here {
                choices.push(choice(
                    "Open in Session",
                    Kind::Choice,
                    BannerAct::AlertOpen(alert.session, alert.path().map(Path::to_owned)),
                ));
            }
            choices.push(choice(
                crate::design::outcome::DISMISS_NAME,
                Kind::Dismiss,
                BannerAct::AlertDismiss(index),
            ));
            messages.push(BannerMessage {
                tone: if alert.kind == AlertKind::Cancelled {
                    Tone::Warning
                } else {
                    Tone::Error
                },
                words,
                hover: alert.said.clone(),
                choices,
            });
        }
        let notes = self.notebook_visible();
        if notes
            && self.notice_arrived()
            && !self.processed_notice_read_here()
            && (self.notice_session().is_none() || self.notice_session() == self.selected)
            && let Some(notice) = self.notice()
        {
            messages.push(BannerMessage {
                tone: notice.tone,
                words: notice.words.clone(),
                hover: None,
                choices: vec![choice(
                    crate::design::outcome::DISMISS_NAME,
                    Kind::Dismiss,
                    BannerAct::NoticeDismiss,
                )],
            });
        }
        if notes && let Some(note) = self.gv_selected_note() {
            for copy in &note.also {
                let filename = copy.file_name().unwrap_or_default().to_string_lossy();
                messages.push(BannerMessage {
                    tone: Tone::Warning,
                    words: format!(
                        "{} and {filename} claim to be the same session.",
                        note.path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    hover: None,
                    choices: vec![choice(
                        &format!("Make {filename} a separate session"),
                        Kind::Choice,
                        self.copy_action(note.id, copy),
                    )],
                });
            }
        }
        if notes && !self.unreadable.is_empty() {
            messages.push(BannerMessage {
                tone: Tone::Warning,
                words: format!(
                    "Splat cannot read the properties of {}, so it is not listed. The file is safe. Repair it to bring it back.",
                    self.unreadable.join(", ")
                ),
                hover: None,
                choices: Vec::new(),
            });
        }
        if self.on_page
            && self.view == View::Templates
            && let Some(draft) = self
                .template_draft
                .as_ref()
                .filter(|draft| draft.needs_attention())
        {
            messages.extend(draft_warning(draft, None, true));
        } else if let Some(draft) = self.draft.as_ref().filter(|draft| draft.needs_attention()) {
            messages.extend(draft_warning(draft, self.note_name().as_deref(), false));
        }
        Some(Banner { messages })
    }

    pub fn gv_banner_act(
        &mut self,
        act: BannerAct,
        ctx: &StateContext,
        settings: &ProcessingSettings,
        book: &Book,
    ) -> Option<Snapshot> {
        let mut record_again = None;
        let mut open = None;
        match act {
            BannerAct::StalledRecord => record_again = self.live.as_ref().map(|live| live.session),
            BannerAct::StalledOpen => {
                open = self
                    .live
                    .as_ref()
                    .map(|live| (live.session, Some(live.recorder.path().to_owned())))
            }
            BannerAct::StalledStop => self.gv_stop_recording(ctx),
            BannerAct::ChooseInput => self.gv_choose_recording_input(),
            BannerAct::AlertRetry {
                path, destination, ..
            } => {
                let pending = self.alerts.iter_mut().find_map(|alert| {
                    let retry = alert.retry.as_mut()?;
                    (retry.path == path).then_some((alert.session, retry))
                });
                if let Some((session, retry)) = pending {
                    retry.audio = crate::processing::AudioPlan::read(&path);
                    retry.summary = crate::processing::summary_path(&path).exists();
                    let approved = retry.audio;
                    if retry.summary {
                        if self
                            .processing_blocked(&path, approved, true, settings)
                            .is_none()
                        {
                            self.review_replacement(session, &path);
                        }
                    } else if destination
                        == Some(super::recording_destination(
                            settings,
                            approved,
                            Some(session) == self.selected,
                        ))
                    {
                        self.process_recording(
                            ctx,
                            (session, &path),
                            settings,
                            book,
                            approved,
                            None,
                        );
                    }
                }
            }
            BannerAct::AlertRecord(index) => {
                record_again = self.alerts.get(index).map(|alert| alert.session);
            }
            BannerAct::AlertOpen(session, path) => open = Some((session, path)),
            BannerAct::AlertDismiss(index) => {
                if index < self.alerts.len() {
                    self.alerts.remove(index);
                }
            }
            BannerAct::NoticeDismiss => self.end_notice(),
            BannerAct::Separate(copy) => {
                let root = self.page().root;
                match crate::sessions::new_identity(&root, self.campaign_id(), &copy) {
                    Ok((note, undo)) => {
                        self.separate
                            .record(super::kept::Separate::new(root, note, undo));
                        self.refresh();
                    }
                    Err(error) => self.say(crate::design::Tone::Error, error, None),
                }
            }
            BannerAct::CopyDraft { template, revision } => {
                let body = &self.editor_draft(template)?.body;
                return (body.revision() == revision).then(|| body.snapshot());
            }
            BannerAct::Draft {
                template,
                revision,
                act,
            } => self.apply_draft_act(template, revision, act),
        }
        if let Some(session) = record_again
            && let Err(error) = self.record_again(settings, session, ctx)
        {
            self.raise(super::Alert {
                kind: AlertKind::Stopped,
                stopped: None,
                words: format!("The recording did not start again. {error}"),
                session,
                retry: None,
                said: None,
            });
        }
        if let Some((session, path)) = open {
            self.wants_sessions_page = true;
            self.open_recording(session, path);
        }
        None
    }
}

pub type NotePreviews = crate::design::memo::Revised<std::sync::Arc<[NotePreview]>>;

#[derive(Clone, Debug)]
pub struct NotePreview {
    pub range: std::ops::Range<usize>,
    pub content: PreviewContent,
}

#[derive(Clone, Debug)]
pub enum PreviewContent {
    Header,
    Hidden,
    EmptySection,
    Summary(String),
    Warning(String),
    Embed {
        from: EmbedFrom,
        file: crate::lookup::NoteFile,
        label: String,
        words: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedFrom {
    Session(Uuid),
    Note(Uuid),
}

fn new_thought(words: &str, edit: &Edit) -> Option<Edit> {
    let Edit { range, text, .. } = edit;
    let at = range.start;
    let ends_words = !edit.cell
        && !edit.exact
        && range.is_empty()
        && !text.is_empty()
        && !text.starts_with('\n')
        && words.is_char_boundary(at)
        && !words[..at].is_empty()
        && !words[..at].ends_with('\n')
        && words[at..].chars().next().is_none_or(|c| c == '\n');
    let brk = splat_content_ui::note_editor::history::Change { at, old: 0, new: 2 };
    ends_words.then(|| Edit {
        text: format!("\n\n{text}"),
        after: brk.kept(edit.after),
        joining: if edit.joining == Joining::Alone || text.contains('\n') {
            Joining::Alone
        } else {
            Joining::NewThought
        },
        ..edit.clone()
    })
}

impl Sessions {
    pub fn gv_start_play(&mut self, id: Uuid) -> bool {
        self.begin_play(id, None)
    }

    pub fn gv_end_play(&mut self) -> bool {
        if self.play_lock().is_some() {
            return false;
        }
        self.choose(None);
        true
    }

    pub fn gv_explicit_play(&mut self) -> Option<Uuid> {
        self.explicit_play()
            .filter(|id| self.note_places().contains_key(id))
    }

    pub fn gv_note_snapshot(&self) -> Option<Snapshot> {
        Some(self.draft.as_ref()?.body.snapshot())
    }

    pub fn gv_played_snapshot(&mut self, played: Uuid) -> Option<Snapshot> {
        if self.gv_explicit_play() != Some(played) {
            return None;
        }
        if self.played_draft(played).is_some() {
            return (!self.gv_conflict())
                .then(|| self.gv_note_snapshot())
                .flatten();
        }
        self.load_played_plan(played);
        self.played_plan.as_mut()?.snapshot()
    }

    pub fn gv_check_link(&self, base: BodyRevision) -> Result<(), crate::world::UnmakeError> {
        self.draft
            .iter()
            .chain(&self.template_draft)
            .find(|draft| draft.body.revision() == base)
            .ok_or_else(crate::world::UnmakeError::host_changed)?
            .check_link(base)
    }

    pub fn gv_note_words(&self, view: &crate::sessions::NoteView) -> Option<String> {
        let words = self.gv_note_snapshot()?.words;
        let start = match view {
            crate::sessions::NoteView::Page | crate::sessions::NoteView::Left => 0,
            crate::sessions::NoteView::Panel => crate::sessions::notes_part_start(&words),
        };
        Some(words[start..].to_owned())
    }

    pub fn gv_note_edit(&mut self, base: BodyRevision, edit: Edit) -> Option<Applied> {
        let draft = self.draft.as_mut()?;
        let now = draft.body.revision();
        let step = self
            .break_before_words
            .take()
            .is_some_and(|step| Some(step.0) == self.selected && step.1 == now && base == now);
        let applied = match step
            .then(|| new_thought(draft.body.as_str(), &edit))
            .flatten()
        {
            Some(thought) => draft.body.edit_stating(base, thought),
            None => draft.body.edit(base, edit),
        };
        draft.edited();
        Some(applied)
    }

    pub fn gv_note_step(&mut self, back: bool) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        if !draft.body.step(back) {
            return false;
        }
        self.break_before_words = None;
        draft.edited();
        true
    }

    pub fn gv_open_played(&mut self) -> Option<Uuid> {
        if self.draft_held() {
            return self.selected;
        }
        let super::Played::Session(played) = self.played_session() else {
            return None;
        };
        let blocked = self
            .draft
            .as_ref()
            .is_some_and(super::Draft::needs_attention);
        if self.selected != Some(played) && !blocked {
            self.select(Some(played));
        }
        (self.selected == Some(played) && self.draft.is_some()).then_some(played)
    }

    pub fn gv_composing(&mut self, session: Option<Uuid>) {
        self.composing_view = session;
    }

    pub fn gv_group_opened(&mut self) {
        self.plan_group_refused = None;
        self.group_session = self.selected;
        self.show_group_plan();
    }

    pub fn gv_note_headings(&self) -> Option<(Snapshot, crate::sessions::SharedHeadings)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.headings()))
    }

    pub fn gv_note_own(&mut self, words: String, caret: usize) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if draft.body.own_words(words, Some((caret..caret, false))) {
            draft.edited();
        }
        self.break_before_words = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn gv_note_set(&mut self, words: &str) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if draft.body.own_words(words, None) {
            draft.edited();
        }
        self.break_before_words = None;
    }

    pub fn gv_save_note(&mut self) {
        if !self.modal
            && let Some(draft) = &mut self.draft
        {
            draft.save();
        }
    }

    pub fn gv_take_caret_to_show(&mut self, view: &crate::sessions::NoteView) -> Option<usize> {
        if !matches!(view, crate::sessions::NoteView::Page) {
            return None;
        }
        let (session, place) = self.caret_to_show.take()?;
        let draft = self.draft.as_ref()?;
        if Some(session) != self.selected {
            return None;
        }
        Some(draft.body.read(&place)?.start)
    }

    pub fn gv_take_focus(&mut self) -> Option<FreshLine> {
        let body = &self.draft.as_ref()?.body;
        let line = match self.focus_notes.take()? {
            super::NoteLine::Play => crate::sessions::fresh_line_in_note(body.as_str()),
            super::NoteLine::Created(revision) => {
                if body.revision() != revision {
                    return None;
                }
                crate::sessions::new_note_line(
                    &body.headings(),
                    self.gv_selected_note()?,
                    self.campaign_name(),
                )
            }
        };
        self.caret_to_show = None;
        self.break_before_words = None;
        Some(line)
    }

    pub fn gv_take_words(
        &mut self,
        insert: impl FnOnce(BodyRevision, &str) -> Option<Edit>,
    ) -> Option<bool> {
        if !self.refocus_note {
            return None;
        }
        let Some(waiting) = self.waiting_words.as_ref() else {
            self.refocus_note = false;
            return Some(true);
        };
        if !self.notes_open || Some(waiting.owner) != self.draft_owner() {
            self.waiting_words = None;
            self.refocus_note = false;
            return Some(true);
        }
        let revision = self.draft.as_ref()?.body.revision();
        let Some(edit) = insert(revision, &waiting.words) else {
            return Some(false);
        };
        self.refocus_note = false;
        self.take_waiting_words()?;
        self.break_before_words = None;
        let draft = self.draft.as_mut()?;
        let edit = new_thought(draft.body.as_str(), &edit).unwrap_or(edit);
        draft.body.edit_stating(revision, edit);
        draft.edited();
        Some(true)
    }

    pub fn gv_caret_moved(&mut self) {
        self.break_before_words = None;
    }

    pub fn gv_event_open(&self) -> bool {
        self.open_event.is_some()
    }

    pub fn gv_take_plan_focus(&mut self) -> bool {
        if self.agenda != super::Agenda::FocusAdd {
            return false;
        }
        self.agenda = super::Agenda::Open;
        true
    }

    pub fn gv_wants_focus(&self) -> bool {
        self.focus_notes.is_some() || self.refocus_note
    }

    pub fn gv_note_has_focus(&mut self, focused: bool) {
        self.note_had_focus = focused;
    }

    pub fn gv_note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        plan: &Plan<'_>,
        beside: bool,
        events: usize,
    ) -> Option<NotePreviews> {
        let model = self.plan_model(index, plan);
        self.note_previews(index, &model, plan, beside, events)
    }

    pub fn gv_open_entry(&mut self, id: Uuid) {
        self.wants_lookup_id = Some(id);
    }

    pub fn gv_open_link(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        target: &str,
        from: Option<&crate::lookup::NoteFile>,
    ) {
        self.gv_open_destination(&crate::lookup::card::Destination::from_note(
            index, target, from,
        ));
    }

    pub fn gv_open_destination(&mut self, to: &crate::lookup::card::Destination) {
        use crate::lookup::card::Destination;
        match to {
            Destination::Timeline(id) => self.wants_event = Some(id.clone()),
            Destination::Nothing { words } => self.no_entry_named(words),
            to => self.wants_destination = Some(to.clone()),
        }
    }

    pub fn gv_conflict_texts(&self, template: bool) -> Option<(u64, Arc<str>, Arc<str>)> {
        let draft = self.editor_draft(template)?;
        let DraftState::Conflict { seen_at, words, .. } = &draft.state else {
            return None;
        };
        Some((*seen_at, draft.body.shared(), words.clone()))
    }
}

pub enum PanelState {
    NoSession,
    NoCurrent,
    Note { title: String, date: Option<String> },
}

impl Sessions {
    pub fn gv_panel_takes_words(&self) -> bool {
        matches!(self.gv_panel(), PanelState::Note { .. }) && self.draft.is_some()
    }

    pub fn gv_panel(&self) -> PanelState {
        if self.selected.is_none() && self.notes.is_empty() {
            return PanelState::NoSession;
        }
        if self.selected.is_none() || self.current() != self.selected {
            return PanelState::NoCurrent;
        }
        let note = self.gv_selected_note();
        PanelState::Note {
            title: note.map_or_else(|| "Notes".to_owned(), Note::label),
            date: note
                .map(|note| note.date.clone())
                .filter(|date| !date.is_empty()),
        }
    }

    pub fn gv_start_new_session(&mut self) {
        self.start_new_session();
    }

    pub fn gv_panel_footer(&mut self) -> Vec<FooterLine> {
        if !matches!(self.gv_panel(), PanelState::Note { .. }) {
            return Vec::new();
        }
        let frame = PaneFrame::new();
        let messages = self.panel_messages(&frame);
        messages.into_plain()
    }
}

pub enum PlanRow {
    Event(EventRow),
    Fight(FightRow),
    Group(GroupRow),
    Scene(SceneRow),
    Many(ManyRow),
}

pub struct EventRow {
    pub kind: crate::timeline::Kind,
    pub id: String,
    pub icon: &'static str,
    pub label: String,
    pub facts: String,
    pub summary: String,
    pub warning: Option<String>,
    pub restores: Option<crate::design::Status<'static>>,
    pub open: bool,
    pub running: bool,
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub saved_fight: Option<String>,
    pub ended: Option<Uuid>,
    pub offer: Option<Box<super::RewardOffer>>,
    pub linked: bool,
    pub reference: Option<String>,
    pub rolls: bool,
    pub details: Option<EventDetails>,
}

pub struct EventDetails {
    pub title: String,
    pub place: String,
    pub fight: bool,
    pub running: bool,
    pub rest: Option<bool>,
    pub journey: bool,
}

pub struct TravelView {
    pub id: String,
    pub length: String,
    pub help: Option<String>,
    pub focus_length: bool,
    pub plan: super::plan::JourneyPlan,
}

pub struct FightRow {
    pub members: Vec<String>,
    pub position: usize,
    pub name: String,
    pub path: String,
    pub id: Uuid,
    pub roster: String,
    pub roster_with_party: Option<String>,
    pub difficulty: Vec<(String, bool)>,
    pub running: bool,
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub open: bool,
    pub day: Option<String>,
}

pub struct GroupRow {
    pub id: Uuid,
    pub join_blocked: Option<&'static str>,
    pub members: Option<Vec<String>>,
    pub position: usize,
    pub name: String,
    pub path: String,
    pub summary: String,
    pub edit_word: &'static str,
    pub joins_fight: bool,
    pub warnings: Vec<String>,
    pub problems: Vec<String>,
    pub refused: Option<String>,
}

impl GroupRow {
    pub fn second(&self) -> String {
        format!("Group · {}", self.summary)
    }
}

pub struct SceneRow {
    pub name: String,
    pub nested: usize,
    pub task: crate::sessions::TaskLine,
    pub slot: (usize, usize),
    pub line: usize,
    pub done: bool,
    pub words: String,
    pub detail: Option<String>,
    pub not_found: bool,
    pub fights: Vec<String>,
    pub logs: Vec<String>,
}

impl FightRow {
    pub fn second(&self, with_party: bool) -> SecondLine {
        if let Some(saved) = self.saved.as_ref().filter(|_| !self.running) {
            return SecondLine::State(saved.state_words(true));
        }
        let roster = match (&self.roster_with_party, with_party) {
            (Some(with_party), true) => with_party.as_str(),
            _ => self.roster.as_str(),
        };
        let mut words = match &self.day {
            Some(day) if roster.is_empty() => day.clone(),
            Some(day) => format!("{day} · {roster}"),
            None => roster.to_owned(),
        };
        let mut strong = Vec::new();
        for (at, (part, is_word)) in self.difficulty.iter().enumerate() {
            let part = if words.is_empty() {
                part.trim_start_matches(" · ").to_owned()
            } else if at == 0 && !part.starts_with(" · ") {
                format!(" · {part}")
            } else {
                part.clone()
            };
            if *is_word {
                strong.push(words.len()..words.len() + part.len());
            }
            words.push_str(&part);
        }
        SecondLine::Words { words, strong }
    }
}

pub enum SecondLine {
    State(String),
    Words {
        words: String,
        strong: Vec<std::ops::Range<usize>>,
    },
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static COMING_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
pub struct Coming {
    pub rows: Vec<ComingItem>,
    pub fault: Option<PlayedFault>,
}

pub use super::plan::PlayedFault;

pub struct ComingItem {
    pub key: String,
    pub row: ComingRow,
}

pub enum ComingRow {
    Continue(ContinueRow),
    Fight(FightRow),
    Group(GroupRow, std::sync::Arc<crate::encounter_run::RunGroup>),
    Many(ManyRow),
}

impl ComingRow {
    pub fn name(&self) -> &str {
        match self {
            Self::Continue(row) => &row.name,
            Self::Fight(row) => &row.name,
            Self::Group(row, _) => &row.name,
            Self::Many(row) => &row.name,
        }
    }
}

pub struct ManyRow {
    pub position: usize,
    pub name: String,
    pub paths: Vec<String>,
    pub group: bool,
}

impl ManyRow {
    pub fn remove_blocked(&self, group_blocked: &Option<String>) -> Option<String> {
        group_blocked.clone().filter(|_| self.group)
    }
}

impl ManyRow {
    pub fn words(&self) -> String {
        format!("{} files match:", self.paths.len())
    }
}

fn many_row(
    position: usize,
    planned: &super::plan::Planned,
    plan: &Plan<'_>,
    group: bool,
) -> ManyRow {
    let paths = match &planned.found {
        Resolved::Many(found) => found
            .iter()
            .map(|target| match *target {
                Target::Fight(at) => plan.fights[at].path.clone(),
                Target::Group(at) => plan.groups[at].path.clone(),
            })
            .collect(),
        Resolved::One(_) | Resolved::None => Vec::new(),
    };
    ManyRow {
        position,
        name: planned.name.clone(),
        paths,
        group,
    }
}

pub struct ContinueRow {
    pub name: String,
    pub second: String,
    pub run: crate::encounter_run::RunTarget,
    pub id: Uuid,
    pub encounter: Option<Uuid>,
}

#[derive(Clone, PartialEq)]
pub(super) struct ComingKey {
    session: Option<Uuid>,
    read: Option<u64>,
    projection: Option<crate::design::memo::Revision>,
    saved_runs: crate::design::memo::Revision,
    open_run: Option<Uuid>,
    arrivals_open: bool,
    open_planned: Option<(usize, String)>,
    refused: Option<(Option<Uuid>, Uuid)>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlanRead(crate::design::memo::Revision);

#[derive(Clone, Copy, Debug)]
pub struct PlanPosition {
    read: PlanRead,
    position: usize,
}

impl PlanRead {
    fn matches(self, projection: &super::plan::PlanProjection) -> bool {
        self.0 == projection.revision
    }

    pub fn at(self, position: usize) -> PlanPosition {
        PlanPosition {
            read: self,
            position,
        }
    }
}

pub struct PlanView {
    pub read: PlanRead,
    pub rows: Vec<(PlanRow, Option<super::RowOrder>)>,
    pub changes: Arc<[super::plan::LogLine]>,
    pub show_changes: bool,
    pub add_blocked: Option<&'static str>,
    pub fight_blocked: Option<String>,
    pub group_blocked: Option<String>,
    pub menus: std::sync::Arc<super::plan::AddNames>,
    pub scene_field: Option<(SceneInput, String)>,
    pub scene_link_error: Option<String>,
    pub scene_focus: bool,
    pub primary_free: bool,
    pub open_run: bool,
    pub fold: Option<(usize, bool)>,
    pub folded: bool,
    pub reveal: Option<String>,
    pub reveal_added: Option<usize>,
    pub reveal_open: Option<String>,
}

pub use super::plan::{AddFile, AddNames, FightCell, SceneInput, log_notice, log_room};

#[derive(Clone, Debug)]
pub enum SceneEdit {
    Words(String),
    LinkFailed(String),
    Add,
    Close,
}

pub enum FightBlockView {
    Fault(Box<plain::PlainLine<()>>),
    Ended {
        cells: Vec<super::plan::FightCell>,
        path: Option<PathBuf>,
        log: Option<Vec<String>>,
    },
}

#[derive(Clone, Debug)]
pub enum SceneCommand {
    Tick,
    Remove,
    Start(usize),
    Log(usize),
}

#[derive(Clone, Debug)]
pub enum PlanAct {
    Add(crate::timeline::Kind),
    PlanRest(&'static str),
    OpenScene,
    Scene(SceneInput, SceneEdit),
    NewFight,
    NewGroup,
    ToggleEvent(String),
    TogglePlanned(PlanPosition, String),
    RemoveEvent(String),
    AddToNotes(String, String),
    StartFight(String),
    Resume(crate::encounter_run::RunTarget),
    ContinueFight(crate::encounter_run::RunTarget),
    DeleteRun(crate::encounter_run::RunTarget),
    RemoveFight(PlanPosition, String),
    EditEncounter(Uuid),
    RemoveGroup(PlanPosition, String),
    EditGroup(String),
    AddToFight(Uuid),
    OnScene(PlanPosition, SceneCommand),
    ShowChanges(bool),
    AddRewards(super::RewardOffer),
    BackToRun,
    ReadEntry(Uuid),
    OpenEventOnTimeline(String),
    RestRuling(String, bool),
    RollForEncounters(String),
    Travel(String, crate::timeline::checks::Act),
    SceneFold(bool),
    FightLog,
    WholeRun(PathBuf),
    Move(super::PlanMove),
}

impl Sessions {
    pub fn gv_plan_count(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> usize {
        let projection = self.plan_projection(book, self.selected, plan, index);
        projection.events_here
            + projection.planned.len()
            + projection.planned_groups.len()
            + projection.scene_count
    }

    pub fn gv_plan(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> PlanView {
        let session = self.selected;
        self.follow_deletion_folder();
        self.scenes.end_what_changed(self.draft.as_ref());
        self.follow_plan_line();
        self.rewards.see(self.draft.as_ref(), session, book);
        let projection = self.plan_projection(book, session, plan, index);
        let scenes_only =
            projection.events_here == 0 && projection.items.len() == projection.scene_count;
        let (folded, fold_line) = if scenes_only {
            (false, false)
        } else {
            self.scene_fold(projection.scene_count)
        };
        let reveal = self.row_reveal.take().map(|(id, _, _)| id);
        let mut reveal_open = None;
        let days = &projection.days;
        let mut rows = Vec::new();
        let movable = &projection.movable;
        let events_move = book.unreadable().is_none();
        let shape = book.shape();
        for &at in shape.of_session(session) {
            let event = &book.events()[at];
            splat_session_records::walks::walked(1);
            let day = days.get(at).copied().unwrap_or(0);
            let label = event.label(day);
            let open = self.open_event.as_ref() == Some(&event.id);
            let status = book.fight_status(event, plan.saved_runs);
            let running = matches!(status, crate::timeline::FightStatus::Live(_));
            let file = match status {
                crate::timeline::FightStatus::Saved(row) => Some(row),
                _ => None,
            };
            let saved = file
                .filter(|row| row.standing == crate::encounter_run::Standing::Unfinished)
                .cloned();
            let ended = file
                .filter(|row| row.standing == crate::encounter_run::Standing::Ended)
                .and_then(|row| row.id);
            let saved_fight = event
                .run
                .and_then(|run| plan.fight_of_run.get(&run))
                .map(|&at| plan.fights[at].path.clone());
            let warning = crate::timeline::time_warning(event).filter(|_| event.run.is_none());
            let own = event.facts("");
            let facts = [
                (event.kind != crate::timeline::Kind::Day && day > 0).then(|| format!("Day {day}")),
                (!own.is_empty()).then_some(own),
                warning.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let summary = if event.run.is_some() {
                status.summary(projection.continues == Some(at))
            } else {
                event.result.trim().to_owned()
            };
            let restores =
                (event.kind == crate::timeline::Kind::LongRest && saved.is_none() && !running)
                    .then(|| crate::timeline::page::long_rest_status(event.restores));
            if open && std::mem::take(&mut self.reveal_event) {
                reveal_open = Some(event.id.clone());
            }
            let details = open.then(|| EventDetails {
                title: event.title.clone(),
                place: event.place.clone(),
                fight: event.run.is_some(),
                running,
                rest: (event.kind == crate::timeline::Kind::LongRest).then_some(event.restores),
                journey: event.run.is_none() && crate::timeline::checks::shown(event),
            });
            let mover = events_move.then(|| (super::Mover::Event(event.id.clone()), label.clone()));
            let row = PlanRow::Event(EventRow {
                kind: event.kind,
                id: event.id.clone(),
                icon: crate::timeline::kind_icon(event.kind),
                label,
                facts,
                summary,
                warning,
                restores,
                open,
                running,
                saved,
                saved_fight,
                ended,
                offer: ended.zip(session).and_then(|(run, note)| {
                    let mut offer = self.plan_offer(note, &event.id, run, book)?;
                    offer.file = file.map(|row| row.target());
                    Some(Box::new(offer))
                }),
                linked: projection.linked.contains(&event.id),
                reference: (!running && event.run.is_none())
                    .then(|| crate::timeline::reference(event, day)),
                rolls: crate::timeline::checks::offered(event, plan.tables),
                details,
            });
            rows.push((row, mover));
        }
        let added = self.scenes.reveal_added.take().is_some_and(|revision| {
            self.draft
                .as_ref()
                .is_some_and(|draft| draft.revision() == revision)
        });
        let mut reveal_added = None;
        use super::plan::PlanItem;
        for &item in &projection.items {
            let (planned, row) = match item {
                PlanItem::Scene { line, slot } => {
                    if folded {
                        continue;
                    }
                    let scene = projection.model.scene(line);
                    let mover = movable.contains(&scene.task.at).then(|| {
                        (
                            super::Mover::Item {
                                at: scene.task.at,
                                line: scene.task.line.clone(),
                            },
                            scene.name.clone(),
                        )
                    });
                    if added {
                        reveal_added = Some(rows.len());
                    }
                    let row = PlanRow::Scene(SceneRow {
                        name: scene.name.clone(),
                        nested: scene.nested,
                        task: scene.task.clone(),
                        slot,
                        line,
                        done: scene.task.done,
                        words: scene.task.words.clone(),
                        detail: scene.detail.clone(),
                        not_found: scene.not_found,
                        fights: scene
                            .fights
                            .iter()
                            .filter(|_| book.open_id().is_none())
                            .map(|(_, label)| label.clone())
                            .collect(),
                        logs: scene
                            .logs
                            .iter()
                            .filter(|_| scene.task.done)
                            .map(|(_, name)| name.clone())
                            .collect(),
                    });
                    rows.push((row, mover));
                    continue;
                }
                PlanItem::Fight(position) => {
                    let planned = &projection.planned[position];
                    (planned, self.planned_line(position, planned, plan, session))
                }
                PlanItem::Group(position) => {
                    let planned = &projection.planned_groups[position];
                    let row =
                        match &planned.found {
                            Resolved::One(Target::Group(at)) => Some(PlanRow::Group(
                                self.group_row(position, &plan.groups[*at], plan, session),
                            )),
                            Resolved::Many(_) => {
                                Some(PlanRow::Many(many_row(position, planned, plan, true)))
                            }
                            Resolved::One(Target::Fight(_)) | Resolved::None => None,
                        };
                    (planned, row)
                }
            };
            if let Some(row) = row {
                if added && planned.at.is_some() {
                    reveal_added = Some(rows.len());
                }
                let mover = planned
                    .at
                    .filter(|at| movable.contains(at))
                    .zip(planned.link.as_ref())
                    .map(|(at, link)| {
                        (
                            super::Mover::Item {
                                at,
                                line: link.words.clone(),
                            },
                            match &row {
                                PlanRow::Fight(fight) => fight.name.clone(),
                                PlanRow::Group(group) => group.name.clone(),
                                _ => planned.name.clone(),
                            },
                        )
                    });
                rows.push((row, mover));
            }
        }
        PlanView {
            read: PlanRead(projection.revision),
            rows: super::plan_order::orders(session, rows),
            changes: Arc::clone(&projection.model.changes),
            show_changes: self.scenes.show_changes,
            add_blocked: book
                .unreadable()
                .is_some()
                .then_some("The timeline file must be repaired first."),
            fight_blocked: plan.blocked.map(str::to_owned),
            group_blocked: plan.group_blocked.map(str::to_owned),
            menus: std::sync::Arc::clone(self.add_names.get_or(plan.fights_revision, || {
                std::sync::Arc::new(super::plan::AddNames::new(plan))
            })),
            scene_field: self
                .scene_drafts
                .field(session)
                .map(|(input, words)| (input, words.to_owned())),
            scene_link_error: self.scenes.link_error.clone(),
            scene_focus: std::mem::take(&mut self.scenes.focus_now),
            primary_free: self.consent == Consent::Closed,
            open_run: book.open_id().is_some(),
            fold: fold_line.then_some((projection.scene_count, folded)),
            folded,
            reveal,
            reveal_added,
            reveal_open,
        }
    }

    fn expanded_row(&self, session: Option<Uuid>) -> Option<&(usize, String)> {
        self.open_planned
            .get(&session.filter(|_| session == self.selected)?)
    }

    fn planned_line(
        &self,
        position: usize,
        planned: &super::plan::Planned,
        plan: &Plan<'_>,
        session: Option<Uuid>,
    ) -> Option<PlanRow> {
        match &planned.found {
            Resolved::One(Target::Fight(at)) => Some(PlanRow::Fight(self.fight_row(
                position,
                &plan.fights[*at],
                plan,
                planned.day.clone(),
                session,
            ))),
            Resolved::Many(_) => Some(PlanRow::Many(many_row(position, planned, plan, false))),
            Resolved::One(Target::Group(_)) | Resolved::None => None,
        }
    }

    fn fight_row(
        &self,
        position: usize,
        fight: &crate::encounters::PlanFight,
        plan: &Plan<'_>,
        day: Option<String>,
        session: Option<Uuid>,
    ) -> FightRow {
        let running = plan.open_encounter == Some(fight.id);
        let saved = fight.saved.clone();
        let open = self
            .expanded_row(session)
            .is_some_and(|(at, path)| *at == position && path == &fight.path);
        FightRow {
            members: if open {
                fight
                    .summary
                    .members
                    .iter()
                    .map(|member| member.words())
                    .collect()
            } else {
                Vec::new()
            },
            position,
            name: fight.name.clone(),
            path: fight.path.clone(),
            id: fight.id,
            roster: crate::difficulty::Summary {
                party: 0,
                members: fight.summary.members.clone(),
                facts: fight.summary.facts.clone(),
            }
            .text(),
            roster_with_party: (fight.summary.party > 0).then(|| fight.summary.text()),
            difficulty: fight.difficulty.parts().unwrap_or_default(),
            running,
            saved,
            open,
            day,
        }
    }

    fn group_row(
        &self,
        position: usize,
        group: &crate::encounter_run::RunGroup,
        plan: &Plan<'_>,
        session: Option<Uuid>,
    ) -> GroupRow {
        let refused = plan
            .group_blocked
            .filter(|_| self.plan_group_refused == Some((session, group.id)))
            .map(str::to_owned);
        let open = self
            .expanded_row(session)
            .is_some_and(|(at, path)| *at == position && path == &group.path);
        GroupRow {
            id: group.id,
            join_blocked: group.blocked_for(plan.arrivals_source),
            members: open.then(|| {
                group
                    .members
                    .iter()
                    .map(|member| format!("{} × {}", member.count, member.entry.name))
                    .collect()
            }),
            position,
            name: group.name.clone(),
            path: group.path.clone(),
            summary: group.summary(),
            edit_word: if group.warnings.is_empty() {
                "Edit"
            } else {
                "Edit group"
            },
            joins_fight: plan.arrivals_open && !group.members.is_empty(),
            warnings: group
                .warnings
                .iter()
                .map(|warning| {
                    crate::design::outcome::fault_words(warning)
                        .as_str()
                        .to_owned()
                })
                .collect(),
            problems: group
                .own_problems()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            refused,
        }
    }

    pub fn gv_played(&mut self) -> Option<Uuid> {
        match self.played_session() {
            super::Played::Session(played) => Some(played),
            _ => None,
        }
    }

    pub(super) fn played_draft(&self, played: Uuid) -> Option<&super::Draft> {
        self.draft
            .as_ref()
            .filter(|_| self.selected == Some(played))
    }

    pub(super) fn load_played_plan(&mut self, played: Uuid) {
        let notes = self.notes.revision();
        if !self
            .played_plan
            .as_ref()
            .is_some_and(|read| read.is(played, notes))
        {
            #[cfg(any(test, feature = "test-support"))]
            COMING_WORK.with(|work| work.set(work.get() + 1));
            let files = self
                .notes
                .iter()
                .find(|note| note.id == played)
                .map(|note| (note.path.clone(), note.also.clone()));
            self.played_reads += 1;
            let reads = self.played_reads;
            let root = self.campaign_root();
            self.played_plan = files.map(|(path, also)| {
                super::plan::PlayedPlan::read(played, notes, (&path, &also, root), reads)
            });
        }
    }

    pub fn gv_coming(
        &mut self,
        played: Uuid,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let session = Some(played);
        let selected = self.played_draft(played).is_some();
        let source = if selected {
            Ok(Some(self.plan_projection(book, session, plan, index)))
        } else {
            self.load_played_plan(played);
            self.played_plan
                .as_mut()
                .map(|read| read.project(book, plan, index))
                .transpose()
        };
        let key = ComingKey {
            session,
            read: (!selected)
                .then(|| {
                    self.played_plan
                        .as_ref()
                        .map(super::plan::PlayedPlan::revision)
                })
                .flatten(),
            projection: source
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|plan| plan.revision),
            saved_runs: plan.saved_runs_revision,
            open_run: book.open_id(),
            arrivals_open: plan.arrivals_open,
            open_planned: self.expanded_row(session).cloned(),
            refused: self.plan_group_refused.filter(|(at, _)| *at == session),
        };
        if let Some((kept, coming)) = &self.coming
            && *kept == key
        {
            return coming.clone();
        }
        #[cfg(any(test, feature = "test-support"))]
        COMING_WORK.with(|work| work.set(work.get() + 1));
        let projection = match source {
            Ok(Some(projection)) => projection,
            Ok(None) => return self.keep_coming(key, Coming::default()),
            Err(fault) => {
                return self.keep_coming(
                    key,
                    Coming {
                        rows: Vec::new(),
                        fault: Some(fault),
                    },
                );
            }
        };
        let mut rows = Vec::new();
        if let Some(event) = projection.continues.and_then(|at| book.events().get(at))
            && let Some(run) = event.run
            && event.run != book.open_id()
        {
            let saved = Resolved::from_matches(plan.saved_runs.with_id(run));
            let row = match saved {
                Resolved::One(saved) => (saved.standing == crate::encounter_run::Standing::Ended)
                    .then(|| {
                        ComingRow::Continue(ContinueRow {
                            name: event.title.clone(),
                            second: crate::timeline::FightStatus::Saved(saved).summary(true),
                            run: saved.target(),
                            id: run,
                            encounter: Some(saved.source).filter(|source| {
                                index.is_some_and(|index| {
                                    index
                                        .position(*source)
                                        .is_some_and(|at| index.items[at].entry.kind == "encounter")
                                })
                            }),
                        })
                    }),
                Resolved::Many(saved) => Some(ComingRow::Many(ManyRow {
                    position: 0,
                    name: event.title.clone(),
                    paths: saved
                        .into_iter()
                        .map(|saved| saved.path.display().to_string())
                        .collect(),
                    group: false,
                })),
                Resolved::None => None,
            };
            if let Some(row) = row {
                rows.push(ComingItem {
                    key: format!("continue-{run}"),
                    row,
                });
            }
        }
        use super::plan::PlanItem;
        for &item in &projection.items {
            let (kind, planned, row) = match item {
                PlanItem::Scene { .. } => continue,
                PlanItem::Fight(position) => {
                    let planned = &projection.planned[position];
                    let row = match self.planned_line(position, planned, plan, session) {
                        Some(PlanRow::Fight(row)) => ComingRow::Fight(row),
                        Some(PlanRow::Many(row)) => ComingRow::Many(row),
                        _ => continue,
                    };
                    ("fight", planned, row)
                }
                PlanItem::Group(position) => {
                    let planned = &projection.planned_groups[position];
                    let row = match &planned.found {
                        Resolved::One(Target::Group(at)) => {
                            let group = &plan.groups[*at];
                            ComingRow::Group(
                                self.group_row(position, group, plan, session),
                                group.clone(),
                            )
                        }
                        Resolved::Many(_) => {
                            ComingRow::Many(many_row(position, planned, plan, true))
                        }
                        Resolved::One(Target::Fight(_)) | Resolved::None => continue,
                    };
                    ("group", planned, row)
                }
            };
            rows.push(ComingItem {
                key: format!("{kind}-{}", planned.name.to_lowercase()),
                row,
            });
        }
        self.keep_coming(key, Coming { rows, fault: None })
    }

    fn keep_coming(
        &mut self,
        key: ComingKey,
        coming: Coming,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let coming = crate::design::memo::Revised::new(std::sync::Arc::new(coming));
        self.coming = Some((key, coming.clone()));
        coming
    }

    pub fn gv_fight_log_open(&self) -> bool {
        self.show_fight_log
    }

    pub fn gv_plan_current(
        &mut self,
        read: PlanRead,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> bool {
        read.matches(&self.plan_projection(book, self.selected, plan, index))
    }

    pub fn gv_fold_measure(
        &mut self,
        folded: bool,
        viewport: f32,
        closed: f32,
        scenes: f32,
    ) -> bool {
        self.note_fold_measure(folded, viewport, closed, scenes)
    }

    pub fn gv_fight_block(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Option<(String, FightBlockView)> {
        let open = self.open_event.clone()?;
        let event = book.events().get(book.position(&open)?)?;
        let run = event.run?;
        if book.open_id() == Some(run) {
            return None;
        }
        self.keep_fight(run, plan);
        let fight = self.fight.as_ref()?;
        let view = match &fight.result {
            Err(fault) => FightBlockView::Fault(Box::new(super::plan::fight_fault_line(fault))),
            Ok(summary) => FightBlockView::Ended {
                cells: super::plan::fight_cells(summary, plan.party),
                path: fight.path(),
                log: self.show_fight_log.then(|| summary.log.clone()),
            },
        };
        Some((open, view))
    }

    pub fn gv_plan_footer(
        &mut self,
        frame: &PaneFrame,
        book: &mut Book,
        plan: &Plan<'_>,
    ) -> Vec<FooterLine> {
        let messages = self.plan_footer_messages(frame, book, plan);
        messages.into_plain()
    }

    pub fn gv_plan_press(&mut self, press: FooterPress, book: &mut Book, plan: &Plan<'_>) {
        if let Some(rewards) = self.plan_footer_press(press, book, plan) {
            self.do_rewards_act(rewards, book, plan);
        }
    }

    pub fn gv_travel(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<TravelView> {
        let open = self.open_event.clone()?;
        let (at, start) = self.journey_start(book, Some(&open));
        let at = at?;
        let event = &book.events()[at];
        if event.run.is_some()
            || !crate::timeline::checks::shown(event)
            || !event.is_in(self.selected)
        {
            return None;
        }
        let length = event.duration.clone();
        let help = crate::timeline::checks::span(start, &length).or_else(|| {
            crate::timeline::read_duration(&length)
                .is_none()
                .then(|| crate::timeline::LENGTH_HELP.to_owned())
        });
        let projection = self.plan_projection(book, self.selected, plan, index);
        let coming = projection
            .planned
            .iter()
            .chain(&projection.planned_groups)
            .filter_map(|planned| planned.found.one().copied())
            .collect();
        Some(TravelView {
            id: open,
            length,
            help,
            focus_length: std::mem::take(&mut self.travel.focus_length),
            plan: super::plan::JourneyPlan {
                targets: plan.targets.clone(),
                coming,
            },
        })
    }

    pub fn gv_event_act(&self) -> Option<crate::design::ResultOrder> {
        self.event_act
    }

    pub fn gv_travel_block(&mut self) -> &mut crate::timeline::checks::State {
        &mut self.travel.block
    }

    pub fn gv_scene_words(&self, input: SceneInput) -> Option<&str> {
        let (current, words) = self.scene_drafts.field(self.selected)?;
        (input == current).then_some(words)
    }

    pub fn gv_plan_act(
        &mut self,
        act: PlanAct,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
        ctx: &StateContext,
    ) {
        use super::plan::{RewardsAct, SceneAct};
        let session = self.selected;
        let resolve = |this: &mut Self, book: &Book, row: PlanPosition| {
            let projection = this.plan_projection(book, session, plan, index);
            row.read
                .matches(&projection)
                .then_some((projection, row.position))
        };
        match act {
            PlanAct::Add(kind) => {
                if book.unreadable().is_some() {
                    return;
                }
                let id = book.add(kind, session);
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.record_plan_add(&id, book, plan.saved_runs);
            }
            PlanAct::PlanRest(words) => {
                self.scene_act(SceneAct::Reminder(words.to_owned()), session);
            }
            PlanAct::OpenScene => {
                if let Some(id) = session {
                    self.scene_drafts.open(id);
                    self.scenes.link_error = None;
                    self.scenes.focus_now = true;
                }
            }
            PlanAct::Scene(input, edit) => {
                let Some(words) = self.gv_scene_words(input) else {
                    return;
                };
                match edit {
                    SceneEdit::Words(words) => {
                        self.scene_drafts.set_words(words);
                        self.scenes.link_error = None;
                    }
                    SceneEdit::LinkFailed(error) => self.scenes.link_error = Some(error),
                    SceneEdit::Add => {
                        let typed = words.trim();
                        if !typed.is_empty() {
                            self.scene_act(SceneAct::Add(typed.to_owned()), session);
                        }
                    }
                    SceneEdit::Close => {
                        self.scene_drafts.park();
                        self.scenes.link_error = None;
                    }
                }
            }
            PlanAct::NewFight => self.wants_new_fight = true,
            PlanAct::NewGroup => {
                self.wants_new_group = true;
                self.group_session = self.selected;
            }
            PlanAct::ToggleEvent(id) => self.toggle_plan_event(id),
            PlanAct::TogglePlanned(row, path) => {
                if let Some(id) = session
                    && let Some((_, position)) = resolve(self, book, row)
                {
                    let row = (position, path);
                    if self.open_planned.insert(id, row.clone()) == Some(row) {
                        self.open_planned.remove(&id);
                    }
                }
            }
            PlanAct::RemoveEvent(id) => self.remove_plan_event(&id, book),
            PlanAct::AddToNotes(link, name) => {
                if session.is_some() {
                    self.add_to_note(&link, name);
                }
            }
            PlanAct::StartFight(path) => self.wants_fight = Some(path),
            PlanAct::Resume(target) => self.wants_resume = Some(target),
            PlanAct::ContinueFight(target) => self.wants_continue = Some(target),
            PlanAct::DeleteRun(target) => {
                if target.id.is_some() && target.id == book.open_id() {
                    self.rename_problem = Some("Close this fight first.".into());
                } else if let Some(campaign) = &self.campaign {
                    match target.verify(plan.saved_runs, plan.run_directory.as_deref(), campaign.id)
                    {
                        Ok(row) => self.delete_plan_run(row),
                        Err(why) => self.rename_problem = Some(why),
                    }
                }
            }
            PlanAct::Move(plan_move) => self.move_plan_row(book, plan_move),
            PlanAct::RemoveFight(row, name) => {
                if let Some((projection, position)) = resolve(self, book, row) {
                    self.remove_planned_fight((position, name), &projection.planned);
                } else {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged, false);
                }
            }
            PlanAct::EditEncounter(id) => self.wants_edit_encounter = Some(id),
            PlanAct::RemoveGroup(row, name) => {
                let Some((projection, position)) = resolve(self, book, row) else {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged, false);
                    return;
                };
                if let Some(row) = projection.planned_groups.get(position) {
                    self.remove_planned_group(name, row, &plan.targets);
                }
            }
            PlanAct::EditGroup(path) => {
                self.wants_group = Some(path);
                self.group_session = self.selected;
            }
            PlanAct::AddToFight(id) => self.wants_arrivals = Some(id),
            PlanAct::ShowChanges(show) => self.scenes.show_changes = show,
            PlanAct::OnScene(row, command) => {
                let Some((projection, line)) = resolve(self, book, row) else {
                    return;
                };
                let Some(scene) = projection.model.scene_at(line) else {
                    return;
                };
                let act = match command {
                    SceneCommand::Tick => SceneAct::Tick(scene.task.clone()),
                    SceneCommand::Remove => {
                        SceneAct::Remove(scene.task.clone(), scene.name.clone())
                    }
                    SceneCommand::Start(at) => {
                        let Some((fight, _)) = scene.fights.get(at) else {
                            return;
                        };
                        SceneAct::StartFight(fight.clone())
                    }
                    SceneCommand::Log(at) => {
                        let Some((id, name)) = scene.logs.get(at) else {
                            return;
                        };
                        SceneAct::AddToLog(
                            *id,
                            name.clone(),
                            super::plan::words_outside_links(&scene.task.words),
                        )
                    }
                };
                self.scene_act(act, session);
            }
            PlanAct::AddRewards(offer) => {
                self.do_rewards_act((RewardsAct::Add(offer), None), book, plan);
            }
            PlanAct::BackToRun => self.wants_back_to_run = true,
            PlanAct::ReadEntry(id) => self.wants_lookup_id = Some(id),
            PlanAct::OpenEventOnTimeline(id) => self.wants_event = Some(id),
            PlanAct::RestRuling(id, restores) => {
                book.set_restores(&id, restores);
            }
            PlanAct::Travel(id, act) => {
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.travel_act(book, session, &id, act, plan);
            }
            PlanAct::SceneFold(folded) => self.press_scene_fold(folded),
            PlanAct::FightLog => self.show_fight_log = !self.show_fight_log,
            PlanAct::WholeRun(path) => self.wants_saved_run = Some(path),
            PlanAct::RollForEncounters(id) => {
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.travel_act(
                    book,
                    session,
                    &id,
                    crate::timeline::checks::Act::Start,
                    plan,
                );
            }
        }
    }
}

pub struct RecordingRow {
    pub path: PathBuf,
    pub title: String,
    pub name: String,
    pub size: Option<String>,
    pub reveal: bool,
    pub state: RecordingState,
    pub sentences: Vec<(String, Option<String>)>,
    pub views: Vec<(u8, &'static str)>,
    pub process_again: Option<Option<String>>,
    pub delete_blocked: Option<&'static str>,
    pub open_audio: bool,
    pub actions: Vec<RecordingChoice>,
    pub reason_link: Option<SettingsLink>,
    pub confirm_again: Option<(String, String)>,
    pub markers: Vec<MarkerRow>,
}

pub enum RecordingState {
    Live(super::RecordingStatus),
    Processing { words: String, cancelling: bool },
    Finished(super::RecordingStatus),
}

pub struct RecordingChoice {
    pub words: &'static str,
    pub kind: plain::ChoiceForm,
    pub blocked: Option<String>,
    pub act: RecordingAct,
}

pub struct MarkerRow {
    pub suggestion: std::sync::Arc<super::Suggestion>,
    pub index: usize,
    pub icon: &'static str,
    pub title: String,
    pub at: Option<String>,
    pub facts: String,
    pub placement: String,
    pub added: Option<String>,
}

#[derive(Clone, Debug)]
pub enum RecordingAct {
    ProcessAgain,
    Delete,
    RecordAgain,
    ChooseInput,
    Process(String),
    OpenSettings(SettingsLink),
    Read(u8),
    AgainNotNow,
    AgainReplace(String),
    Cancel,
    AddMarker(std::sync::Arc<super::Suggestion>),
    ReadMarker(std::sync::Arc<super::Suggestion>),
    OpenEvent(String),
}

pub struct ReadingView {
    pub opened: bool,
    pub audio: Option<PathBuf>,
    pub error: Option<String>,
    pub marker: Option<MarkerLine>,
    pub name: String,
    pub views: Vec<(u8, &'static str)>,
    pub made: u8,
    pub add_to_notes: Option<bool>,
    pub short_of: Option<(u64, u64)>,
    pub draft_note: bool,
    pub part: usize,
    pub times: Vec<String>,
    pub body: std::sync::Arc<str>,
    pub full_text: std::sync::Arc<str>,
}

pub struct MarkerLine {
    pub facts: String,
    pub words: std::sync::Arc<str>,
    pub after: std::sync::Arc<str>,
    pub path: PathBuf,
    pub action: MarkerAction,
}

pub enum MarkerAction {
    Changed,
    Added(String),
    Add(std::sync::Arc<super::Suggestion>),
}

fn made_of(index: u8) -> super::Made {
    match index {
        0 => super::Made::Summary,
        1 => super::Made::Marked,
        2 => super::Made::Review,
        4 => super::Made::First,
        _ => super::Made::Transcript,
    }
}

fn made_index(made: super::Made) -> u8 {
    match made {
        super::Made::Summary => 0,
        super::Made::Marked => 1,
        super::Made::Review => 2,
        super::Made::Transcript => 3,
        super::Made::First => 4,
    }
}

fn recording_views(recording: &super::Recording) -> Vec<(u8, &'static str)> {
    use super::Made;
    [
        (Made::Summary, recording.summary),
        (Made::Marked, recording.marked),
        (Made::Review, recording.review && !recording.check_missing()),
        (Made::First, recording.first),
        (Made::Transcript, recording.transcript),
    ]
    .into_iter()
    .filter_map(|(made, exists)| exists.then_some((made_index(made), made.word())))
    .collect()
}

impl Sessions {
    pub fn gv_recordings_error(&self) -> Option<&str> {
        self.recordings_error.as_deref()
    }

    pub fn gv_retry_recordings(&mut self) {
        self.refresh_recordings();
    }

    pub fn gv_recordings_empty(&self, settings: &ProcessingSettings) -> Option<(String, bool)> {
        if !self.recordings.is_empty() || self.recordings_error.is_some() {
            return None;
        }
        let here = self
            .live
            .as_ref()
            .is_some_and(|live| Some(live.session) == self.selected);
        let reason = self.record_blocked(settings);
        let elsewhere = self.live.as_ref().map(|live| live.label.clone());
        let words = if here {
            "The recorder is starting. Its file appears here in a moment.".to_owned()
        } else if let Some(label) = elsewhere {
            format!("Recording “{label}” now.")
        } else if let Some(reason) = &reason {
            reason.clone()
        } else {
            "Choose Record to start.".to_owned()
        };
        Some((words, !here && self.live.is_none() && reason.is_some()))
    }

    pub fn gv_open_processing_settings(&mut self, link: SettingsLink) {
        self.wants_recording_settings = Some(RecordingDestination::Processing(link));
    }

    pub fn gv_choose_recording_input(&mut self) {
        self.wants_recording_settings = Some(RecordingDestination::Input);
    }

    pub fn gv_reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn gv_recording_rows(
        &mut self,
        settings: &ProcessingSettings,
        book: &Book,
    ) -> Vec<RecordingRow> {
        use plain::ChoiceForm as Kind;
        if self.processed_notice_read_here() {
            self.end_notice();
        }
        let c = crate::design::colors();
        let banner_primary = self.banner_has_primary(settings);
        if self
            .selected
            .is_some_and(|session| self.recording_row_here(session))
        {
            self.saved.owner_changed(&self.of_session(self.selected));
        }
        let reveal = self.reveal_recording.take();
        let recordings = &self.recordings;
        let recovery = self.recording_recovery_row();
        let primary_at = recovery.or_else(|| self.process_row(settings));
        let shape = book.shape();
        let days = &shape.days;
        recordings
            .iter()
            .enumerate()
            .map(|(index, recording)| {
                let primary =
                    primary_at == Some(index) && self.consent == Consent::Closed && !banner_primary;
                let record_again_here = recovery == Some(index);
                let live = self
                    .live
                    .as_ref()
                    .is_some_and(|live| live.recorder.path() == recording.path);
                let length = recording.seconds.map_or_else(
                    || {
                        if recording.path.exists() {
                            "Unknown length"
                        } else {
                            "Audio removed"
                        }
                        .to_owned()
                    },
                    super::spoken_length,
                );
                let size = (!live).then(|| {
                    if recording.path.exists() {
                        format!("{length} · {}", super::file_size(recording.bytes))
                    } else {
                        "Audio removed".to_owned()
                    }
                });
                let job_here = self
                    .processing
                    .job()
                    .filter(|(job, _)| job.recording == recording.path);
                let stored = &recording.status;
                let missing_input = settings.input_missing()
                    || stored.as_ref().is_some_and(|words| {
                        words.to_lowercase().contains(super::MISSING_INPUT_ERROR)
                    });
                let one = |icon, word, color| {
                    super::RecordingStatus::one(crate::design::Status { icon, word, color })
                };
                let state = if live {
                    RecordingState::Live(self.recording_status().unwrap_or_else(super::RecordingStatus::live))
                } else if let Some((job, _)) = job_here {
                    RecordingState::Processing {
                        words: format!("Processing · {}", job.progress.words()),
                        cancelling: job.cancelling(),
                    }
                } else {
                    let status = if let Some(words) = stored.as_deref() {
                        if words.starts_with("Failed") {
                            one(crate::design::icons::ERROR, "Failed", c.result.error)
                        } else if words.starts_with(super::PROCESSING_CANCELLED) {
                            one(crate::design::icons::WARN, "Cancelled", c.result.warning)
                        } else if recording.bytes == 0 || !recording.path.exists() {
                            one(crate::design::icons::ERROR, "Audio missing", c.result.error)
                        } else {
                            one(crate::design::icons::INFO, "Stopped by itself", c.muted)
                        }
                    } else if !recording.path.exists() {
                        one(crate::design::icons::WARN, "Files kept", c.result.warning)
                    } else if recording.warning.is_some() {
                        super::RecordingStatus::one(super::processed_warning())
                    } else if recording.summary {
                        super::RecordingStatus::one(super::processed_clean())
                    } else if recording.transcript {
                        one(crate::design::icons::DRAFT, "Partly processed", c.muted)
                    } else {
                        one(crate::design::icons::DOCUMENT, "Not processed", c.muted)
                    };
                    RecordingState::Finished(status)
                };
                let finished = matches!(state, RecordingState::Finished(_));
                let block = self.processing_blocked(&recording.path, recording.audio, recording.summary, settings);
                let mut sentences = Vec::new();
                let stalled = self.live.as_ref().filter(|rec| live && rec.recorder.stalled());
                if let Some(rec) = stalled {
                    sentences.push((
                        format!(
                            "Splat stopped saving audio after {}. What was saved is kept. {}",
                            super::spoken_length(rec.recorder.seconds()),
                            settings.ready_recorder().err().unwrap_or("Record again starts a new file.")
                        ),
                        None,
                    ));
                }
                let stalled = stalled.is_some();
                if let Some(words) = stored.as_ref().filter(|_| finished) {
                    let hover = words
                        .strip_prefix("Stopped by itself:")
                        .filter(|said| super::plain_recorder_words(said).is_some())
                        .map(super::recorder_said);
                    let detail = super::recording_detail(words, missing_input, record_again_here);
                    let detail = if block.is_some() || recording.summary {
                        crate::processing::without_retry_advice(&detail)
                    } else {
                        detail
                    };
                    let detail = detail.strip_prefix("Stopped by itself: ").map_or_else(
                        || detail.clone(),
                        |reason| format!("Reason: {reason}"),
                    );
                    sentences.push((detail, hover));
                }
                if let Some(warning) = recording.warning.as_ref().filter(|_| finished) {
                    sentences.push((warning.clone(), None));
                }
                let views = recording_views(recording);
                let busy = self.recorder_may_write(&recording.path) || job_here.is_some();
                let stopped_by_itself = stored
                    .as_ref()
                    .is_some_and(|words| words.starts_with("Stopped by itself:"));
                let mut actions = Vec::new();
                if record_again_here && (stalled || finished && stopped_by_itself) {
                    let blocked = if stalled {
                        settings.ready_recorder().err().map(str::to_owned)
                    } else {
                        self.record_blocked(settings)
                    };
                    let choose = missing_input || stalled && blocked.is_some();
                    if choose {
                        actions.push(RecordingChoice {
                            words: "Choose an input",
                            kind: if primary { Kind::Primary } else { Kind::Choice },
                            blocked: None,
                            act: RecordingAct::ChooseInput,
                        });
                    }
                    if !stalled || blocked.is_none() {
                        actions.push(RecordingChoice {
                            words: "Record again",
                            kind: if primary && !choose && blocked.is_none() { Kind::Primary } else { Kind::Choice },
                            blocked,
                            act: RecordingAct::RecordAgain,
                        });
                    }
                }
                let reason = block.as_ref().map(ProcessBlock::words);
                if finished && !recording.summary {
                    let label = if recording.transcript
                        || recording.status.as_ref().is_some_and(|words| {
                            words.starts_with("Failed") || words.starts_with("Processing cancelled")
                        }) {
                        "Continue processing"
                    } else {
                        "Process"
                    };
                    let quiet = !primary
                        || stalled
                        || (stopped_by_itself && record_again_here)
                        || reason.is_some();
                    let disclosure = super::recording_destination(settings, recording.audio, true);
                    actions.push(RecordingChoice {
                        words: label,
                        kind: if quiet { Kind::Choice } else { Kind::Primary },
                        blocked: reason.clone(),
                        act: RecordingAct::Process(disclosure),
                    });
                }
                let reason_link = block.and_then(ProcessBlock::settings_link);
                let confirm_again = self
                    .confirm_again
                    .as_ref()
                    .filter(|replace| replace.recording() == recording.path)
                    .map(|replace| {
                        let gone = if replace.to_trash() {
                            "A review or warning that the new result does not have goes to the Trash."
                        } else {
                            "This disk has no Trash, so a review or warning that the new result does not have is deleted for good. You cannot undo this."
                        };
                        let destination = super::processing_llm(settings);
                        let words = format!(
                            "This sends the raw transcript and {RECORDED_CONTEXT} from the current draft to {destination} for two passes. The audio is not sent again. It replaces the summary, first pass, final transcript and review. {gone} Events you added stay on the Timeline."
                        );
                        (words, destination)
                    });
                let markers = recording
                    .markers
                    .iter()
                    .map(|suggestion| {
                        let marker = &suggestion.source.marker;
                        let added = book.suggested_event(&suggestion.source).map(|event| event.id.clone());
                        let placement = added.as_ref().map_or_else(String::new, |id| {
                            let at = book.position(id);
                            let before = at.and_then(|at| at.checked_sub(1));
                            before.map_or_else(
                                || "First on the Timeline".to_owned(),
                                |before| {
                                    format!("After {}", book.events()[before].label(days[before]))
                                },
                            )
                        });
                        MarkerRow {
                            index: suggestion.index,
                            suggestion: suggestion.clone(),
                            icon: crate::timeline::kind_icon(marker.kind),
                            title: suggestion.title.clone(),
                            at: (!marker.at.is_empty()).then(|| marker.at.clone()),
                            facts: suggestion.facts.clone(),
                            placement,
                            added,
                        }
                    })
                    .collect();
                RecordingRow {
                    path: recording.path.clone(),
                    title: recording.title.clone(),
                    name: recording.name.clone(),
                    size,
                    reveal: reveal.as_ref() == Some(&recording.path),
                    state,
                    sentences,
                    views,
                    process_again: recording.summary.then_some(reason),
                    open_audio: self.can_open_audio(&recording.path),
                    delete_blocked: busy.then_some("This recording is in use."),
                    actions,
                    reason_link,
                    confirm_again,
                    markers,
                }
            })
            .collect()
    }

    pub fn gv_recording_act(
        &mut self,
        path: &std::path::Path,
        act: RecordingAct,
        settings: &ProcessingSettings,
        book: &mut Book,
        ctx: &StateContext,
    ) {
        if matches!(act, RecordingAct::Delete | RecordingAct::ProcessAgain)
            && !self.require_idle_recording(path)
        {
            return;
        }
        let Some(recording) = self
            .recordings
            .iter()
            .find(|recording| recording.path == path)
            .cloned()
        else {
            return;
        };
        let session = self.selected;
        match act {
            RecordingAct::ProcessAgain => {
                self.confirm_again = Some(crate::processing::Replace::of(&recording.path));
            }
            RecordingAct::Delete => {
                self.confirm_delete = Some(crate::sessions::RecordingShown::of(&recording.path));
            }
            RecordingAct::RecordAgain => {
                if let Some(session) = session
                    && self
                        .recording_recovery_row()
                        .is_some_and(|at| self.recordings[at].path == path)
                    && let Err(error) = self.record_again(settings, session, ctx)
                {
                    self.say(crate::design::Tone::Error, error, None);
                }
            }
            RecordingAct::ChooseInput => self.gv_choose_recording_input(),
            RecordingAct::Process(destination) => {
                self.confirm_again = None;
                if let Some(session) = session
                    && destination == super::recording_destination(settings, recording.audio, true)
                {
                    self.process_recording(
                        ctx,
                        (session, path),
                        settings,
                        book,
                        recording.audio,
                        None,
                    );
                }
            }
            RecordingAct::AgainReplace(destination) => {
                if let Some(session) = session
                    && destination == super::processing_llm(settings)
                    && let Some(replace) = self
                        .confirm_again
                        .take()
                        .filter(|replace| replace.recording() == path)
                {
                    self.process_recording(
                        ctx,
                        (session, path),
                        settings,
                        book,
                        crate::processing::AudioPlan::TranscriptOnly,
                        Some(replace),
                    );
                }
            }
            RecordingAct::OpenSettings(link) => {
                self.gv_open_processing_settings(link);
            }
            RecordingAct::Read(made) => self.open_reading(&recording, made_of(made), None),
            RecordingAct::AgainNotNow => self.confirm_again = None,
            RecordingAct::Cancel => {
                if let Some((job, _)) = self.processing.job() {
                    job.cancel();
                }
            }
            RecordingAct::AddMarker(ref suggestion) | RecordingAct::ReadMarker(ref suggestion) => {
                let Some(text) = suggestion.current_text(&recording) else {
                    self.refresh_recordings();
                    if self.reading.is_none() {
                        self.say(
                            crate::design::Tone::Warning,
                            "The recording changed. Read its events again.".to_owned(),
                            None,
                        );
                    }
                    return;
                };
                if matches!(act, RecordingAct::ReadMarker(_)) {
                    self.open_reading(
                        &recording,
                        suggestion.made,
                        Some((suggestion.clone(), text)),
                    );
                } else if book.unreadable().is_none()
                    && book.add_marker(
                        &suggestion.source,
                        Self::session_name(&self.notes, Some(suggestion.source.session)).as_deref(),
                    )
                {
                    self.event_act = book.acts.newest_first().next().map(|act| act.id);
                    book.save();
                }
            }
            RecordingAct::OpenEvent(id) => self.wants_event = Some(id),
        }
    }

    pub fn gv_reading_view(&mut self, book: &Book) -> Option<ReadingView> {
        let path = self.reading.as_ref()?.recording.clone();
        let audio = self.can_open_audio(&path).then(|| path.clone());
        let recordings = &self.recordings;
        let reading = self.reading.as_mut()?;
        let views = recordings
            .iter()
            .find(|recording| recording.path == path)
            .map(recording_views)
            .unwrap_or_default();
        let opened = reading
            .shown
            .as_ref()
            .is_none_or(|shown| shown.part != reading.part);
        if opened {
            reading.shown = Some(super::ShownPart::of(reading));
        }
        let shown = reading.shown.as_ref()?;
        let marker = shown.line.as_ref().map(|line| {
            let suggestion = &line.suggestion;
            let listed = recordings
                .iter()
                .any(|recording| recording.path == path && suggestion.listed(recording));
            let action = if !listed {
                MarkerAction::Changed
            } else if let Some(event) = book.suggested_event(&suggestion.source) {
                MarkerAction::Added(event.id.clone())
            } else {
                MarkerAction::Add(suggestion.clone())
            };
            let marker = &suggestion.source.marker;
            MarkerLine {
                facts: [&marker.at, &marker.place, &marker.duration]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" · "),
                words: line.words.clone(),
                after: line.after.clone(),
                path: path.clone(),
                action,
            }
        });
        let add_to_notes = reading.summary.as_deref().map(|summary| {
            self.draft
                .as_ref()
                .is_some_and(|draft| draft.body.as_str().contains(summary.trim()))
        });
        Some(ReadingView {
            audio,
            opened: opened && !std::mem::take(&mut reading.resumed),
            error: reading.error.clone(),
            marker,
            name: reading.name.clone(),
            views,
            made: made_index(reading.made),
            add_to_notes,
            short_of: reading.short_of,
            draft_note: matches!(
                reading.made,
                super::Made::Summary
                    | super::Made::Marked
                    | super::Made::Review
                    | super::Made::First
            ),
            part: reading.part,
            times: reading.parts.iter().map(|(time, _)| time.clone()).collect(),
            body: shown.body.clone(),
            full_text: reading.full_text.clone(),
        })
    }

    pub fn gv_close_reading(&mut self) {
        self.reading = None;
    }

    pub fn gv_read_made(&mut self, made: u8) {
        let Some(previous) = self.reading.take() else {
            return;
        };
        let Some(recording) = self
            .recordings
            .iter()
            .find(|recording| recording.path == previous.recording)
            .cloned()
        else {
            self.reading = Some(previous);
            return;
        };
        let time = super::part_seconds(&previous.parts[previous.part].0);
        self.open_reading(&recording, made_of(made), None);
        let Some(next) = &mut self.reading else {
            return;
        };
        next.places = previous.places;
        if previous.error.is_none() {
            next.places[usize::from(made_index(previous.made))] = Some(super::ReadingPlace {
                revision: previous.revision,
                part: previous.part,
                marker: previous.marker,
            });
        }
        let saved = &mut next.places[usize::from(made_index(next.made))];
        if let Some(place) = saved.take().filter(|place| place.revision == next.revision) {
            next.part = place.part;
            next.marker = place.marker;
            next.resumed = true;
        } else if let Some(time) = time {
            next.part = next
                .parts
                .iter()
                .enumerate()
                .filter_map(|(part, (at, _))| Some((super::part_seconds(at)?.abs_diff(time), part)))
                .min()
                .map_or(0, |(_, part)| part);
        }
    }

    pub fn gv_go_to_match(&mut self, byte: usize) -> Option<(PathBuf, std::ops::Range<usize>)> {
        let reading = self.reading.as_mut()?;
        let (part, offset) = super::part_at(&reading.parts, byte)?;
        if !reading.parts[part].1.is_char_boundary(offset) {
            return None;
        }
        reading.part = part;
        reading.resumed = false;
        reading.shown = None;
        reading.marker = reading
            .marker_ranges
            .iter()
            .enumerate()
            .find_map(|(nth, range)| {
                if !range.contains(&byte) {
                    return None;
                }
                let suggestion = self
                    .recordings
                    .iter()
                    .find(|row| row.path == reading.recording)?
                    .markers
                    .iter()
                    .find(|s| {
                        s.made == reading.made && s.revision == reading.revision && s.nth == nth
                    })?;
                Some(super::ReadingMarker {
                    suggestion: suggestion.clone(),
                    part,
                    offset: offset.checked_sub(byte - range.start)?,
                })
            });
        if reading.marker.is_some() {
            return None;
        }
        let shown = super::ShownPart::of(reading);
        let at = super::ShownPart::offset(&reading.parts[part].1, shown.body.len(), offset);
        let end = at + shown.body.get(at..)?.chars().next()?.len_utf8();
        reading.shown = Some(shown);
        Some((reading.made.path(&reading.recording), at..end))
    }

    pub fn gv_read_part(&mut self, part: usize) {
        if let Some(reading) = &mut self.reading
            && part < reading.parts.len()
        {
            reading.part = part;
        }
    }

    pub fn gv_summary_to_notes(&mut self) {
        let Some(summary) = self
            .reading
            .as_ref()
            .and_then(|reading| reading.summary.clone())
        else {
            return;
        };
        let _ = self.add_to_note(&summary, "Recording summary".to_owned());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_add_to_note(&mut self, words: &str) -> bool {
        self.add_to_note(words, "Recording summary".to_owned())
    }

    pub fn gv_confirm_delete(&self) -> Option<(String, String)> {
        let shown = self.confirm_delete.as_ref()?;
        let session = self
            .gv_selected_note()
            .map_or_else(|| "this session".into(), Note::label);
        let title = crate::sessions::recording_title(&shown.path);
        Some((format!("{session} · {title}"), shown.contents()))
    }

    pub fn gv_delete_to_trash(&self) -> bool {
        self.confirm_delete
            .as_ref()
            .is_some_and(|shown| shown.bin.is_trash())
    }

    pub fn gv_keep_recording(&mut self) {
        self.confirm_delete = None;
    }

    pub fn gv_delete_recording(&mut self) {
        let Some(shown) = self.confirm_delete.take() else {
            return;
        };
        let path = shown.path.clone();
        if !self.require_idle_recording(&path) {
            return;
        }
        self.reading = None;
        let deleted = crate::sessions::delete_recording(&shown);
        if deleted.summary_removed {
            self.move_processing(ProcessingMove::SummaryRemoved(&path));
        }
        if deleted.stopped.is_none() && matches!(path.try_exists(), Ok(false)) {
            self.clear_retry(&path);
        }
        self.notices.record(super::kept::PageNotice {
            page: self.page(),
            session: self.selected,
            tone: deleted.tone(),
            words: deleted.brief(),
            files: (!deleted.gone.is_empty()).then(|| deleted.words()),
            arrived: false,
        });
        self.refresh_recordings();
    }
}

pub struct TemplateRow {
    pub editable: bool,
    pub name: String,
    pub kind: &'static str,
    pub selected: bool,
}

pub struct TemplateView {
    pub name: String,
    pub file: Option<(PathBuf, Snapshot, DraftState, TemplateDelete)>,
    pub built_in: Option<&'static str>,
    pub fault: Option<String>,
}

impl Sessions {
    pub fn gv_template_rows(&self) -> Vec<TemplateRow> {
        self.templates
            .iter()
            .map(|template| TemplateRow {
                editable: template.path.is_some() && template.body.is_ok(),
                name: template.name.clone(),
                kind: if template.body.is_err() {
                    "Cannot read"
                } else if template.path.is_some() {
                    "Campaign"
                } else {
                    "Built-in"
                },
                selected: self.new_template.is_none()
                    && self.template.as_deref() == Some(template.name.as_str()),
            })
            .collect()
    }

    pub fn gv_templates_list_only(&self) -> bool {
        self.templates_list_only
    }

    pub fn gv_set_templates_list_only(&mut self, only: bool) {
        self.templates_list_only = only;
    }

    pub fn gv_choose_template(&mut self, name: &str) {
        self.templates_list_only = false;
        self.select_template(name);
        self.leave_template_name();
    }

    pub fn leave_template_name(&mut self) {
        if let Some(name) = self.new_template.take().filter(|name| !name.is_empty()) {
            self.other_template = Some(name);
        }
        self.template_error = None;
    }

    pub fn gv_retry_templates(&mut self) {
        if let Some(folder) = &self.folder {
            self.templates = crate::sessions::list_templates(folder);
            if self.gv_templates_shown()
                && self.template_draft.is_none()
                && let Some(name) = self.template.clone()
            {
                self.select_template(&name);
            }
        }
    }

    pub fn gv_template(&mut self) -> Option<TemplateView> {
        if self.template.is_none()
            && let Some(first) = self.templates.first().map(|t| t.name.clone())
        {
            self.select_template(&first);
        }
        let name = self.template.as_ref()?;
        let choice = self
            .templates
            .iter()
            .find(|template| &template.name == name);
        let built_in = crate::sessions::BUILT_IN_TEMPLATES
            .iter()
            .find(|(other, _)| *other == name)
            .map(|(_, words)| *words);
        let file = self.template_draft.as_ref().map(|draft| {
            (
                draft.path.clone(),
                draft.body.snapshot(),
                draft.state.clone(),
                TemplateDelete::new(name, &draft.path, TemplateRead::Draft(draft.revision())),
            )
        });
        Some(TemplateView {
            name: name.clone(),
            built_in: built_in
                .filter(|_| file.is_none() && choice.is_some_and(|t| t.path.is_none())),
            fault: choice.and_then(|t| t.body.as_ref().err().cloned()),
            file,
        })
    }

    fn change_template<T>(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut splat_content_ui::note_draft::NoteBody) -> T,
    ) -> Option<(T, Snapshot)> {
        let draft = self
            .template_draft
            .as_mut()
            .filter(|draft| draft.path == path)?;
        let before = draft.body.revision();
        let result = change(&mut draft.body);
        if draft.body.revision() != before {
            draft.edited();
            self.deleted_templates
                .owner_changed(&super::kept::Template {
                    root: self.folder.clone().unwrap_or_default(),
                    path: draft.path.clone(),
                });
        }
        Some((result, draft.body.snapshot()))
    }

    pub fn gv_template_edit(
        &mut self,
        path: &Path,
        base: BodyRevision,
        edit: Edit,
    ) -> Option<(Applied, Snapshot)> {
        self.change_template(path, |body| body.edit(base, edit))
    }

    pub fn gv_template_step(&mut self, path: &Path, back: bool) -> Option<Snapshot> {
        self.change_template(path, |body| body.step(back))
            .map(|(_, now)| now)
    }

    pub fn gv_save_template(&mut self) {
        if !self.modal
            && let Some(draft) = &mut self.template_draft
        {
            draft.save();
        }
    }

    pub fn gv_customize_template(&mut self) {
        if let Some(index) = self
            .template
            .as_ref()
            .and_then(|name| self.templates.iter().position(|t| &t.name == name))
        {
            self.customize_template(index);
        }
    }

    pub fn gv_template_delete(&self, name: &str) -> Option<TemplateDelete> {
        let template = self.templates.iter().find(|t| t.name == name)?;
        let path = template.path.as_ref()?;
        let read = match &self.template_draft {
            Some(draft) if draft.path == *path => TemplateRead::Draft(draft.revision()),
            _ => TemplateRead::Listed(template.body.as_ref().ok()?.source.clone()),
        };
        Some(TemplateDelete::new(name, path, read))
    }

    pub fn gv_new_template_name(&self) -> Option<&str> {
        self.new_template.as_deref().filter(|_| {
            !self
                .template_draft
                .as_ref()
                .is_some_and(super::Draft::needs_attention)
        })
    }

    pub fn gv_set_new_template_name(&mut self, name: &str) {
        if let Some(words) = &mut self.new_template {
            name.clone_into(words);
        }
    }

    pub fn gv_create_template(&mut self) {
        let Some(name) = self.new_template.clone() else {
            return;
        };
        if !name.trim().is_empty() && self.create_new_template(&name) {
            self.new_template = None;
        }
    }

    pub fn gv_cancel_new_template(&mut self) {
        self.new_template = None;
        self.template_error = None;
    }

    pub fn gv_deleted_footer(&self, frame: &PaneFrame) -> Vec<FooterLine> {
        self.deleted_messages(frame).into_plain()
    }

    pub fn gv_deleted_press(&mut self, press: FooterPress) {
        self.deleted_press(press);
    }

    pub fn gv_template_list_footer(&self, frame: &PaneFrame) -> Vec<FooterLine> {
        let messages = self.list_messages(frame);
        messages.into_plain()
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    /// Round 30 review F4 of PR 400: every warning of the session note that the banner shows on
    /// any page names its note, with its cause: the conflict, the missing note, the discarded
    /// and missing note, and the failed save. A template's warning (no name) keeps `This note`.
    /// The banner's data (`draft_warning`).
    #[test]
    fn a_session_note_warning_names_its_note_in_every_state() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Session 1 - Ash.md");
        std::fs::write(&path, "---\nsession_id: 1\n---\n# Ash\n").unwrap();
        const NAME: &str = "Session 1: Ash on the Road";
        // A conflict holds the bytes it followed: this draft's file as it read it.
        let conflict = {
            let mut draft = super::super::Draft::without_id(&path).unwrap();
            draft.conflict_with_followed();
            draft.state.clone()
        };
        let shows = |state: DraftState, discarded: bool, name: Option<&str>, words: &str| {
            let mut draft = super::super::Draft::without_id(&path).unwrap();
            draft.state = state;
            if discarded {
                draft.discard();
                draft.state = DraftState::MISSING;
            }
            let said: Vec<String> = draft_warning(&draft, name, name.is_none())
                .into_iter()
                .map(|message| message.words)
                .collect();
            let named = said.iter().any(|said| said.contains(words));
            let unnamed = said
                .iter()
                .any(|said| said.contains("This note ") || said.contains("This file "));
            (named, unnamed)
        };
        for (state, discarded, cause) in [
            (
                conflict.clone(),
                false,
                "The note of Session 1: Ash on the Road changed on disk.",
            ),
            (
                DraftState::MISSING,
                false,
                "The note of Session 1: Ash on the Road is gone from the folder.",
            ),
            (
                DraftState::MISSING,
                true,
                "The note of Session 1: Ash on the Road is gone from the folder.",
            ),
            (
                DraftState::Failed(splat_content_ui::note_draft::Failure::Write(
                    "Not saved. The disk is full.".to_owned(),
                )),
                false,
                "The note of Session 1: Ash on the Road was not saved. The disk is full.",
            ),
        ] {
            let (named, unnamed) = shows(state.clone(), discarded, Some(NAME), cause);
            assert!(
                named && !unnamed,
                "{state:?} (discarded {discarded}) names its note: {cause}"
            );
        }
        let (named, unnamed) = shows(
            conflict,
            false,
            None,
            "Template “Session 1 - Ash” changed on disk.",
        );
        assert!(named && !unnamed, "a conflict names its template");
        assert!(
            shows(
                DraftState::Failed(splat_content_ui::note_draft::Failure::Write(
                    "Not saved. The disk is full.".to_owned()
                )),
                false,
                None,
                "Template “Session 1 - Ash” was not saved. The disk is full."
            )
            .0
        );
    }
}
