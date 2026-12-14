//! Toolkit-free views and actions for the GPUI Session page (`src/gui/pages/sessions/`).
//! Actions shared with the rest of Sessions live in `page.rs`.
use super::plan::Target;
use super::{
    AlertKind, Consent, DraftState, Form, Note, Panel, Plan, ProcessingSettings, RECORDED_CONTEXT,
    SessionAct, Sessions, Template, View, form_reason,
};
use crate::design::CreateReasons as _;
use crate::design::outcome::{PaneFrame, Press, plain};
use crate::resolved::Resolved;
use crate::state_context::StateContext;
use crate::timeline::Book;
use crate::timeline::EventDisplay as _;
use splat_campaign::file_batch::Print;
use splat_content_ui::note_editor::FreshLine;
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Joining, Snapshot};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// The New session form or the fields edited in place in the notebook.
pub struct FormView {
    pub editing: Option<Uuid>,
    pub number: String,
    pub title: String,
    pub date: String,
    pub template: String,
    pub error: Option<String>,
    /// Why Create waits, in its words.
    pub reason: Option<&'static str>,
    pub changed: bool,
    /// `Will create Session 1.md`, once nothing blocks Create.
    pub preview: Option<String>,
    /// Ask for the keyboard in the title (once).
    pub focus_title: bool,
}

/// Which of the form's words the DM changed.
#[derive(Clone, Copy, Debug)]
pub enum FormField {
    Number,
    Title,
    Date,
    Template,
}

/// A press in a message footer (`design::outcome::Press`): it carries a kept line's ticket.
pub type FooterPress = Press<SessionAct>;

/// One footer line, in the footer's order (`design::outcome::plain`).
pub type FooterLine = plain::PlainLine<SessionAct>;

/// One row of the session list.
#[derive(Clone)]
pub struct ListRow {
    pub id: Uuid,
    pub title: String,
    /// The note's file name, when another row has the same title and date.
    pub file: Option<String>,
    /// The second line starts with the date, followed by any recording and session state.
    pub detail: String,
    pub excerpt: Option<String>,
    /// The state's icon, word and colour (a live recording, a processed result), if any.
    pub state: Option<super::RecordingStatus>,
    pub current: bool,
    pub selected: bool,
    /// Its note has work that is not saved (`Sessions::unsaved_note`).
    pub unsaved: bool,
    /// The full words of a short state, for the row's name and hover.
    pub spoken: Option<String>,
}

/// What the session list was made for: the notes, their searched words and the search.
#[derive(Clone, PartialEq)]
pub struct ListKey {
    notes: crate::design::memo::Revision,
    words: u64,
    search: String,
}

/// The session list as rows (#1092): the shown notes in the list's order, and the notes that
/// share their label and date with another. Made once per change of the notes, their words or
/// the search (`Sessions::gv_list`); a frame makes only the rows in view from it
/// (`Sessions::gv_list_row`).
pub struct ListModel {
    /// The shown notes' places in the notes, rising.
    rows: Vec<usize>,
    /// Only displayed body hits need an excerpt. Keep each once per query and scan.
    excerpts: Vec<std::cell::OnceCell<Option<String>>>,
    query: String,
    /// The notes whose label and date another note has too: each one's file name shows.
    twins: std::sync::Arc<std::collections::HashSet<Uuid>>,
    /// The search has words and no note holds them.
    pub nothing_found: bool,
    /// Which build of the list this is: each build has a new one, so a place in one list
    /// (the keyboard's row) is never taken for a place in the next.
    pub made: u64,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times this thread made the session list's model or its rows (tests).
    pub static LIST_MADE: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

impl ListModel {
    /// How many rows the list shows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Each open title picker borrows the same two indexes as the session list.
pub struct Titles {
    places: Arc<std::collections::HashMap<Uuid, usize>>,
    twins: Arc<std::collections::HashSet<Uuid>>,
}

impl Titles {
    pub fn place(&self, id: Uuid) -> Option<usize> {
        self.places.get(&id).copied()
    }

    /// No filter takes no allocation. A filter visits only the folder index's matches.
    pub fn matching(&self, sessions: &Sessions, words: &str) -> Option<Vec<usize>> {
        let ids = sessions.folder_read.search(words)?;
        let mut rows: Vec<_> = ids.into_iter().filter_map(|id| self.place(id)).collect();
        rows.sort_unstable();
        Some(rows)
    }

    /// An equal title and date need a path, even if the files share a name.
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
    // The session list.

    /// The session list's search words.
    pub fn gv_list_search(&self) -> &str {
        &self.list_search
    }

    /// The DM typed in the session list's search.
    pub fn gv_set_list_search(&mut self, words: &str) {
        words.clone_into(&mut self.list_search);
    }

    /// The session list as rows, made again only when the notes, their words or the search
    /// changed. The search reads the folder's word index (`SessionFolder::search`), never a
    /// note.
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

    /// The next visible note, or the previous one at the end of the filtered list.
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

    /// Both title pickers share the list's order and the index of ambiguous titles.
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

    /// Where each note's id is in the notes, made once per change of them.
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

    /// The destination for new events (`current`), by the map of ids: O(1) on a frame.
    pub fn gv_list_playing(&mut self) -> Option<Uuid> {
        if self.destination().flatten().is_some() {
            self.note_places();
        }
        self.current()
    }

    /// The row of the list `model` at `row` (from `gv_list`), as `list_pane` words it;
    /// `current` from `gv_list_playing`.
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

    /// The list's row of the open session, if the list shows it.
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

    /// Jump only after the selected note has accepted the switch. Its live
    /// draft can differ from the words indexed at the previous folder scan.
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

    /// The session of the list's row `row`.
    pub fn gv_list_id(&self, model: &ListModel, row: usize) -> Option<Uuid> {
        Some(self.notes.get(*model.rows.get(row)?)?.id)
    }

    // The page and its header.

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

    /// The revision used by the session id index (`note_places`).
    pub fn gv_notes_revision(&self) -> crate::design::memo::Revision {
        self.notes.revision()
    }

    pub fn gv_templates(&self) -> &[Template] {
        &self.templates
    }

    pub fn gv_selected(&self) -> Option<Uuid> {
        self.selected
    }

    /// Prefer the page’s shared index. An action can also run before the first frame.
    pub fn gv_selected_note(&self) -> Option<&Note> {
        let id = self.selected?;
        if let Some(places) = self.ids.get(self.notes.revision()) {
            return self.notes.get(*places.get(&id)?);
        }
        #[cfg(any(test, feature = "test-support"))]
        super::NOTE_SCANS.with(|scans| scans.set(scans.get() + 1));
        self.notes.iter().find(|note| note.id == id)
    }

    /// The note of session `id`, by the map of ids made once per change of the notes: O(1) on a
    /// frame with no change. The first note with the id wins, as in `gv_selected_note`.
    pub fn gv_note_of(&mut self, id: Uuid) -> Option<&Note> {
        let at = *self.note_places().get(&id)?;
        self.notes.get(at)
    }

    /// A file that needs a decision takes the pane first. A locally saved
    /// form behind it comes back when the DM resolves the file.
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

    /// Other sessions wait until the DM chooses what to keep of the open note.
    pub fn gv_locked(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(super::Draft::needs_attention)
    }

    /// Only details for the open note can share its page.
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

    /// The header's `New template`.
    pub fn gv_new_template(&mut self) {
        self.templates_list_only = false;
        if self.new_template.is_none() {
            self.new_template = Some(self.other_template.take().unwrap_or_default());
        }
        self.template_error = None;
    }

    /// The words of the page that replaces everything while the folder cannot be used.
    pub fn gv_folder_fault(&self) -> String {
        self.folder_error.as_ref().map_or_else(
            || "The session folder is not available.".to_owned(),
            |fault| String::from(fault.clone()),
        )
    }

    /// The page's notice ends when the DM moves to another session or view (`show`).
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

    // The form.

    pub fn gv_form(&mut self) -> Option<FormView> {
        let focus_title = self
            .focus_form
            .take_if(|field| matches!(field, FormField::Title))
            .is_some();
        let form = self.form.as_ref()?;
        let reason = form_reason(form, &self.templates).map(|reason| reason.words());
        let preview = match (&form.editing, &self.folder, form.session_number()) {
            (None, Some(folder), Some(number)) => {
                let path = super::super::note_path(folder, number, &form.title);
                let shown = path.strip_prefix(folder).unwrap_or(&path);
                Some(format!("Will create {}", shown.display()))
            }
            _ => None,
        };
        Some(FormView {
            changed: form.changed(),
            editing: form.editing.as_ref().map(|note| note.id),
            number: form.number.clone(),
            title: form.title.clone(),
            date: form.date.clone(),
            template: form.template.clone(),
            error: form.error.clone(),
            reason,
            preview,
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

    pub fn gv_form_create(&mut self) {
        if let Some(form) = self.form.take() {
            self.form = self.press_create(form);
        }
    }

    /// The notebook keeps its date in the draft toolbar while the number and
    /// title are edited in the header. Only the clicked field takes focus.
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
            // Never hide pending title or number changes behind a date-only Save.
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

    /// The pencil beside the draft title edits this session's number and title.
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

    // The list.

    /// One note's row of the list; `twin`: another note has its label and date.
    fn list_row(&self, note: &Note, twin: bool, current: Option<Uuid>) -> ListRow {
        // Counted inside the row: its note, and each recording alert it reads (at most one of
        // each kind is kept, `alerts`).
        #[cfg(any(test, feature = "test-support"))]
        LIST_MADE.with(|made| {
            let (models, rows) = made.get();
            made.set((models, rows + 1 + self.alerts.len()));
        });
        let live = self.live.as_ref().map(|live| live.session);
        let job = self.job.as_ref().map(|(_, session)| *session);
        let result = self.processed_session;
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
        let warned = state.is_none() && result == Some(note.id) && self.job_warned;
        let clean = state.is_none() && result == Some(note.id) && !warned;
        let state = if warned {
            Some(super::RecordingStatus::one(crate::design::Status {
                word: "Processed",
                ..super::processed_warning()
            }))
        } else if clean {
            Some(super::RecordingStatus::one(super::processed_clean()))
        } else {
            state
        };
        let spoken = if warned {
            Some(super::processed_warning().word.to_owned())
        } else if clean {
            Some(super::processed_clean().word.to_owned())
        } else {
            None
        };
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

    /// A press on a row of the list.
    pub fn gv_choose(&mut self, id: Uuid) {
        self.leave_form();
        self.select(Some(id));
    }

    // The session pane.

    pub fn gv_recording_count(&self) -> usize {
        self.recordings.len()
    }

    /// The menu reads the snapshot's headings only when it opens.
    pub fn gv_note_outline(&self) -> Option<(Snapshot, usize)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.word_count()))
    }

    /// Jump to a heading in the draft, once, in the editor on this page.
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

    /// The DM has chosen a place in the note. A pending rewards jump gives way.
    pub fn gv_cancel_note_jump(&mut self) {
        self.caret_to_show = None;
    }

    /// Make the open note's writes fail with OS error `code` (`None`: write again).
    #[cfg(any(test, feature = "test-support"))]
    pub fn gv_fail_note_writes(&mut self, code: Option<i32>) {
        if let Some(draft) = &mut self.draft {
            draft.failing_write = code;
        }
    }

    /// The note's draft state, while a draft is open.
    pub fn gv_draft_state(&self) -> Option<&DraftState> {
        self.draft.as_ref().map(|draft| &draft.state)
    }

    /// The open draft's file name, for the header of a note whose file is gone.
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

    /// The note status beside `Details` (`note_save_status`).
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

    /// The session page's own footer (`session_messages`), as plain lines.
    pub fn gv_session_footer(
        &mut self,
        settings: &ProcessingSettings,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Vec<FooterLine> {
        let Some(note) = self.gv_selected_note().cloned() else {
            return Vec::new();
        };
        let frame = PaneFrame::new();
        let messages = self.session_messages(&frame, settings, book, plan, &note);
        messages.into_plain()
    }

    /// The footer of a pane whose body is the draft's editor (`draft_messages`).
    pub fn gv_draft_footer(&mut self, template: bool) -> Vec<FooterLine> {
        let frame = PaneFrame::new();
        let messages = self.draft_messages(&frame, template);
        messages.into_plain()
    }
}

/// The record control beside the title (`record_control`).
pub enum RecordControl {
    /// `Stop recording`, named for its session when it is another's.
    Stop { name: String },
    /// `Record` and why it waits.
    Record { blocked: Option<String> },
}

/// The recording choices belong to these sessions, fight and microphone.
/// A later press cannot approve a switch it did not show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRequest {
    pub session: Uuid,
    pub switch_from: Option<Uuid>,
    pub fight: Option<Uuid>,
    input: Option<String>,
}

/// The record line under the title.
pub enum RecordLine {
    None,
    /// This session's live recording: its state, time and what it hears.
    Live {
        status: super::RecordingStatus,
        /// The state and its time, in the state's colours.
        words: String,
        /// What it hears, muted.
        detail: String,
        /// Silent for a minute: offer the input check.
        silent: bool,
    },
    /// The step before recording: what it records, and the choices.
    Confirm {
        words: String,
        tone: crate::design::Tone,
        play_this_one: bool,
        request: RecordRequest,
        storage: String,
    },
}

/// The Last time line.
pub struct LastTimeView {
    pub id: Uuid,
    pub label: String,
    /// The first written line of what happened.
    pub preview: String,
    /// The whole words, for hover.
    pub full: String,
    /// A short description of the additions and the full detail, or why Carry over waits.
    pub carry: Option<Result<(String, String), String>>,
}

/// The one extra session being read. The folder's print changes even for an edit
/// that changed neither a title nor the set of words held in the search index.
#[derive(Default)]
pub enum Comparison {
    #[default]
    Empty,
    Read(Print, Arc<str>),
    Failed(Print, u64),
}

impl Sessions {
    /// Reuse Last time when it has these bytes. Never display another file under
    /// the chosen title when sync replaces the file between the scan and the read.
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

    /// The previous note, read at the same time as the carry-over offer.
    pub fn gv_previous_body(&self) -> Option<(&str, Arc<str>)> {
        let (owner, last) = self.last_time.as_ref()?;
        if Some(*owner) != self.selected {
            return None;
        }
        let last = last.as_ref()?;
        Some((&last.label, last.body.clone()))
    }

    /// The record control's state now (`record_control`).
    pub fn gv_record_control(&self, settings: &ProcessingSettings) -> RecordControl {
        if let Some(live) = &self.live {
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

    /// `Record`: the step before recording.
    pub fn gv_ask_to_record(&mut self) {
        self.consent = Consent::Requested;
    }

    pub fn gv_consent_requested(&self) -> bool {
        self.consent == Consent::Requested
    }

    /// The popover owns Escape and outside presses. Focus its action just once per opening.
    pub fn gv_record_popup(&mut self, open: bool) -> bool {
        let opening = open && self.consent != Consent::Shown;
        self.consent = if open {
            Consent::Shown
        } else {
            Consent::Closed
        };
        opening
    }

    /// The record line's state now.
    pub fn gv_record_line(&mut self, settings: &ProcessingSettings) -> RecordLine {
        use crate::recording::Health;
        if let Some(live) = self.live.as_ref() {
            let time = super::clock(live.recorder.seconds());
            let status = self.recording_status();
            return match (live.recorder.health(), status) {
                (_, None) => RecordLine::None,
                (health, Some(status)) => {
                    let word = match health {
                        Health::Starting => "Waiting for sound",
                        Health::Stalled | Health::Stopped(_) => "Check the microphone",
                        Health::Silent => "Silent for over a minute",
                        _ if live.recorder.heard_just_now() => "Hearing sound",
                        _ => "Quiet",
                    };
                    let silent = *health == Health::Silent;
                    RecordLine::Live {
                        status,
                        words: if silent {
                            status.word.to_owned()
                        } else {
                            format!("{} {time}", status.word)
                        },
                        detail: if Some(live.session) != self.selected {
                            format!("{} · {word}", live.label)
                        } else if silent {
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
        let microphone = request.input.as_deref().unwrap_or("system default");
        RecordLine::Confirm {
            words: format!(
                "{other} Tell everyone first. Microphone: {microphone}. Audio stays in Recordings until you choose Process."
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
        let owner = if self.run_open {
            self.run_destination()
        } else {
            self.explicit_play()
        };
        Some(RecordRequest {
            session,
            switch_from: owner.filter(|id| *id != session),
            fight: self.open_run_id.filter(|_| self.run_open),
            input: settings.input().map(str::to_owned),
        })
    }

    /// Check the actual owner and recorder again before taking either recording choice.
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

    /// A retry for another session must go through the same switch as Record.
    fn record_again(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
        ctx: &StateContext,
    ) -> Result<(), String> {
        if let Some(live) = &self.live {
            if live.session == session
                && matches!(
                    live.recorder.health(),
                    crate::recording::Health::Stalled | crate::recording::Health::Stopped(_)
                )
            {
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

    /// The record line's `Not now`.
    pub fn gv_not_now(&mut self) {
        self.consent = Consent::Closed;
    }

    /// The Last time line, read once for each selection (`see_last_time`).
    /// Nothing while a group being assembled here needs the height.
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

    /// The Last time line's link: the session before.
    pub fn gv_open_session(&mut self, id: Uuid) {
        self.select(Some(id));
    }

    /// `Carry over`.
    pub fn gv_carry_over(&mut self, previous: Uuid, plan: &Plan<'_>, book: &Book) {
        if let Some(session) = self.selected {
            self.carry_over(session, previous, plan, book);
        }
    }

    /// A group is being assembled in this session's plan: it takes the plan's place.
    pub fn gv_editing_group_here(&self, group_open: bool) -> bool {
        group_open
            && self.group_session.is_some()
            && self.group_session == self.selected
            && self.agenda_open()
    }

    /// The fight (or the group, when `group`) in `file`, chosen in an Add menu, joins the plan by
    /// a link that names that file and nothing else (`plan::plan_link_to`), decided against the
    /// newest lists (`plan`). `Err`: nothing was written, and why, for the menu to show.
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

/// What a press in the session banner does (`draft_warning`).
#[derive(Clone, Debug)]
pub enum BannerAct {
    StalledRecord,
    StalledOpen,
    StalledStop,
    /// The exact recording and disclosure seen by the DM.
    AlertRetry {
        path: PathBuf,
        destination: String,
        settings_link: Option<(String, Option<crate::processing::settings::KeyTarget>)>,
    },
    /// An alert's choice, by its index in the alerts.
    AlertInput(usize),
    AlertRecord(usize),
    AlertOpen(usize),
    AlertDismiss(usize),
    /// The notice that arrived by itself: its close icon.
    NoticeDismiss,
    /// `Make <file> a separate session`.
    Separate(PathBuf),
    /// The exact Markdown shown on the draft side of the comparison.
    CopyDraft(BodyRevision),
    /// The note's warning's choices; `true` for the template's.
    Draft {
        template: bool,
        revision: u64,
        act: super::DraftAct,
    },
}

/// One banner message: its tone, words, the recorder's own words on hover, and its choices.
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

/// Another session's live recording, as the banner's status line says it.
pub struct OtherRecording {
    pub status: super::RecordingStatus,
    pub words: String,
    pub detail: String,
}

/// The banner: another recording's line, then its messages in order.
pub struct Banner {
    pub other: Option<OtherRecording>,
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

/// The draft's warning as data (`draft_warning`).
fn draft_warning(draft: &super::Draft, name: Option<&str>, template: bool) -> Vec<BannerMessage> {
    use super::{DraftAct, Dropped};
    use crate::design::Tone;
    use plain::ChoiceForm as Kind;
    let words = |text: &str| {
        if template && matches!(draft.state, DraftState::Failed(_)) {
            let name = draft.path.file_stem().unwrap_or_default().to_string_lossy();
            format!(
                "Template “{name}” was not saved. {}",
                text.strip_prefix("Not saved. ").unwrap_or(text)
            )
        } else {
            super::owned_words(name, text)
        }
    };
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
            let mut choices = Vec::new();
            if !template {
                choices.push(choice(
                    "Copy my draft",
                    Kind::Choice,
                    BannerAct::CopyDraft(draft.body.revision()),
                ));
            }
            choices.extend([
                choice(
                    "Overwrite with my draft",
                    Kind::Choice,
                    act(DraftAct::Overwrite),
                ),
                choice(
                    "Reload and lose my draft",
                    Kind::Lose,
                    act(DraftAct::Reload),
                ),
            ]);
            Some((
                Tone::Warning,
                words(if template {
                    "This note changed on disk. Your draft is safe until you choose. Other sessions open after that."
                } else {
                    "This note changed on disk. Keep writing in your local draft. Choose before you open another session."
                }),
                choices,
            ))
        }
        DraftState::Missing { .. } if matches!(draft.dropped, Some(Dropped::Discarded { .. })) => {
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
        DraftState::Failed(error) => Some((
            Tone::Error,
            words(error),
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
    /// The session banner, or `None` when it has nothing to say.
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
                choices.push(choice("Record again", record, BannerAct::StalledRecord));
                format!(
                    "The recording of “{}” stopped saving audio. The first {} are kept. Record again starts a new file.",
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
            let missing_input = alert.kind == AlertKind::Stopped
                && (settings.input_missing() || alert.missing_input());
            let words = if alert.kind == AlertKind::Stopped {
                let recovery = if self.folder_missing() {
                    "Check the session folder before recording again."
                } else {
                    super::recording_recovery(missing_input)
                };
                format!("{} {recovery}", alert.words)
            } else {
                alert.words.clone()
            };
            let audio_gone = alert
                .retry
                .as_ref()
                .is_some_and(|retry| !retry.path.exists());
            let words = if audio_gone {
                crate::processing::without_retry_advice(&words)
            } else if let Some(retry) = &alert.retry
                && Some(alert.session) != self.selected
            {
                // The retry for another session names it, even while this one has its own job.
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
                    BannerAct::AlertInput(index),
                ));
            }
            if let Some(retry) = &alert.retry {
                let destination = if audio_gone {
                    String::new()
                } else {
                    super::recording_destination(settings, retry.audio)
                };
                let label = if Some(alert.session) == self.selected {
                    "Continue processing".to_owned()
                } else {
                    retry.label.clone()
                };
                let blocked = self.retry_blocked(&retry.path, retry.audio, settings);
                let mut choice = choice(
                    &label,
                    kind(Primary::Retry),
                    BannerAct::AlertRetry {
                        path: retry.path.clone(),
                        destination,
                        settings_link: settings_link(settings, retry.audio, &blocked),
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
                    BannerAct::AlertOpen(index),
                ));
            }
            choices.push(choice(
                crate::design::outcome::DISMISS_NAME,
                Kind::Dismiss,
                BannerAct::AlertDismiss(index),
            ));
            messages.push(BannerMessage {
                tone: Tone::Error,
                words,
                hover: alert.said.clone(),
                choices,
            });
        }
        // What arrived on its own.
        let notes = self.notebook_visible();
        let other = if notes && self.other_recording_shown() {
            self.live
                .as_ref()
                .zip(self.recording_status())
                .map(|(live, status)| OtherRecording {
                    status,
                    words: format!("{} {}", status.word, super::clock(live.recorder.seconds())),
                    detail: format!(" in {}", live.label),
                })
        } else {
            None
        };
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
                        BannerAct::Separate(copy.clone()),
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
        if let Some(draft) = self.draft.as_ref().filter(|draft| draft.needs_attention()) {
            messages.extend(draft_warning(draft, self.note_name().as_deref(), false));
        }
        if self.on_page
            && self.view == View::Templates
            && let Some(draft) = self
                .template_draft
                .as_ref()
                .filter(|draft| draft.needs_attention())
        {
            messages.extend(draft_warning(draft, None, true));
        }
        Some(Banner { other, messages })
    }

    /// A press on a warning or notice. Only Copy returns words for the clipboard.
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
            BannerAct::StalledOpen => open = self.live.as_ref().map(|live| live.session),
            BannerAct::StalledStop => self.gv_stop_recording(ctx),
            BannerAct::AlertInput(_) => self.wants_recording_input = true,
            BannerAct::AlertRetry {
                path, destination, ..
            } => {
                let pending = self.alerts.iter_mut().find_map(|alert| {
                    let retry = alert.retry.as_mut()?;
                    (retry.path == path).then_some((alert.session, retry))
                });
                if let Some((session, retry)) = pending {
                    retry.audio = crate::processing::AudioPlan::read(&path);
                    let approved = retry.audio;
                    if destination == super::recording_destination(settings, approved)
                        && self.retry_blocked(&path, approved, settings).is_none()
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
            BannerAct::AlertOpen(index) => open = self.alerts.get(index).map(|alert| alert.session),
            BannerAct::AlertDismiss(index) => {
                if index < self.alerts.len() {
                    self.alerts.remove(index);
                }
            }
            BannerAct::NoticeDismiss => self.end_notice(),
            BannerAct::Separate(copy) => match crate::sessions::new_identity(&copy) {
                Ok(undo) => {
                    self.separate.record(super::kept::Separate {
                        page: self.page(),
                        undo,
                    });
                    self.refresh();
                }
                Err(error) => self.say(crate::design::Tone::Error, error, None),
            },
            BannerAct::CopyDraft(revision) => {
                return self
                    .gv_note_snapshot()
                    .filter(|note| note.revision == revision);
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
        if let Some(session) = open {
            self.wants_sessions_page = true;
            self.view = View::Notes;
            self.leave_form();
            self.set_panel(super::PanelState::Open(Panel::Recordings));
            if Some(session) != self.selected {
                self.select(Some(session));
            }
        }
        None
    }
}

/// The preview revision follows the draft, the plan and the files shown in embeds.
pub type NotePreviews = crate::design::memo::Revised<std::sync::Arc<[NotePreview]>>;

/// A replacement drawn over part of the session note. Ranges are in the original
/// draft. The editor can reveal that range, but never writes the preview to it.
#[derive(Clone, Debug)]
pub struct NotePreview {
    pub range: std::ops::Range<usize>,
    pub content: PreviewContent,
}

#[derive(Clone, Debug)]
pub enum PreviewContent {
    Hidden,
    /// Hide the heading until the DM edits it or the blanks below it.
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

/// Where an embed's `From` link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedFrom {
    /// A session's note: the session opens.
    Session(Uuid),
    /// Another note, by its id: it opens as a note link to that id does, the note the embed
    /// showed even when another note takes its name later.
    Note(Uuid),
}

/// The rule of the first key after a step of the run: after a step of the run, the DM's next
/// words in that note start a paragraph of their own. When the first key typed is at the end of
/// a line that has words, the page puts a blank line before it. That break is part of the DM's
/// typing: it is in the same Undo step as the words typed with it (`Joining::NewThought`), and
/// Undo removes it with them. A key that is itself a line break needs none: Enter in a list
/// (`markdown_keys`) starts with its line break too, so the list goes on with no break before it.
/// `None`: the edit is recorded as typed.
fn new_thought(words: &str, edit: &Edit) -> Option<Edit> {
    // The last cell of a row can end at the newline. Keep typing in it.
    let Edit::Replace {
        cell: false,
        range,
        text,
        before,
        after,
        joining,
    } = edit
    else {
        return None;
    };
    let at = range.start;
    let ends_words = range.is_empty()
        && !text.is_empty()
        && !text.starts_with('\n')
        && words.is_char_boundary(at)
        && !words[..at].is_empty()
        && !words[..at].ends_with('\n')
        && words[at..].chars().next().is_none_or(|c| c == '\n');
    // The break goes in at `at`, before the typed words: the caret after them moves with it.
    let brk = splat_content_ui::note_editor::history::Change { at, old: 0, new: 2 };
    ends_words.then(|| Edit::Replace {
        cell: false,
        range: range.clone(),
        text: format!("\n\n{text}"),
        before: *before,
        after: brk.kept(*after),
        joining: if *joining == Joining::Alone || text.contains('\n') {
            Joining::Alone
        } else {
            Joining::NewThought
        },
    })
}

impl Sessions {
    /// Explicit play lasts for this window. Do not change the date of the note.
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

    /// What a view of the note follows: the draft's snapshot (its words, revision and log).
    pub fn gv_note_snapshot(&self) -> Option<Snapshot> {
        Some(self.draft.as_ref()?.body.snapshot())
    }

    /// Reading the live heading must leave another session's editor and Undo alone.
    pub fn gv_played_snapshot(&mut self, played: Uuid) -> Option<Snapshot> {
        if self.gv_explicit_play() != Some(played) {
            return None;
        }
        if self.use_played_draft(played) {
            return (!self.gv_conflict())
                .then(|| self.gv_note_snapshot())
                .flatten();
        }
        self.played_plan.as_mut()?.snapshot()
    }

    /// A body revision names exactly one draft, whether it is a session or a template.
    pub fn gv_can_undo_link(&self, base: BodyRevision) -> bool {
        self.draft
            .iter()
            .chain(&self.template_draft)
            .any(|draft| draft.can_undo_link(base))
    }

    /// The note's words, for tests, from where `view` starts in them: both page editors and a tile
    /// from the note's start (a tile's window is its section's, read in the tile); the Notes
    /// panel's from where its part starts (`notes_part_start`: what it shows while its caret is
    /// in the part).
    pub fn gv_note_words(&self, view: &crate::sessions::NoteView) -> Option<String> {
        let words = self.gv_note_snapshot()?.words;
        let start = match view {
            crate::sessions::NoteView::Page | crate::sessions::NoteView::Left => 0,
            crate::sessions::NoteView::Panel => crate::sessions::notes_part_start(&words),
        };
        Some(words[start..].to_owned())
    }

    /// The DM's edit in a view of the note, in bytes of the whole note, from a view whose words
    /// are revision `base`: what the draft did (`None` with no draft). An edit from older words
    /// is carried to the words now, never dropped. The one place a DM's edit reaches the draft,
    /// one `edit` per key. After a step of the run (in this note, nothing written since), the
    /// first words typed at the end of a line of words start a paragraph of their own: the edit
    /// itself takes the break before its words (`new_thought`), so one Ctrl+Z takes back both.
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

    /// Ctrl+Z (`back`) or Ctrl+Y in a view of the note: a step of the note's one typing history,
    /// whichever view asks. False when there was none.
    pub fn gv_note_step(&mut self, back: bool) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        let stepped = draft.body.step(back);
        if stepped.is_none() {
            return false;
        }
        self.break_before_words = None;
        draft.edited();
        true
    }

    /// The note of the session being played, open as the draft, by its session: a view of it
    /// (a DM screen tile) opens it, as Ctrl+J does for the Notes panel. `None` while no
    /// session's note is played, or while the open note holds words that could not be saved:
    /// they stay on Sessions, and nothing else opens. While a view composes in the open note,
    /// that note (`draft_held`).
    pub fn gv_open_played(&mut self) -> Option<Uuid> {
        // A view composes in the open note: it stays the one open, and the views follow the
        // session played when the composition ends (`draft_held`).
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

    /// The session whose note a DM screen tile's editor holds a composition in, found once per
    /// frame by the page (`screen::poll`): that note stays open until it ends (`draft_held`).
    pub fn gv_composing(&mut self, session: Option<Uuid>) {
        self.composing_view = session;
    }

    /// A group's editor opened in this session's plan from outside it (the DM screen's
    /// encounter tile): the plan shows it as its own link's press would.
    pub fn gv_group_opened(&mut self) {
        self.plan_group_refused = None;
        self.group_session = self.selected;
        self.show_group_plan();
    }

    /// The headings of the open note's words now (`NoteBody::headings`: read once per change
    /// of the words), with the snapshot they are of.
    pub fn gv_note_headings(
        &self,
    ) -> Option<(Snapshot, std::sync::Arc<crate::sessions::Headings>)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.headings()))
    }

    /// The app's own write of the whole note, in bytes of the whole note, the caret after it at
    /// `caret` (a DM screen tile's write).
    pub fn gv_note_own(&mut self, words: String, caret: usize) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if draft.body.own_words(words, Some((caret..caret, false))) {
            draft.edited();
        }
        self.break_before_words = None;
    }

    /// The open note's words set whole, as the DM's typing would leave them (tests): an own
    /// write, which the draft saves after its pause as it saves typing.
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

    /// Ctrl+S in the note: save now.
    pub fn gv_save_note(&mut self) {
        if !self.modal
            && let Some(draft) = &mut self.draft
        {
            draft.save();
        }
    }

    /// A place another act wrote to (the plan's rewards), for the page's note editor to bring
    /// into view, focus or not, once: a byte of the whole note. `None` when nothing waits, in
    /// another view (left editor, Notes panel or DM screen tile), and when the note changed
    /// since the write (the place is the draft's, `Place`).
    pub fn gv_take_caret_to_show(&mut self, view: &crate::sessions::NoteView) -> Option<usize> {
        // The jump is the page's note editor's, beside the plan that wrote it. Another view
        // never takes it: the DM types there where they left off.
        if !matches!(view, crate::sessions::NoteView::Page) {
            return None;
        }
        let (session, place) = self.caret_to_show.take()?;
        let draft = self.draft.as_ref()?;
        // Its own note, as the write left it: else the place is another's, or gone.
        if Some(session) != self.selected {
            return None;
        }
        Some(draft.body.read(&place)?.start)
    }

    /// Give the editor a line for prep or play. Focus changes no draft bytes.
    pub fn gv_take_focus(&mut self) -> Option<FreshLine> {
        let body = &self.draft.as_ref()?.body;
        let line = match self.focus_notes.take()? {
            super::NoteLine::Play => crate::sessions::fresh_line_in_note(body.as_str()),
            super::NoteLine::Created(revision) => {
                if body.revision() != revision {
                    return None;
                }
                crate::sessions::new_note_line(
                    body.as_str(),
                    &body.headings(),
                    self.gv_selected_note()?,
                    self.campaign_name(),
                )
            }
        };
        // The DM asked for the keyboard. This caret wins over a rewards jump.
        self.caret_to_show = None;
        self.break_before_words = None;
        Some(line)
    }

    /// The editor inserts words from Amount only on the draft revision it shows.
    /// A pending edit waits one frame. Words for another draft end unread.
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

    /// The DM moved the note's caret (a key or a press, `NoteEditor::on_move`): a new thought
    /// that waits after a step of the run ends there. A move before the step ends nothing.
    pub fn gv_caret_moved(&mut self) {
        self.break_before_words = None;
    }

    /// An open event can include travel checks or a played fight's log.
    pub fn gv_event_open(&self) -> bool {
        self.open_event.is_some()
    }

    /// Expanding scenes and events gives its first Add action the keyboard once.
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

    /// Reuse previews until the source, plan, play state or an embed changes.
    pub fn gv_note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        plan: &Plan<'_>,
        beside: bool,
    ) -> Option<NotePreviews> {
        let model = self.plan_model(index, plan);
        self.note_previews(index, &model, plan, beside)
    }

    /// An embed's `From` link to a note: that note opens in Lookup, by its id.
    pub fn gv_open_entry(&mut self, id: Uuid) {
        self.wants_lookup_id = Some(id);
    }

    /// The editor supplies its file. Plans and templates have no enclosing note.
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

    /// A note link pressed in an embed, by where it goes (`Destination`), as the reader of its
    /// words found it: an event opens in the Timeline, a link that names nothing says so, and
    /// anything else opens in Lookup.
    pub fn gv_open_destination(&mut self, to: &crate::lookup::card::Destination) {
        use crate::lookup::card::Destination;
        match to {
            Destination::Timeline(id) => self.wants_event = Some(id.clone()),
            Destination::Nothing { words } => self.no_entry_named(words),
            to => self.wants_destination = Some(to.clone()),
        }
    }

    /// The version that stopped the save, the local draft and the file's words.
    pub fn gv_conflict_texts(&self) -> Option<(u64, Arc<str>, Arc<str>)> {
        let draft = self.draft.as_ref()?;
        let DraftState::Conflict { seen_at, words, .. } = &draft.state else {
            return None;
        };
        Some((*seen_at, draft.body.shared(), words.clone()))
    }
}

/// The Notes panel's head.
pub enum PanelState {
    /// No session yet: `New session` in place of the editor.
    NoSession,
    /// New events go to no session.
    NoCurrent,
    /// The note, with its title and date.
    Note { title: String, date: Option<String> },
}

impl Sessions {
    /// The open draft takes words even while a conflict blocks writes to the file.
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

    /// The panel's `New session`, from anywhere.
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

/// Session events come first, then fights, scenes and groups in note order.
/// Groups mentioned only outside the plan come last.
pub enum PlanRow {
    Event(EventRow),
    Fight(FightRow),
    Group(GroupRow),
    Scene(SceneRow),
    /// A planned fight's or group's line that names several files.
    Many(ManyRow),
}

pub struct EventRow {
    pub kind: crate::timeline::Kind,
    pub id: String,
    pub icon: &'static str,
    pub label: String,
    /// The second line's facts, the same places on every kind's row: the day (a Day row's own
    /// name says it), then the event's kind when titled, its length and its place, and the part
    /// of them that is a warning (`warning`: a length the clock cannot count).
    pub facts: String,
    /// The second line's state, after the facts: the open run's state (a link back to it), a
    /// paused run's, a played fight's, else the event's result.
    pub summary: String,
    pub warning: Option<String>,
    /// A long rest's ruling: whether it restores, as a status after the summary.
    pub restores: Option<crate::design::Status<'static>>,
    pub open: bool,
    /// Its fight runs now: the summary leads back to the run.
    pub running: bool,
    /// A paused run to resume, and the fight it was started from.
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub saved_fight: Option<String>,
    /// An ended fight's run, whose rewards the row offers.
    pub ended: Option<Uuid>,
    /// Its rewards are in the note.
    pub listed: bool,
    /// The note links it (`In notes`).
    pub linked: bool,
    /// `Add to notes`: the link it adds.
    pub reference: Option<String>,
    /// `Roll for encounters` is offered (a journey with marked tables).
    pub rolls: bool,
    /// The open row's details: the fight's lines, or the event's fields.
    pub details: Option<EventDetails>,
}

/// An open event's details (a simple form of the plan's open row).
pub struct EventDetails {
    pub title: String,
    pub place: String,
    /// A played fight's lines, as the Timeline says them.
    pub fight: Option<String>,
    /// A played fight's run: its block (`gv_fight_block`) shows how it ended. `None` while it
    /// runs (then `fight` says so).
    pub run: Option<Uuid>,
    /// The fight runs now: its final HP show when it ends.
    pub running: bool,
    /// A long rest's ruling can be set here.
    pub rest: Option<bool>,
    /// A journey: its encounter checks come first, under its row (`travel_block`).
    pub journey: bool,
}

/// The open journey's checks block in the plan (`Sessions::travel_block`): where it starts on the
/// clock, **How long** as the DM typed it with its help, whether that field takes the keyboard,
/// and what a check result can offer to this session's plan.
pub struct TravelView {
    pub id: String,
    pub index: usize,
    pub start: Option<u64>,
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
    /// The roster's words, then the difficulty's parts (`true`: the word, shown strong).
    pub roster: String,
    /// The roster with the party's size first (`5 party · …`), when the party has members: the
    /// line keeps it while the row has room for it.
    pub roster_with_party: Option<String>,
    pub difficulty: Vec<(String, bool)>,
    pub running: bool,
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub open: bool,
    /// The day it is played on, when its plan line came from a journey's check (`Day 2 of
    /// Road to the ford`).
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
    /// The DM pressed its name while an unsaved draft refuses the open: why.
    pub refused: Option<String>,
}

impl GroupRow {
    /// Its second line, the plan's and the encounter tile's: `Group ·` and its members, so a
    /// group with no act does not read as a fight whose act is missing.
    pub fn second(&self) -> String {
        format!("Group · {}", self.summary)
    }
}

pub struct SceneRow {
    pub task: crate::sessions::TaskLine,
    pub slot: (usize, usize),
    pub line: usize,
    pub done: bool,
    pub words: String,
    pub detail: Option<String>,
    pub not_found: bool,
    /// `Start fight` with its NPC or creature, while no run is open.
    pub start: Option<String>,
    /// A done scene's `Add to Log`.
    pub log: bool,
}

impl FightRow {
    /// The row's second line (the plan's and the encounter tile's): a paused run's state, or
    /// the facts in the plan rows' order, the day first (`Day 2 · Road to the ford`), then the
    /// roster (with the party's size first when `with_party` and the fight has a party) and the
    /// difficulty, with the ranges of the difficulty's word.
    pub fn second(&self, with_party: bool) -> SecondLine {
        if let Some(saved) = self.saved.as_ref().filter(|_| !self.running) {
            return SecondLine::State(crate::encounters::run_state_word(saved, true));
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

/// A planned fight's second line (`FightRow::second`).
pub enum SecondLine {
    /// A paused run of the fight: its state, in place of the roster.
    State(String),
    /// The day, the roster and the difficulty, with the difficulty's word's ranges.
    Words {
        words: String,
        strong: Vec<std::ops::Range<usize>>,
    },
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times this thread worked out the plan's fights and groups still to come
    /// (`gv_coming`; a frame with no change works them out none).
    pub static COMING_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The fights and groups of the plan still to come (`Sessions::gv_coming`).
#[derive(Default)]
pub struct Coming {
    pub rows: Vec<ComingItem>,
    /// Why the played session's plan cannot be read (its file, or the two files that claim
    /// it): the tile names it in place of rows and offers no act.
    pub fault: Option<PlayedFault>,
}

pub use super::plan::PlayedFault;

/// One row of [`Coming`], with the plain key of its plan line.
pub struct ComingItem {
    /// The run that may continue (`continue-<id>`), or the name a plan line links, in lower
    /// case, with its kind (`fight-<name>`, `group-<name>`). Two lines of one name have one key:
    /// the rows contract tells them apart (`tile::RowList`).
    pub key: String,
    pub row: ComingRow,
}

/// One row of [`Coming`]: the plan's own row for its line.
pub enum ComingRow {
    /// The fight played last, ended, that may continue.
    Continue(ContinueRow),
    /// A planned fight still to come, as the plan has its row.
    Fight(FightRow),
    /// A planned group, as the plan has its row, with the group itself (what joins a fight).
    Group(GroupRow, std::sync::Arc<crate::encounter_run::RunGroup>),
    /// A line that names several files, as the plan has its row: no act.
    Many(ManyRow),
}

impl ComingRow {
    /// The name the row shows.
    pub fn name(&self) -> &str {
        match self {
            Self::Continue(row) => &row.name,
            Self::Fight(row) => &row.name,
            Self::Group(row, _) => &row.name,
            Self::Many(row) => &row.name,
        }
    }
}

/// A plan line whose link names several files (two encounters or groups of one name, or two
/// files that claim one id, as a sync conflict leaves them): its name and the files. The plan
/// and the DM screen name them and act on none.
pub struct ManyRow {
    pub position: usize,
    pub name: String,
    pub paths: Vec<String>,
    pub group: bool,
}

impl ManyRow {
    /// Why `Remove from plan` is held back, if it is, with the plan's `group_blocked`. The
    /// removal edits only the session note, so it follows the rule of a one-file row of its
    /// kind: a fight's line is never held (an open run does not hold it); a group's while
    /// another group draft is open.
    pub fn remove_blocked(&self, group_blocked: &Option<String>) -> Option<String> {
        group_blocked.clone().filter(|_| self.group)
    }
}

impl ManyRow {
    /// What the row says over its files: the plan's and the encounter tile's one form.
    pub fn words(&self) -> String {
        format!("{} files match:", self.paths.len())
    }
}

/// The row of a line that names several files (`ManyRow`).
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

/// The ended fight that may continue: its name, the plan's second line for it, and its run's
/// file.
pub struct ContinueRow {
    pub name: String,
    pub second: String,
    pub run: PathBuf,
    /// The run's id.
    pub id: Uuid,
    /// The encounter the run came from, by its id, while the campaign has it: the row's name
    /// link reads it in Lookup, as a planned fight's does.
    pub encounter: Option<Uuid>,
}

/// What `Coming` is worked out from.
#[derive(Clone, PartialEq)]
pub(super) struct ComingKey {
    session: Option<Uuid>,
    /// The played note's read (`PlayedPlan::revision`) while another session is selected.
    read: Option<u64>,
    projection: Option<crate::design::memo::Revision>,
    saved_runs: crate::design::memo::Revision,
    open_run: Option<Uuid>,
    arrivals_open: bool,
    open_planned: Option<(usize, String)>,
    refused: Option<(Option<Uuid>, Uuid)>,
}

/// The plan as the view draws it.
pub struct PlanView {
    /// A row number is valid only in the plan that supplied the menu.
    pub revision: Option<crate::design::memo::Revision>,
    pub rows: Vec<PlanRow>,
    /// The Timeline file cannot be read: adds wait for its repair.
    pub add_blocked: Option<&'static str>,
    /// Why no fight can start, why no group can be assembled.
    pub fight_blocked: Option<String>,
    pub group_blocked: Option<String>,
    /// The fights and groups the Add menus list, with their words: kept for the read of them.
    pub menus: std::sync::Arc<super::plan::AddNames>,
    /// The Scene field is open, with its words.
    pub scene_field: Option<String>,
    /// Why the Scene field's last link was not made (a `Create` that found the file there).
    pub scene_link_error: Option<String>,
    /// The Scene field takes the keyboard in this frame.
    pub scene_focus: bool,
    /// Recording consent takes priority over a planned fight.
    pub primary_free: bool,
    pub open_run: bool,
    /// The heading's `N scenes`, when the scenes fold or the DM opened them: the count, and
    /// whether they are folded now.
    pub fold: Option<(usize, bool)>,
    /// The scenes fold now: their rows are left out.
    pub folded: bool,
    /// A one-time reveal after an add or an act: the row after this one (or this one, when it
    /// is the last) scrolls into view (`Reveal`).
    pub reveal: Option<String>,
    pub reveal_added: Option<usize>,
    /// Show the start of the event row just opened (`reveal_event`).
    pub reveal_open: Option<String>,
    /// Each row's place in the plan's order, by the row's place in `rows`: what `Move up`,
    /// `Move down` (`Alt+Up`, `Alt+Down`) and a drag of it do. `None`: a row that does not move
    /// (a group linked only in prose, an event while the timeline file waits for repair).
    pub orders: Vec<Option<super::RowOrder>>,
}

pub use super::plan::{AddFile, AddNames, FightCell, log_notice, log_room};

/// How an open played fight ended (`Sessions::fight_block`): its players' final HP in the
/// party's order, `Log`, `Whole run` and `Timeline`, and the Log's rows while it is open; or
/// why it cannot show.
pub enum FightBlockView {
    Fault(Box<plain::PlainLine<()>>),
    Ended {
        cells: Vec<super::plan::FightCell>,
        /// The run's file, for `Whole run`.
        path: Option<PathBuf>,
        /// The Log's entries, newest first, while it is open.
        log: Option<Vec<String>>,
    },
}

/// What the DM did in the plan.
#[derive(Clone, Debug)]
pub enum PlanAct {
    /// An Add strip kind: Day, Long rest, Short rest, Travel, Event.
    Add(crate::timeline::Kind),
    /// A reminder in this session's plan, independent of any open Scene field.
    PlanRest(&'static str),
    /// `Scene`: the Scene field opens.
    OpenScene,
    SceneWords(String),
    /// The Scene field's link was not made: why, beside the field, until its words change or it
    /// closes.
    SceneLinkFailed(String),
    SceneAdd,
    SceneCancel,
    NewFight,
    NewGroup,
    ToggleEvent(String),
    TogglePlanned(usize, String),
    RemoveEvent(String),
    AddToNotes(String, String),
    StartFight(String),
    Resume(PathBuf),
    /// `Continue fight` on the fight played last: its ended run, by its file, goes on.
    ContinueFight(PathBuf),
    DeleteRun(Uuid),
    RemoveFight(usize, String, Option<crate::design::memo::Revision>),
    EditEncounter(Uuid),
    RemoveGroup(usize, String, Option<crate::design::memo::Revision>),
    EditGroup(String),
    AddToFight(Uuid),
    SceneTick(usize),
    SceneRemove(usize),
    SceneStart(usize),
    SceneLog(usize),
    AddRewards(String, Uuid),
    BackToRun,
    /// A scene's link, by where its whole target goes (`ContentIndex::note_link`): the place
    /// its card shows.
    OpenLink(crate::lookup::card::Destination),
    /// A planned fight's encounter, by its id, in Lookup.
    ReadEntry(Uuid),
    OpenEventOnTimeline(String),
    RestRuling(String, bool),
    RollForEncounters(String),
    /// An act in an open journey's checks block (`travel_act`).
    Travel(String, crate::timeline::checks::Act),
    /// `N scenes` on the heading, pressed while the scenes were folded (`true`) or open.
    SceneFold(bool),
    /// A played fight's `Log`: its rows show or hide.
    FightLog,
    /// A played fight's `Whole run`: its saved run opens.
    WholeRun(PathBuf),
    /// A row moved: `Move up`, `Move down`, `Alt+Up`, `Alt+Down` or a drop
    /// (`Sessions::move_plan_row`).
    Move(super::PlanMove),
}

impl Sessions {
    /// The fold control counts all items, even while its scene rows are hidden.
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

    /// The plan of the selected session, as rows and what its Add strip offers.
    pub fn gv_plan(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> PlanView {
        let session = self.selected;
        self.end_plan_results_after_edits(book);
        self.scenes.end_what_changed(self.draft.as_ref());
        self.end_scene_marks();
        self.follow_plan_line();
        self.rewards.see(self.draft.as_ref(), session, book);
        let projection = self.plan_projection(book, session, plan, index);
        let (folded, fold_line) = self.scene_fold(projection.scene_count);
        let reveal = self.row_reveal.take().map(|(id, _, _)| id);
        let mut reveal_open = None;
        let days = &projection.days;
        let mut rows = Vec::new();
        // Each row's place in the plan's order, beside it: an event by its id, a scene's or a
        // planned fight's item by its line's number and words (`plan_order::orders`). The events
        // do not move while the timeline file waits for its repair; an item moves only when
        // Splat can bound it (`PlanProjection::movable`).
        let mut moves: Vec<Option<(super::Mover, String)>> = Vec::new();
        let movable = &projection.movable;
        let events_move = book.unreadable().is_none();
        // The session's events from the book's index by session (`Shape::of_session`), made
        // once per change of the book's shape: never a walk of every event per render.
        let shape = book.shape();
        for &at in shape.of_session(session) {
            let event = &book.events()[at];
            splat_session_records::walks::walked(1);
            let day = days.get(at).copied().unwrap_or(0);
            let label = event.label(day);
            let open = self.open_event.as_ref() == Some(&event.id);
            let running = event.run.is_some() && event.run == plan.open_run;
            let saved = super::plan::planned_event_run(event, plan, running).cloned();
            let ended = event.run.filter(|_| !running && saved.is_none());
            let saved_fight = event
                .run
                .and_then(|run| plan.fight_of_run.get(&run))
                .map(|&at| plan.fights[at].path.clone());
            // One recipe for every kind's row: the day, then the event's own facts, then its
            // state (`EventRow::facts`, `EventRow::summary`).
            let warning = event.time_warning().filter(|_| event.run.is_none());
            let own = crate::timeline::plan_facts(event, warning.is_some());
            let facts = [
                (event.kind != crate::timeline::Kind::Day && day > 0).then(|| format!("Day {day}")),
                (!own.is_empty()).then_some(own),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let summary = if running {
                plan.open_state.clone()
            } else if let Some(saved) = &saved {
                crate::encounters::run_state_word(saved, true)
            } else if event.run.is_some() {
                crate::timeline::played_fight_line(event, running, projection.continues == Some(at))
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
                fight: event
                    .run
                    .map(|_| crate::timeline::played_fight_summary(event, running)),
                run: event.run.filter(|_| !running),
                running,
                rest: (event.kind == crate::timeline::Kind::LongRest).then_some(event.restores),
                journey: event.run.is_none() && crate::timeline::checks::shown(event),
            });
            moves.push(events_move.then(|| (super::Mover::Event(event.id.clone()), label.clone())));
            rows.push(PlanRow::Event(EventRow {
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
                listed: self.rewards.listed(&event.id),
                linked: projection.linked.contains(&event.id),
                reference: (!running && event.run.is_none())
                    .then(|| crate::timeline::reference(event, day)),
                rolls: crate::timeline::checks::offered(event, plan.tables),
                details,
            }));
        }
        // The projection keeps scenes, fights and bounded group links in
        // source order. Several links on one line move as one item.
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
                    let entry = scene.entry.as_ref();
                    moves.push(movable.contains(&scene.task.at).then(|| {
                        (
                            super::Mover::Item {
                                at: scene.task.at,
                                line: scene.task.line.clone(),
                            },
                            crate::sessions::plain_links(&scene.task.words),
                        )
                    }));
                    if added {
                        reveal_added = Some(rows.len());
                    }
                    rows.push(PlanRow::Scene(SceneRow {
                        task: scene.task.clone(),
                        slot,
                        line,
                        done: scene.task.done,
                        words: scene.task.words.clone(),
                        detail: entry.and_then(|entry| entry.detail.clone()),
                        not_found: scene.not_found,
                        start: entry
                            .and_then(|entry| entry.start.as_ref())
                            .filter(|_| plan.open_run.is_none())
                            .map(|fight| fight.name.clone()),
                        log: scene.task.done && entry.and_then(|e| e.log.as_ref()).is_some(),
                    }));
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
                moves.push(
                    planned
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
                        }),
                );
                rows.push(row);
            }
        }
        debug_assert_eq!(moves.len(), rows.len(), "one order for each row");
        PlanView {
            revision: self.plan_projection.revision(),
            orders: super::plan_order::orders(&moves),
            rows,
            add_blocked: book
                .unreadable()
                .is_some()
                .then_some("The timeline file must be repaired first."),
            fight_blocked: plan.blocked.map(str::to_owned),
            group_blocked: plan.group_blocked.map(str::to_owned),
            menus: std::sync::Arc::clone(self.add_names.get_or(plan.fights_revision, || {
                std::sync::Arc::new(super::plan::AddNames::new(plan))
            })),
            scene_field: self.scenes.field.as_ref().map(|field| field.words.clone()),
            scene_link_error: self.scenes.link_error.clone(),
            scene_focus: std::mem::take(&mut self.scenes.focus_now),
            primary_free: self.consent == Consent::Closed,
            open_run: plan.open_run.is_some(),
            fold: fold_line.then_some((projection.scene_count, folded)),
            folded,
            reveal,
            reveal_added,
            reveal_open,
        }
    }

    /// Expansions belong to one occurrence in one session, even when a file appears twice.
    fn expanded_row(&self, session: Option<Uuid>) -> Option<&(usize, String)> {
        self.open_planned
            .get(&session.filter(|_| session == self.selected)?)
    }

    /// A planned fight's line as its row: the fight's own row while the line names one
    /// encounter, or the files it names when it names several. The plan and the DM screen's
    /// encounter tile both take their rows from here.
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

    /// A planned fight's row, `position` among the fights still to come: the one rule for its
    /// words, its run and its state, which the plan and the DM screen's encounter tile both
    /// read (`gv_plan`, `gv_coming`).
    /// `session`: the session whose plan it is; only the selected session's plan has an open row.
    fn fight_row(
        &self,
        position: usize,
        fight: &crate::encounters::PlanFight,
        plan: &Plan<'_>,
        day: Option<String>,
        session: Option<Uuid>,
    ) -> FightRow {
        let running = plan.open_run.is_some() && plan.open_encounter == Some(fight.id);
        let saved = super::plan::planned_saved_run(fight).cloned();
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

    /// A planned group's row, `position` among the groups the plan links (`gv_plan`,
    /// `gv_coming`).
    /// `session`: the session whose plan it is; a refusal shows only in the plan it answered.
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

    /// The session being played, by its id, with no change to the selection (the DM screen's
    /// encounter tile reads its plan by it, `gv_coming`). `None` while no session's note is
    /// played.
    pub fn gv_played(&mut self) -> Option<Uuid> {
        match self.played_session() {
            super::Played::Session(played) => Some(played),
            _ => None,
        }
    }

    /// The DM screen and Arrivals use the open draft or the same checked read of tonight's file.
    pub(super) fn use_played_draft(&mut self, played: Uuid) -> bool {
        let selected = self.selected == Some(played) && self.draft.is_some();
        if !selected {
            // The played note's files are found, and the note read, only when the played
            // session or the notes list changed.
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
        selected
    }

    /// The fights and groups of `played`'s plan that are still to come, in the plan's order (the
    /// DM screen's encounter tile): first the fight played last while it may continue
    /// (`PlanProjection::continues`), then the planned fights still to come
    /// (`PlanProjection::planned`), then the planned groups (`planned_groups`), each row made
    /// by the plan's own builder. The plan is the selected session's draft while `played` is
    /// selected, else its file (`PlayedPlan`): the selection does not change. A file that
    /// cannot be read, or that two files claim, gives no rows and its fault, which the tile
    /// names. Worked out once for each change of what it reads (the session, the played note's
    /// read, the plan's projection, the saved runs, the open run, Arrivals, the plan's open row
    /// and its group refusal), so a frame with no change copies nothing, searches no list and
    /// reads no note.
    pub fn gv_coming(
        &mut self,
        played: Uuid,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let session = Some(played);
        let selected = self.use_played_draft(played);
        let (source, revision) = if selected {
            let projection = self.plan_projection(book, session, plan, index);
            (Ok(Some(projection)), self.plan_projection.revision())
        } else {
            match self
                .played_plan
                .as_mut()
                .map(|read| read.project(book, plan, index))
            {
                Some(Ok((projection, revision))) => (Ok(Some(projection)), revision),
                Some(Err(fault)) => (Err(fault), None),
                None => (Ok(None), None),
            }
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
            projection: revision,
            saved_runs: plan.saved_runs_revision,
            open_run: plan.open_run,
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
        // The fight played last: its saved run, by the run's id, resolved as a whole (a sync
        // conflict's copy is a second file with that id). One run may continue only while it
        // has ended.
        if let Some(event) = projection.continues.and_then(|at| book.events().get(at))
            && let Some(run) = event.run
            && event.run != plan.open_run
        {
            let saved = Resolved::from_matches(plan.saved_runs.with_id(run));
            let row = match saved {
                Resolved::One(saved) => (saved.standing == crate::encounter_run::Standing::Ended)
                    .then(|| {
                        ComingRow::Continue(ContinueRow {
                            name: event.title.clone(),
                            second: crate::timeline::played_fight_line(event, false, true),
                            run: saved.path.clone(),
                            id: run,
                            encounter: saved.source.filter(|source| {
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
        // Each plan line as the projection resolved it, by the plan's own row builders; each
        // row's day is the projection's (`Planned::day`).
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

    /// `coming` kept for `key`, the inputs it was worked out from, with a new revision.
    fn keep_coming(
        &mut self,
        key: ComingKey,
        coming: Coming,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let coming = crate::design::memo::Revised::new(std::sync::Arc::new(coming));
        self.coming = Some((key, coming.clone()));
        coming
    }

    /// A played fight's Log is open.
    pub fn gv_fight_log_open(&self) -> bool {
        self.show_fight_log
    }

    pub fn gv_plan_revision(&self) -> Option<crate::design::memo::Revision> {
        self.plan_projection.revision()
    }

    /// What the GPUI plan measured in its last frame, for the scenes' fold (`note_fold_measure`).
    /// Returns whether the fold changes, so the plan draws again at once.
    pub fn gv_fold_measure(
        &mut self,
        folded: bool,
        viewport: f32,
        closed: f32,
        scenes: f32,
    ) -> bool {
        self.note_fold_measure(folded, viewport, closed, scenes)
    }

    /// The open played fight's block (`fight_block`): `None` when the open row is no ended fight.
    pub fn gv_fight_block(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Option<(String, FightBlockView)> {
        let open = self.open_event.clone()?;
        let event = book.events().iter().find(|event| event.id == open)?;
        let run = event.run?;
        if plan.open_run == Some(run) {
            return None;
        }
        let path = self.keep_fight(run, plan);
        let (_, _, result, _) = self.fight.as_ref()?;
        let view = match result {
            Err(fault) => FightBlockView::Fault(Box::new(super::plan::fight_fault_line(fault))),
            Ok(summary) => FightBlockView::Ended {
                cells: super::plan::fight_cells(summary, plan.party),
                path,
                log: self.show_fight_log.then(|| summary.log.clone()),
            },
        };
        Some((open, view))
    }

    /// Results and Undo actions for the expanded scenes and events.
    pub fn gv_plan_footer(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Vec<FooterLine> {
        let session = self.selected;
        let projection = self.plan_projection(book, session, plan, index);
        // This view draws no message among the rows or under the Scene field: each scene
        // result is in the footer, so its Undo stays in reach (a removal whose line another
        // scene now has, a tick refused at its row, an add while the field stays open).
        let footer = |result: bool| result.then_some(super::plan::Place::Footer);
        let shown = super::plan::Shown {
            added: footer(self.plan_mark(super::kept::PlanKind::SceneAdded).is_some()),
            removed: footer(
                self.plan_mark(super::kept::PlanKind::SceneRemoved)
                    .is_some(),
            ),
            fault: footer(self.scenes.fault.is_some()),
        };
        let frame = PaneFrame::new();
        let messages =
            self.plan_footer_messages(&frame, book, plan, shown, &projection.planned_results);
        messages.into_plain()
    }

    /// A press in the plan pane's footer (`plan_footer_press`), with its rewards act.
    pub fn gv_plan_press(&mut self, press: FooterPress, book: &mut Book, plan: &Plan<'_>) {
        if let Some(rewards) = self.plan_footer_press(press, book, plan) {
            self.do_rewards_act(rewards, book, plan);
        }
    }

    /// The open journey's checks block: the settled length and start on the clock. `None`
    /// when the open row is not a journey of this plan.
    pub fn gv_travel(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<TravelView> {
        let open = self.open_event.clone()?;
        let (open_at, _) = self.journey_start(book, Some(&open));
        crate::timeline::checks::settle_length(book, open_at);
        let (at, start) = self.journey_start(book, Some(&open));
        let at = at?;
        let event = &book.events()[at];
        if event.run.is_some()
            || !crate::timeline::checks::shown(event)
            || !event.is_in(self.selected)
        {
            return None;
        }
        let length = book.length.words(event);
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
            index: at,
            start,
            length,
            help,
            focus_length: std::mem::take(&mut self.travel.focus_length),
            plan: super::plan::JourneyPlan {
                targets: plan.targets.clone(),
                coming,
            },
        })
    }

    /// The open journey's checks block: what the DM typed and its last fault.
    pub fn gv_travel_block(&mut self) -> &mut crate::timeline::checks::State {
        &mut self.travel.block
    }

    /// The DM's act in the plan's rows or Add strip.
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
        let scene_of = |this: &mut Self, book: &mut Book, line: usize| {
            let projection = this.plan_projection(book, session, plan, index);
            let place = projection.items.iter().find_map(|item| match item {
                super::plan::PlanItem::Scene { line: at, slot } if *at == line => Some(*slot),
                _ => None,
            })?;
            let scene = projection.model.scene(line);
            Some((
                place,
                scene.task.clone(),
                scene.entry.as_ref().and_then(|e| e.start.clone()),
                scene.entry.as_ref().and_then(|e| e.log.clone()),
            ))
        };
        match act {
            PlanAct::Add(kind) => {
                if book.unreadable().is_some() {
                    return;
                }
                let id = book.add(kind, session);
                // The row after the new one comes into view.
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.record_plan_add(&id, book);
            }
            PlanAct::PlanRest(words) => {
                self.scene_act(SceneAct::Reminder(words.to_owned()), session);
            }
            PlanAct::OpenScene => {
                self.resume_scene(session);
                self.scenes.open_field();
            }
            PlanAct::SceneWords(words) => {
                if let Some(field) = &mut self.scenes.field {
                    field.words = words;
                }
                self.scenes.link_error = None;
            }
            PlanAct::SceneLinkFailed(error) => self.scenes.link_error = Some(error),
            PlanAct::SceneAdd => {
                let typed = self
                    .scenes
                    .field
                    .as_ref()
                    .map(|field| field.words.trim().to_owned())
                    .unwrap_or_default();
                if !typed.is_empty() {
                    self.scene_act(SceneAct::Add(typed), session);
                }
            }
            PlanAct::SceneCancel => {
                if let Some((id, words)) = self.scene_line() {
                    self.other_scenes.insert(id, words.to_owned());
                }
                self.scenes.field = None;
                self.scenes.link_error = None;
            }
            PlanAct::NewFight => self.wants_new_fight = true,
            PlanAct::NewGroup => {
                self.wants_new_group = true;
                self.group_session = self.selected;
            }
            PlanAct::ToggleEvent(id) => self.toggle_plan_event(id),
            PlanAct::TogglePlanned(position, path) => {
                if let Some(id) = session {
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
            PlanAct::Resume(path) => self.wants_saved_run = Some(path),
            PlanAct::ContinueFight(path) => self.wants_continue = Some(path),
            PlanAct::DeleteRun(id) => {
                if let Some(saved) = plan.saved_runs.with_id(id).next() {
                    self.delete_plan_run(&saved.clone(), book);
                }
            }
            PlanAct::Move(plan_move) => self.move_plan_row(book, plan_move),
            PlanAct::RemoveFight(position, name, revision) => {
                let projection = self.plan_projection(book, session, plan, index);
                if revision == self.plan_projection.revision() {
                    self.remove_planned_fight((position, name), &projection.planned);
                } else {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged, false);
                }
            }
            PlanAct::EditEncounter(id) => self.wants_edit_encounter = Some(id),
            PlanAct::RemoveGroup(position, name, revision) => {
                let projection = self.plan_projection(book, session, plan, index);
                if revision != self.plan_projection.revision() {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged, false);
                } else if let Some(row) = projection.planned_groups.get(position) {
                    self.remove_planned_group(name, row, &plan.targets);
                }
            }
            PlanAct::EditGroup(path) => {
                self.wants_group = Some(path);
                self.group_session = self.selected;
            }
            PlanAct::AddToFight(id) => self.wants_arrivals = Some(id),
            PlanAct::SceneTick(line) => {
                if let Some((_, task, _, _)) = scene_of(self, book, line) {
                    self.scene_act(SceneAct::Tick(task), session);
                }
            }
            PlanAct::SceneRemove(line) => {
                if let Some((slot, task, _, _)) = scene_of(self, book, line) {
                    self.scene_act(SceneAct::Remove(slot, line, task), session);
                }
            }
            PlanAct::SceneStart(line) => {
                if let Some((_, _, Some(fight), _)) = scene_of(self, book, line) {
                    self.scene_act(SceneAct::StartFight(fight), session);
                }
            }
            PlanAct::SceneLog(line) => {
                if let Some((_, task, _, Some((id, name)))) = scene_of(self, book, line) {
                    self.scene_act(
                        SceneAct::AddToLog(id, name, super::plan::words_outside_links(&task.words)),
                        session,
                    );
                }
            }
            PlanAct::AddRewards(event, run) => {
                self.do_rewards_act((RewardsAct::Add(event, run), None), book, plan);
            }
            PlanAct::BackToRun => self.wants_back_to_run = true,
            PlanAct::OpenLink(to) => self.gv_open_destination(&to),
            PlanAct::ReadEntry(id) => self.wants_lookup_id = Some(id),
            PlanAct::OpenEventOnTimeline(id) => self.wants_event = Some(id),
            PlanAct::RestRuling(id, restores) => {
                crate::timeline::page::RestRulingAction::Set(restores).apply(book, &id);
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

/// Both the row and the retry banner link to the same blocking field.
fn settings_link(
    settings: &ProcessingSettings,
    audio: crate::processing::AudioPlan,
    blocked: &Option<String>,
) -> Option<(String, Option<crate::processing::settings::KeyTarget>)> {
    let reason = blocked.as_ref()?;
    settings
        .problem(audio)
        .filter(|(words, _)| words == reason)
        .map(|(words, slot)| (words, slot.and_then(|slot| settings.key_target(slot))))
}

/// What a recording row offers.
pub struct RecordingRow {
    pub path: PathBuf,
    pub title: String,
    pub name: String,
    /// Finished files show their length and size.
    pub size: Option<String>,
    pub reveal: bool,
    /// Its state; `None` while it is processed (then `processing` says how far).
    pub status: Option<super::RecordingStatus>,
    pub processing: Option<Processing>,
    /// The live recording's lines: its time and what it hears, in the state's colour.
    pub live_line: Option<(String, String)>,
    /// Sentences under the status, muted, with a hover (what the recorder said).
    pub sentences: Vec<(String, Option<String>)>,
    /// The texts it has: Summary, Clean transcript, What the check changed, Raw transcript.
    pub views: Vec<(u8, &'static str)>,
    /// Its menu: `Process again…` (with why it waits), and `Delete…` (with why it waits).
    pub process_again: Option<Option<String>>,
    pub delete_blocked: Option<&'static str>,
    /// Its actions, in order.
    pub actions: Vec<RecordingChoice>,
    /// The reason Process waits and the Settings field it needs.
    pub reason_link: Option<(String, Option<crate::processing::settings::KeyTarget>)>,
    /// What Process sends where (help under the row).
    pub destination: Option<String>,
    /// `Process again`'s confirmation.
    pub confirm_again: Option<(String, String)>,
    /// The events an LLM marked in it.
    pub markers: Vec<MarkerRow>,
}

pub struct Processing {
    pub words: String,
    pub cancelling: bool,
}

pub struct RecordingChoice {
    pub words: &'static str,
    pub kind: plain::ChoiceForm,
    pub blocked: Option<String>,
    pub hover: Option<String>,
    pub act: RecordingAct,
}

pub struct MarkerRow {
    pub suggestion: std::sync::Arc<super::Suggestion>,
    pub index: usize,
    pub icon: &'static str,
    pub title: String,
    /// Its time, a link into the clean transcript (when there is one).
    pub at: Option<String>,
    pub facts: String,
    pub placement: String,
    /// On the Timeline: the event's id.
    pub added: Option<String>,
}

/// What the DM did in the Recordings panel.
#[derive(Clone, Debug)]
pub enum RecordingAct {
    ProcessAgain,
    Delete,
    RecordAgain,
    ChooseInput,
    Process(String),
    OpenSettings(Option<crate::processing::settings::KeyTarget>),
    Read(u8),
    AgainNotNow,
    AgainReplace(String),
    Cancel,
    AddMarker(std::sync::Arc<super::Suggestion>),
    ReadMarker(std::sync::Arc<super::Suggestion>),
    OpenEvent(String),
}

/// The text of a recording being read (`reading_view`).
pub struct ReadingView {
    pub opened: bool,
    pub error: Option<String>,
    pub marker: Option<MarkerLine>,
    pub name: String,
    /// The texts it has, and the one shown.
    pub views: Vec<(u8, &'static str)>,
    pub made: u8,
    /// A summary's `Add to notes`, or `In notes`.
    pub add_to_notes: Option<bool>,
    pub short_of: Option<(u64, u64)>,
    pub draft_note: bool,
    pub part: usize,
    pub times: Vec<String>,
    pub body: std::sync::Arc<str>,
}

pub struct MarkerLine {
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
        _ => super::Made::Transcript,
    }
}

fn made_index(made: super::Made) -> u8 {
    match made {
        super::Made::Summary => 0,
        super::Made::Marked => 1,
        super::Made::Review => 2,
        super::Made::Transcript => 3,
    }
}

impl Sessions {
    /// The Recordings panel's empty state: its words, and whether `Open Settings` follows.
    pub fn gv_recordings_empty(&self, settings: &ProcessingSettings) -> Option<(String, bool)> {
        if !self.recordings.is_empty() {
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

    pub fn gv_open_processing_settings(
        &mut self,
        key: Option<crate::processing::settings::KeyTarget>,
    ) {
        self.wants_processing_settings = true;
        self.wants_processing_key = key;
    }

    pub fn gv_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The Recordings panel's rows.
    pub fn gv_recording_rows(
        &mut self,
        settings: &ProcessingSettings,
        book: &Book,
    ) -> Vec<RecordingRow> {
        use crate::recording::Health;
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
        let days = shape.days();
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
                    .job
                    .as_ref()
                    .is_some_and(|(job, _)| job.recording == recording.path);
                let stored = &recording.status;
                let missing_input = settings.input_missing()
                    || stored.as_ref().is_some_and(|words| {
                        words.to_lowercase().contains(super::MISSING_INPUT_ERROR)
                    });
                let one = |icon, word, color| {
                    super::RecordingStatus::one(crate::design::Status { icon, word, color })
                };
                let status = if live {
                    self.recording_status()
                        .unwrap_or_else(super::RecordingStatus::live)
                } else if let Some(words) = stored.as_deref() {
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
                let processing = job_here.then(|| {
                    let (job, _) = self.job.as_ref().expect("the job here");
                    Processing {
                        words: format!("Processing · {}", job.progress.words()),
                        cancelling: job.cancelling(),
                    }
                });
                let health = self.live.as_ref().map(|live| live.recorder.health().clone());
                let stalled = live
                    && matches!(health, Some(Health::Stalled | Health::Stopped(_)));
                let silent = live && matches!(health, Some(Health::Silent));
                let mut sentences = Vec::new();
                let mut live_line = None;
                if let Some(rec) = self.live.as_ref().filter(|_| live) {
                    let time = super::clock(rec.recorder.seconds());
                    if silent {
                        sentences.push((
                            format!("{time} recorded · Silent for over a minute"),
                            None,
                        ));
                    } else if !stalled {
                        let sound = if *rec.recorder.health() == Health::Starting {
                            "Waiting for sound"
                        } else if rec.recorder.heard_just_now() {
                            "Hearing sound"
                        } else {
                            "Quiet"
                        };
                        live_line = Some((time, format!(" recorded · {sound}")));
                    } else {
                        sentences.push((
                            format!(
                                "Splat stopped saving audio after {}. What was saved is kept. Record again starts a new file.",
                                super::spoken_length(rec.recorder.seconds())
                            ),
                            None,
                        ));
                    }
                }
                if let Some(words) = stored.as_ref().filter(|_| !live && !job_here) {
                    let hover = words
                        .strip_prefix("Stopped by itself:")
                        .filter(|said| super::plain_recorder_words(said).is_some())
                        .map(super::recorder_said);
                    let detail = super::recording_detail(words, missing_input, record_again_here);
                    let detail = detail.strip_prefix("Stopped by itself: ").map_or_else(
                        || detail.clone(),
                        |reason| format!("Reason: {reason}"),
                    );
                    sentences.push((detail, hover));
                }
                if let Some(warning) = recording.warning.as_ref().filter(|_| !live && !job_here) {
                    sentences.push((warning.clone(), None));
                }
                let views = [
                    (super::Made::Summary, recording.summary),
                    (super::Made::Marked, recording.marked),
                    (
                        super::Made::Review,
                        recording.review && !recording.check_missing(),
                    ),
                    (super::Made::Transcript, recording.transcript),
                ]
                .into_iter()
                .filter_map(|(made, exists)| exists.then_some((made_index(made), made.word())))
                .collect();
                let busy = self.recorder_may_write(&recording.path) || job_here;
                let stopped_by_itself = stored
                    .as_ref()
                    .is_some_and(|words| words.starts_with("Stopped by itself:"));
                let mut actions = Vec::new();
                let mut reason_link = None;
                if !live && !job_here && stopped_by_itself && record_again_here {
                    if missing_input {
                        actions.push(RecordingChoice {
                            words: "Choose an input",
                            kind: if primary {
                                Kind::Primary
                            } else {
                                Kind::Choice
                            },
                            blocked: None,
                            hover: None,
                            act: RecordingAct::ChooseInput,
                        });
                    }
                        let blocked = self.record_blocked(settings);
                        actions.push(RecordingChoice {
                            words: "Record again",
                            kind: if primary && !missing_input && blocked.is_none() {
                                Kind::Primary
                            } else {
                                Kind::Choice
                            },
                            blocked,
                            hover: None,
                            act: RecordingAct::RecordAgain,
                        });
                }
                if stalled && record_again_here {
                        actions.push(RecordingChoice {
                            words: "Record again",
                            kind: if !primary {
                                Kind::Choice
                            } else {
                                Kind::Primary
                            },
                            blocked: None,
                            hover: None,
                            act: RecordingAct::RecordAgain,
                        });
                }
                let reason = self.processing_blocked(&recording.path, recording.audio, settings);
                let mut destination = None;
                if !live && !job_here && !recording.summary {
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
                    let disclosure = super::recording_destination(settings, recording.audio);
                    if reason.is_none() {
                        destination = Some(disclosure.clone());
                    }
                    actions.push(RecordingChoice {
                        words: label,
                        kind: if quiet { Kind::Choice } else { Kind::Primary },
                        blocked: reason.clone(),
                        hover: Some(disclosure.clone()),
                        act: RecordingAct::Process(disclosure),
                    });
                    reason_link = settings_link(settings, recording.audio, &reason);
                }
                let confirm_again = self
                    .confirm_again
                    .as_ref()
                    .filter(|replace| replace.recording() == recording.path)
                    .map(|replace| {
                        // Where a review or warning goes that the new result has no place
                        // for: the words come from the same `Bin` the job uses.
                        let gone = if replace.to_trash() {
                            "A review or warning that the new result does not have goes to the Trash."
                        } else {
                            "This disk has no Trash, so a review or warning that the new result does not have is deleted for good. You cannot undo this."
                        };
                        let destination = super::processing_llm(settings);
                        let words = format!(
                            "This sends the raw transcript, {RECORDED_CONTEXT} to {destination} twice. The audio is not sent again. It replaces the summary, the clean transcript and what the check changed. {gone} Events you added stay on the Timeline."
                        );
                        (words, destination)
                    });
                let markers = recording
                    .markers
                    .iter()
                    .map(|suggestion| {
                        let marker = &suggestion.marker;
                        let added = book.event_of_marker(&suggestion.key).map(|event| event.id.clone());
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
                    status: (!job_here).then_some(status),
                    processing,
                    live_line,
                    sentences,
                    views,
                    process_again: recording.summary.then(|| {
                        reason.or_else(|| {
                            (recording.audio != crate::processing::AudioPlan::TranscriptOnly).then(|| {
                                "Restore the complete raw transcript before processing again.".to_owned()
                            })
                        })
                    }),
                    delete_blocked: busy.then_some("This recording is in use."),
                    actions,
                    reason_link,
                    destination,
                    confirm_again,
                    markers,
                }
            })
            .collect()
    }

    /// A press in a recording's row.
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
            // What a job may replace is what this dialog shows now, at the press that opens it.
            RecordingAct::ProcessAgain => {
                self.confirm_again = Some(crate::processing::Replace::of(&recording.path));
            }
            // The files as they are at the ask are what the DM confirms deleting.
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
            RecordingAct::ChooseInput => self.wants_recording_input = true,
            RecordingAct::Process(destination) => {
                self.confirm_again = None;
                if let Some(session) = session
                    && destination == super::recording_destination(settings, recording.audio)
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
            RecordingAct::OpenSettings(key) => {
                self.gv_open_processing_settings(key);
            }
            RecordingAct::Read(made) => self.open_reading(&recording, made_of(made), None),
            RecordingAct::AgainNotNow => self.confirm_again = None,
            RecordingAct::Cancel => {
                if let Some((job, _)) = &self.job {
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
                    && book.event_of_marker(&suggestion.key).is_none()
                {
                    self.marker_add =
                        Some(book.add_marker(&suggestion.marker, &suggestion.key, session));
                    book.save();
                }
            }
            RecordingAct::OpenEvent(id) => self.wants_event = Some(id),
        }
    }

    /// The recording text being read (`reading_view`).
    pub fn gv_reading_view(&mut self, book: &Book) -> Option<ReadingView> {
        let recordings = &self.recordings;
        let reading = self.reading.as_mut()?;
        let path = reading.recording.clone();
        let views = [
            super::Made::Summary,
            super::Made::Marked,
            super::Made::Review,
            super::Made::Transcript,
        ]
        .into_iter()
        .filter(|made| {
            made.path(&path).exists()
                && (*made != super::Made::Review
                    || recordings
                        .iter()
                        .find(|recording| recording.path == path)
                        .is_none_or(|recording| !recording.check_missing()))
        })
        .map(|made| (made_index(made), made.word()))
        .collect();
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
            } else if let Some(event) = book.event_of_marker(&suggestion.key) {
                MarkerAction::Added(event.id.clone())
            } else {
                MarkerAction::Add(suggestion.clone())
            };
            MarkerLine {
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
                super::Made::Summary | super::Made::Marked | super::Made::Review
            ),
            part: reading.part,
            times: reading.parts.iter().map(|(time, _)| time.clone()).collect(),
            body: shown.body.clone(),
        })
    }

    /// `Back to recordings`.
    pub fn gv_close_reading(&mut self) {
        self.reading = None;
    }

    /// Another text of the same recording.
    pub fn gv_read_made(&mut self, made: u8) {
        let Some(path) = self
            .reading
            .as_ref()
            .map(|reading| reading.recording.clone())
        else {
            return;
        };
        if let Some(recording) = self
            .recordings
            .iter()
            .find(|recording| recording.path == path)
            .cloned()
        {
            let previous = self.reading.take().expect("the open reading");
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
                    .filter_map(|(part, (at, _))| {
                        Some((super::part_seconds(at)?.abs_diff(time), part))
                    })
                    .min()
                    .map_or(0, |(_, part)| part);
            }
        }
    }

    /// Earlier, Later, or a time.
    pub fn gv_read_part(&mut self, part: usize) {
        if let Some(reading) = &mut self.reading
            && part < reading.parts.len()
        {
            reading.part = part;
        }
    }

    /// A summary's `Add to notes`.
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

    /// The app's own write of `words` into the note, as a summary's `Add to notes` makes it
    /// (`add_to_note`), for a test with no processed recording.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_add_to_note(&mut self, words: &str) -> bool {
        self.add_to_note(words, "Recording summary".to_owned())
    }

    /// The delete dialog's recording, while it is open.
    pub fn gv_confirm_delete(&self) -> Option<String> {
        self.confirm_delete
            .as_ref()
            .map(|shown| crate::sessions::recording_title(&shown.path))
    }

    /// Whether the delete dialog's recording goes to the system Trash (else its disk has no
    /// Trash, and the delete is for good).
    pub fn gv_delete_to_trash(&self) -> bool {
        self.confirm_delete
            .as_ref()
            .is_some_and(|shown| shown.bin.is_trash())
    }

    /// `Keep the recording`.
    pub fn gv_keep_recording(&mut self) {
        self.confirm_delete = None;
    }

    /// `Delete recording` (`delete_dialog`).
    pub fn gv_delete_recording(&mut self) {
        let Some(shown) = self.confirm_delete.take() else {
            return;
        };
        let path = shown.path.clone();
        if !self.require_idle_recording(&path) {
            return;
        }
        self.reading = None;
        if self.processed_recording.as_deref() == Some(path.as_path()) {
            self.processed_session = None;
            self.processed_recording = None;
            self.job_done = false;
            self.job_warned = false;
        }
        // The words name what became of each file: what went, what stayed and why.
        let deleted = crate::sessions::delete_recording(&shown);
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

/// One row of the templates list.
pub struct TemplateRow {
    pub editable: bool,
    pub name: String,
    /// `Campaign` or `Built-in`.
    pub kind: &'static str,
    pub selected: bool,
}

/// The shown template, as its editor draws it.
pub struct TemplateView {
    pub name: String,
    /// A campaign template: its file, its draft's words and state, and its menu's word
    /// (`Delete`, or `Go back to built-in`).
    pub file: Option<(PathBuf, Snapshot, DraftState, &'static str)>,
    /// A built-in template: its words, read-only, with `Customize`.
    pub built_in: Option<&'static str>,
}

impl Sessions {
    pub fn gv_template_rows(&self) -> Vec<TemplateRow> {
        self.templates
            .iter()
            .map(|template| TemplateRow {
                editable: template.path.is_some(),
                name: template.name.clone(),
                kind: if template.path.is_some() {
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

    /// A press on a template's row.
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

    /// The shown template, choosing the first when none is.
    pub fn gv_template(&mut self) -> Option<TemplateView> {
        if self.template.is_none()
            && let Some(first) = self.templates.first().map(|t| t.name.clone())
        {
            self.select_template(&first);
        }
        let name = self.template.as_ref()?;
        let built_in = crate::sessions::BUILT_IN_TEMPLATES
            .iter()
            .find(|(other, _)| *other == name)
            .map(|(_, words)| *words);
        // A missing file leaves a draft even when the template list no
        // longer contains its row. Keep the words and choices in the pane.
        let file = self.template_draft.as_ref().map(|draft| {
            (
                draft.path.clone(),
                draft.body.snapshot(),
                draft.state.clone(),
                if built_in.is_some() {
                    "Go back to built-in"
                } else {
                    "Delete"
                },
            )
        });
        Some(TemplateView {
            name: name.clone(),
            built_in: built_in.filter(|_| file.is_none()),
            file,
        })
    }

    /// A delayed edit or Undo belongs to the file its editor showed. Only a change
    /// to that file starts the save timer and ends its delete result.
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

    /// Ctrl+S in the template.
    pub fn gv_save_template(&mut self) {
        if !self.modal
            && let Some(draft) = &mut self.template_draft
        {
            draft.save();
        }
    }

    /// `Customize`, `Delete` or `Go back to built-in` of the shown template.
    pub fn gv_customize_template(&mut self) {
        if let Some(index) = self
            .template
            .as_ref()
            .and_then(|name| self.templates.iter().position(|t| &t.name == name))
        {
            self.customize_template(index);
        }
    }

    /// The word of the delete that template `name` offers (`Delete`, or `Go back to built-in`
    /// for a customized built-in), or None: a built-in template has no file to delete.
    pub fn gv_template_delete_word(&self, name: &str) -> Option<&'static str> {
        let template = self.templates.iter().find(|t| t.name == name)?;
        template.path.as_ref()?;
        let built_in = crate::sessions::BUILT_IN_TEMPLATES
            .iter()
            .any(|(other, _)| *other == name);
        Some(if built_in {
            "Go back to built-in"
        } else {
            "Delete"
        })
    }

    /// The words a template's row read (`Template::body`), for its row command to delete by
    /// (`gv_delete_template_row`). None for a built-in template.
    pub fn gv_template_read(&self, name: &str) -> Option<String> {
        let template = self.templates.iter().find(|t| t.name == name)?;
        template.path.as_ref()?;
        Some(template.body.as_str().to_owned())
    }

    /// A template row's Delete: the file goes only while it holds `read`, the bytes the row
    /// read when the DM acted (`gv_template_read`), so a sync edit since keeps its words and
    /// the refusal says why. The editor's draft is used only when the editor shows this
    /// template; another template is not chosen to borrow its baseline.
    pub fn gv_delete_template_row(&mut self, name: &str, read: String) {
        if self.gv_template_delete_word(name).is_none() {
            return;
        }
        let shown = self.new_template.is_none() && self.template.as_deref() == Some(name);
        if shown {
            self.gv_delete_template();
        } else if let Some(index) = self.templates.iter().position(|t| t.name == name) {
            self.delete_template_read(index, Some(read));
        }
    }

    /// A press from the editor belongs to the file the button was drawn for.
    pub fn gv_delete_shown_template(&mut self, path: &Path) {
        if self.new_template.is_none()
            && self
                .template_draft
                .as_ref()
                .is_some_and(|draft| draft.path == path)
        {
            self.gv_delete_template();
        }
    }

    pub fn gv_delete_template(&mut self) {
        if let Some(index) = self
            .template
            .as_ref()
            .and_then(|name| self.templates.iter().position(|t| &t.name == name))
        {
            self.delete_template(index);
        }
    }

    /// The New template form's name, while it is open.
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

    /// The New template form's Create.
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

    /// The empty page's footer (`deleted_messages`): the last session's delete, with its Undo.
    pub fn gv_deleted_footer(&self) -> Vec<FooterLine> {
        let frame = PaneFrame::new();
        self.deleted_messages(&frame).into_plain()
    }

    /// A press in the empty page's footer (`deleted_press`).
    pub fn gv_deleted_press(&mut self, press: FooterPress) {
        self.deleted_press(press);
    }

    /// The templates list's footer (`list_messages`): a deleted template's Undo.
    pub fn gv_template_list_footer(&self) -> Vec<FooterLine> {
        let frame = PaneFrame::new();
        let messages = self.list_messages(&frame);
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
                DraftState::Failed("Not saved. The disk is full.".to_owned()),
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
        let (named, unnamed) = shows(conflict, false, None, "This note changed on disk.");
        assert!(named && unnamed, "a template's warning keeps its words");
        assert!(
            shows(
                DraftState::Failed("Not saved. The disk is full.".to_owned()),
                false,
                None,
                "Template “Session 1 - Ash” was not saved. The disk is full."
            )
            .0
        );
    }
}
