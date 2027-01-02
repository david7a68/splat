//! The forms for a session's details, one for each session and one for a new session. The words
//! stay when the DM leaves a form, and come back after a close.
use super::*;
use crate::design::colors;
use crate::lookup::ContentIndex;
use splat_content_ui::note_draft::{Backup, FileDraft};
use splat_content_ui::note_template::Date;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Form {
    pub editing: Option<Note>,
    pub number: String,
    pub title: String,
    pub date: String,
    pub template: String,
    #[serde(skip)]
    pub error: Option<String>,
    /// The last run left it open, and the DM has not left it since.
    #[serde(skip)]
    pub(super) recovered: bool,
    opened: [String; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    Number,
    Title,
    Date,
    Template,
}

/// The field of the form that takes the keyboard in the next frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormFocus {
    /// A title that the DM did not change is selected: the first letter replaces it.
    Title,
    /// The DM goes on with the title. Nothing is selected.
    TitleEnd,
    Date,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseWork {
    Form(Option<Uuid>),
    Note,
    Template,
    /// The words of the Scene field of this session.
    Scene(Uuid),
}

impl Form {
    fn of(editing: Option<Note>, number: u32, date: String, template: String) -> Self {
        let title = editing.as_ref().map(|note| note.title.clone());
        let title = title.unwrap_or_default();
        let mut form = Self {
            editing,
            number: number.to_string(),
            title,
            date,
            template,
            error: None,
            recovered: false,
            opened: Default::default(),
        };
        form.opened = form.words().map(str::to_owned);
        form
    }

    fn words(&self) -> [&str; 4] {
        [&self.number, &self.title, &self.date, &self.template]
    }

    pub fn changed(&self) -> bool {
        self.words() != self.opened.each_ref().map(String::as_str)
    }

    /// Its choices keep this one while it is open, also when the DM chose another.
    pub fn opened_template(&self) -> &str {
        &self.opened[3]
    }

    fn date_changed(&self) -> bool {
        let [_, _, opened, _] = &self.opened;
        self.date != *opened
    }

    /// The day that the date names. Without a year it is the nearest one, or with `to_come` the
    /// next. A date that the DM did not change is what the note says: Splat guesses nothing in it.
    fn day(&self, to_come: bool) -> Option<Date> {
        if !self.date_changed() {
            return Date::parse(&self.date);
        }
        let today = Date::parse(&crate::hermetic::today())?;
        Date::typed(&self.date, today, to_come)
    }

    pub fn owner(&self) -> Option<Uuid> {
        self.editing.as_ref().map(|note| note.id)
    }

    fn label(&self, sessions: &Sessions) -> String {
        let label = self
            .editing
            .as_ref()
            .map(|note| sessions.distinct_label(note));
        label.unwrap_or_else(|| "New session".to_owned())
    }

    fn close_line(&self, label: &str) -> String {
        match (&self.editing, self.title.trim()) {
            (Some(_), _) => format!("Changes to “{label}” are not saved."),
            (None, "") => "A new session is not made yet.".to_owned(),
            (None, title) => format!("The new session “{title}” is not made yet."),
        }
    }
}

fn capture<K: Clone + PartialEq + serde::Serialize>(
    checkpoint: &mut Checkpoint<(K, PathBuf, BackupRevision)>,
    copy: splat_content::recovery::Claim,
    drafts: &mut splat_content::recovery::Drafts,
    open: Option<(K, &Draft)>,
    folder: &Path,
) {
    let open = open
        .filter(|(_, draft)| draft.pending_words())
        .map(|(key, draft)| {
            let path = draft.path.strip_prefix(folder);
            (key, path.unwrap_or(&draft.path).to_owned(), draft)
        });
    let key = open.clone();
    let key = key.map(|(key, path, draft)| (key, path, draft.backup_revision()));
    checkpoint.capture(copy, drafts, key, || {
        open.map(|(key, path, draft)| (key, path, draft.backup()))
    });
}

/// The question where the open fight belongs. Another act on the new session leaves it.
const RUN_STAYS: &str = "open fight stays";

impl Sessions {
    pub fn gv_form_open(&self) -> bool {
        self.form.is_some() && !self.gv_locked()
    }

    pub fn gv_form_heading(&self) -> Option<&'static str> {
        let form = self.form.as_ref().filter(|_| !self.gv_locked())?;
        Some(match form.editing {
            Some(_) => "Unsaved changes",
            None => "New session",
        })
    }

    pub fn gv_editing_details(&self) -> bool {
        self.view == View::Notes
            && self.gv_form_open()
            && self.form.as_ref().and_then(Form::owner) == self.selected
            && self.session_open()
            && !self.folder_missing()
    }

    pub fn form_ready(&self, index: Option<&ContentIndex>) -> Result<Option<String>, &'static str> {
        let Some(form) = &self.form else {
            return Ok(None);
        };
        let number = self.check_form(form, index)?;
        let folder = self.folder.as_ref().filter(|_| form.editing.is_none());
        Ok(folder.map(|folder| {
            let path = super::super::note_path(folder, number, &form.title);
            let shown = path.strip_prefix(folder).unwrap_or(&path);
            shown.display().to_string()
        }))
    }

    /// A planned session takes the next `3 january`, and each other one the nearest.
    pub fn form_day(&self, form: &Form, book: &Book) -> Option<Date> {
        let planned = |id| self.stage(id, book) == Some(play::Stage::Planned);
        form.day(form.owner().is_none_or(planned))
    }

    fn check_form(&self, form: &Form, index: Option<&ContentIndex>) -> Result<u32, &'static str> {
        if self.folder_missing() {
            return Err("The session folder is not available.");
        }
        if self.folder_refusal().is_some() {
            return Err("Check the session folder in Campaign.");
        }
        if form.owner().is_some_and(|id| self.place_of(id).is_none()) {
            return Err("This session is gone from the folder.");
        }
        let number = form.number.trim().parse();
        let number = number.map_err(|_| "Enter the session number as a whole number.")?;
        if form.day(false).is_none() {
            return Err(match form.date_changed() {
                true => "Enter a date such as 3 January or 2027-01-03.",
                false => "The date in the note is not a valid day. Enter one such as 2027-01-03.",
            });
        }
        if form.editing.is_none() && self.folder.is_some() {
            if self.template_error().is_some() {
                return Err("Check the Templates folder and try again.");
            }
            let template = self.listed_template(&form.template);
            let template =
                template.ok_or("The chosen template is gone from the folder. Choose another.")?;
            if template.body.is_err() {
                return Err("Try again or choose another template.");
            }
            template.purpose(index).for_session()?;
        }
        Ok(number)
    }

    /// The line under the fields in the header: why they cannot be saved, or the day of a date that
    /// the DM changed.
    pub fn details_line(&self, book: &Book) -> Option<Result<String, &'static str>> {
        let form = self.form.as_ref().filter(|_| self.gv_editing_details())?;
        if let Err(why) = self.check_form(form, None) {
            return Some(Err(why));
        }
        let day = self.form_day(form, book).filter(|_| form.date_changed());
        day.map(|day| Ok(day.words()))
    }

    pub fn gv_step_date(&mut self, forward: bool, book: &Book) {
        let day = self.form.as_ref();
        let day = day.and_then(|form| self.form_day(form, book));
        if let Some(day) = day {
            self.gv_form_set(FormField::Date, &day.stepped(forward));
        }
    }

    /// The first new word in a form ends the Undo of its last discard. To open the form does not.
    pub fn gv_form_set(&mut self, field: FormField, words: &str) {
        let Some(form) = &mut self.form else {
            return;
        };
        let old = match field {
            FormField::Number => &mut form.number,
            FormField::Title => &mut form.title,
            FormField::Date => &mut form.date,
            FormField::Template => &mut form.template,
        };
        if old != words {
            words.clone_into(old);
            let owner = form.owner();
            self.acts.changed(form_key(owner));
        }
    }

    /// Keep the one new session first, so the page need not scan all the detail drafts.
    pub fn held_new(&self) -> Option<&Form> {
        self.other_forms
            .first()
            .filter(|form| form.owner().is_none())
    }

    pub fn leave_form(&mut self) {
        if let Some(mut form) = self.form.take().filter(Form::changed) {
            form.recovered = false;
            let first = form.owner().is_none();
            self.other_forms.push(form);
            if first {
                let last = self.other_forms.len() - 1;
                self.other_forms.swap(0, last);
            }
        }
    }

    fn resume_form(&mut self, session: Option<Uuid>) -> bool {
        if self
            .form
            .as_ref()
            .is_some_and(|form| form.owner() != session)
        {
            self.leave_form();
        }
        if self.form.is_none() {
            let mut others = self.other_forms.iter();
            if let Some(at) = others.position(|form| form.owner() == session) {
                self.form = Some(self.other_forms.swap_remove(at));
                // The line that leads to a form after a restart ends when the form opens.
                self.acts.changed(form_key(session));
            }
        }
        self.form.is_some()
    }

    pub fn gv_form_cancel(&mut self) {
        let Some(form) = self.form.take().filter(Form::changed) else {
            return;
        };
        let owner = form.owner();
        let (name, words) = if let Some(note) = &form.editing {
            let name = format!("details for {}", self.distinct_label(note));
            let words = format!("Discarded {name}.");
            (name, words)
        } else {
            let name = match form.title.trim() {
                "" => "New session",
                title => title,
            };
            (name.to_owned(), crate::design::discarded_draft(name))
        };
        let undo = format!("Undo discard of {name}");
        self.acts
            .done(form_key(owner), words, undo, move |sessions| {
                let typed = sessions.form.as_ref().is_some_and(Form::changed);
                if typed || sessions.gv_locked() {
                    return Err("Finish the open form or note first.".to_owned());
                }
                if let Some(id) = owner {
                    // Undo restores the form even without its note. Only saving needs the note.
                    // Leaving the other note can discover a conflict on its first save.
                    sessions.select(Some(id));
                    if sessions.selected != owner || sessions.gv_locked() {
                        return Err("Finish the open form or note first.".to_owned());
                    }
                }
                sessions.view = View::Notes;
                sessions.form = Some(form.clone());
                sessions.focus_form = Some(FormFocus::Title);
                Ok(())
            });
        self.acts.owned_by(owner.unwrap_or(super::files::EACH_PAGE));
    }

    pub fn gv_open_form(&mut self) {
        self.focus_form = Some(FormFocus::Title);
        if self.resume_form(None) {
            return;
        }
        self.flush();
        self.read_folder();
        if self.folder_refusal().is_some() {
            self.focus_form = None;
            return;
        }
        let number = self.notes.iter().map(|note| note.number).max();
        // The first session follows the notes that are not sessions yet.
        let number = number.unwrap_or_else(|| self.old_notes().last_number()) + 1;
        let last = self.notebook().and_then(|book| book.template.as_deref());
        let first = super::super::BUILT_IN_TEMPLATES[0].0;
        let template = match last {
            Some(name)
                if self.listed_template(name).is_some() || self.template_error().is_some() =>
            {
                name
            }
            _ => first,
        };
        let today = crate::hermetic::today();
        let days = self.notes.iter().filter_map(|note| Date::parse(&note.date));
        let date = Date::parse(&today).map(|today| Date::next_likely(days, today));
        let date = date.map_or(today, |date| date.0.to_string());
        self.form = Some(Form::of(None, number, date, template.to_owned()));
    }

    pub fn gv_edit_details(&mut self) {
        self.focus_form = Some(FormFocus::Title);
        if !self.resume_form(self.selected)
            && let Some(note) = self.gv_selected_note()
        {
            let (number, date) = (note.number, note.date.clone());
            self.form = Some(Form::of(Some(note.clone()), number, date, String::new()));
        }
    }

    pub fn gv_edit_date(&mut self) {
        self.gv_edit_details();
        self.focus_form = Some(FormFocus::Date);
    }

    pub fn gv_form_create(&mut self, book: &Book, index: Option<&ContentIndex>) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        if form.editing.is_none() {
            self.read_templates();
        }
        let ready = self.check_form(&form, index).ok();
        let Some((number, day)) = ready.zip(self.form_day(&form, book)) else {
            self.form = Some(form);
            return;
        };
        let day = day.0.to_string();
        let made = match form.editing.clone() {
            Some(note) => self.save_details(&note, &form, number, &day),
            None => self.create_session(&form, number, &day),
        };
        let id = match made {
            Ok(id) => id,
            Err(error) => {
                form.error = Some(error);
                self.focus_form = Some(FormFocus::Title);
                self.form = Some(form);
                return;
            }
        };
        self.refresh();
        self.select(Some(id));
        if form.editing.is_none() {
            self.say_where_the_run_stays(id, book);
            if self.selected == Some(id) {
                self.gv_cancel_note_jump();
                let draft = self.draft.as_ref();
                self.focus_notes =
                    draft.map(|draft| note::NoteLine::Created(draft.body.revision()));
            }
            if let Some(campaign) = &self.campaign {
                self.notebooks.entry(campaign.id).or_default().template = Some(form.template);
            }
        }
    }

    /// The details and the heading change as one act of the note, so the live section follows them.
    fn save_details(
        &mut self,
        note: &Note,
        form: &Form,
        number: u32,
        day: &str,
    ) -> Result<Uuid, String> {
        let id = note.id;
        self.flush();
        if self.gv_locked() {
            return Err("Choose what to do with the unsaved notes first.".to_owned());
        }
        let campaign = self.campaign.clone();
        let title = form.title.trim();
        let old = self.distinct_label(note);
        let mut act = self
            .with_note(id, |draft| {
                draft.change_details(note, title, day, number, Names::of(campaign.as_ref()))
            })
            .map_err(|fault| fault.words().to_owned())?;
        let mut now = note.clone();
        (now.number, now.title) = (number, title.to_owned());
        let renamed = note.label() != now.label();
        let new = if renamed {
            let label = now.label();
            let shared = self
                .notes
                .iter()
                .any(|other| other.id != id && other.label() == label);
            now.label_in(self.folder.as_deref(), shared)
        } else {
            old.clone()
        };
        let (words, undo) = if renamed {
            let mut words = format!("Renamed “{old}” to “{new}”.");
            if note.date != day {
                words.push_str(&format!(" Changed the date to {day}."));
            }
            (words, format!("Undo rename {new}"))
        } else if note.date != day {
            let words = format!("Changed the date of “{new}” to {day}.");
            (words, format!("Undo date of {new}"))
        } else {
            return Ok(id);
        };
        self.left().remove(&id.to_string());
        let redo = if title != note.title {
            design::acts::Redo::copy(title)
        } else {
            design::acts::Redo::NoWords
        };
        self.acts.swap(id, words, undo, redo, move |sessions| {
            let mut forms = sessions.form.iter().chain(&sessions.other_forms);
            if forms.any(|form| form.owner() == Some(id) && form.changed()) {
                return Err("Save or discard the details of this session first.".to_owned());
            }
            // The picker reads the file, so words typed a moment ago must not hold the save back.
            sessions.flush();
            sessions.swap_note(&mut act)?;
            sessions.form.take_if(|form| form.owner() == Some(id));
            sessions.refresh();
            Ok(())
        });
        Ok(id)
    }

    fn create_session(&mut self, form: &Form, number: u32, day: &str) -> Result<Uuid, String> {
        let folder = self.folder.as_ref().ok_or("No session folder.")?;
        let template = self
            .listed_template(&form.template)
            .expect("the checked template");
        let template = template
            .body
            .as_ref()
            .map_err(Clone::clone)?
            .source
            .as_str();
        let new = NewNote {
            number,
            title: &form.title,
            date: day,
            campaign: self.campaign_name(),
            template,
        };
        let note = crate::sessions::create_note_in(folder, &new, self.campaign.as_ref())?;
        if self.notes.is_empty()
            && self.running.is_some()
            && self.run_destination().is_none()
            && self.resume_offer().is_none()
            && note.date == crate::hermetic::today()
        {
            self.play_for_activity(note.id, note.label());
        } else if self.resume_offer().is_none()
            && self.explicit_play().is_none()
            && self.play_lock().is_none()
        {
            self.choose(None);
        }
        Ok(note.id)
    }

    pub(super) fn say_where_the_run_stays(&mut self, new: Uuid, book: &Book) {
        if let Some(fight) = &book.open_fight
            && let Some(session) = book.run_session(fight.id).filter(|session| *session != new)
            && let Some(label) = self.distinct_name(session)
        {
            let words = format!("{} stays in {label}.", fight.name);
            let run = fight.id;
            self.stays = Some((run, session));
            self.acts.ask(RUN_STAYS, words);
            self.acts.owned_by(new);
            self.acts.offer("Move it here", move |sessions| {
                sessions.wants_move_run = Some((run, new));
            });
        }
    }

    /// The question ends when its fight closes or is in another session.
    pub(super) fn follow_run_that_stays(&mut self, book: &Book) {
        if let Some((run, session)) = self.stays
            && (book.open_id() != Some(run) || book.run_session(run) != Some(session))
        {
            self.stays = None;
            self.acts.changed(RUN_STAYS);
        }
    }

    pub(super) fn move_run_here(&mut self, book: &mut Book) {
        let Some((run, session)) = self.wants_move_run.take() else {
            return;
        };
        if book.open_id() == Some(run) && self.selected == Some(session) {
            let name = self.added_to_name(Some(session));
            let name = name.unwrap_or_else(|| "Session 1".to_owned());
            if book.move_run_to_session(run, session, &name) {
                self.event_act = book.acts.newest_first().next().map(|act| act.id);
            }
        }
    }

    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let campaign = self.campaign_id();
        if campaign.is_none() || drafts.campaign() != campaign {
            return;
        }
        let before = (self.selected, self.form.is_some());
        type Lines = (Option<(Uuid, String)>, BTreeMap<Uuid, String>);
        let (scenes, work) = drafts.claim::<Lines>(&self.draft_editor, DraftKind::SESSION_SCENES);
        if let Some((active, others)) = work {
            self.scene_drafts.restore(active, others);
            // Keep the active owner through failed scans. A later selection
            // replaces it in SceneDrafts, just as it does during editing.
            if !self.folder_read_failed() || self.selected.is_some() {
                self.resume_scene();
            }
        }
        let (session, work) =
            drafts.claim::<(Option<Form>, Vec<Form>)>(&self.draft_editor, DraftKind::SESSION_FORM);
        if let Some((active, others)) = work {
            self.other_forms = others;
            if let Some(mut form) = active {
                form.recovered = true;
                let owner = form.owner();
                if let Some(id) =
                    owner.filter(|id| self.folder.is_none() || self.place_of(*id).is_some())
                {
                    self.select(Some(id));
                }
                self.form = Some(form);
                self.keep_editing(CloseWork::Form(owner));
            }
        }
        // Forms belong to the campaign. File-backed drafts need its folder.
        if let Some(folder) = self.folder.clone() {
            self.recover_note(drafts, &folder);
            self.recover_template(drafts, &folder.join(super::super::TEMPLATES));
        }
        if before != (self.selected, self.form.is_some()) {
            self.show_play_that_waits();
        }
        let form = self.unsent_form();
        let any = form.is_some() || !self.other_forms.is_empty();
        session.changes(drafts, any, || (form, &self.other_forms));
        if self.folder.is_none() {
            scenes.unchanged(drafts);
            return;
        }
        let lines = self.scene_drafts.backup();
        scenes.changes(drafts, lines.is_some(), || lines);
    }

    pub(super) fn resume_scene(&mut self) {
        if let Some((id, _)) = self.scene_drafts.line()
            && self.gv_note_of(id).is_some()
        {
            self.select(Some(id));
            self.agenda = true;
        } else {
            self.scene_drafts.select(self.selected);
        }
    }

    /// Play that waits shows before the recovered work. The work stays with its own session, and a
    /// line leads to the form.
    fn show_play_that_waits(&mut self) {
        let Some(waits) = self.resume_offer().map(|place| place.session) else {
            return;
        };
        let gone = self.place_of(waits).is_none();
        let form = self.form.as_ref();
        if let Some(form) = form.filter(|form| gone || form.owner() != Some(waits)) {
            let owner = form.owner();
            // The words wait for the DM, so the line stays until the form opens.
            self.acts
                .ask(form_key(owner), form.close_line(&form.label(self)));
            self.leave_form();
            self.acts.owned_by(super::files::EACH_PAGE);
            self.acts.offer("Continue editing", move |sessions| {
                sessions.keep_editing(CloseWork::Form(owner));
                sessions.asks.push(Ask::SessionsPage);
            });
        }
        self.select(Some(waits));
    }

    fn recovered_draft(&self, path: &Path, owner: Option<Uuid>, backup: Backup) -> Draft {
        let core = FileDraft::recover(
            self.file_owner(),
            path,
            crate::sessions::SessionNote,
            owner,
            backup,
        );
        self.owned_draft(Draft::from_core(core))
    }

    fn recover_note(&mut self, drafts: &mut splat_content::recovery::Drafts, folder: &Path) {
        let (copy, work) =
            drafts.claim::<(Uuid, PathBuf, Backup)>(&self.draft_editor, DraftKind::SESSION_NOTE);
        if let Some((id, relative, backup)) = work {
            let note = self.gv_note_of(id).filter(|note| note.also.is_empty());
            let path = note.map_or_else(|| folder.join(relative), |note| note.path.clone());
            if !path.starts_with(folder) || self.has_unsaved_words() {
                return;
            }
            let draft = self.recovered_draft(&path, Some(id), backup);
            self.select(Some(id));
            if draft.locks() {
                self.gv_cancel_note_jump();
            }
            self.draft = Some(draft);
        }
        let open = self.selected.zip(self.draft.as_ref());
        capture(&mut self.note_copy, copy, drafts, open, folder);
    }

    fn recover_template(&mut self, drafts: &mut splat_content::recovery::Drafts, folder: &Path) {
        let (copy, work) =
            drafts.claim::<(String, PathBuf, Backup)>(&self.draft_editor, DraftKind::TEMPLATE_BODY);
        if let Some((name, file, backup)) = work {
            let path = folder.join(file);
            if path.parent() != Some(folder) || self.template_unsaved() {
                return;
            }
            self.template = Some(name);
            self.template_draft = Some(self.recovered_draft(&path, None, backup));
        }
        let open = self.template.clone().zip(self.template_draft.as_ref());
        capture(&mut self.template_copy, copy, drafts, open, folder);
    }

    fn template_unsaved(&self) -> bool {
        self.template_draft
            .as_ref()
            .is_some_and(Draft::pending_words)
    }

    fn unsent_form(&self) -> Option<&Form> {
        self.form.as_ref().filter(|form| form.changed())
    }

    pub(super) fn unsent_forms(&self) -> impl Iterator<Item = &Form> {
        self.unsent_form().into_iter().chain(&self.other_forms)
    }

    fn named_forms(&self) -> impl Iterator<Item = (&Form, String)> {
        let mut counts = HashMap::new();
        for form in self.unsent_forms() {
            *counts.entry(form.label(self)).or_insert(0) += 1;
        }
        self.unsent_forms().map(move |form| {
            let mut label = form.label(self);
            if let Some(note) = &form.editing
                && counts[&label] > 1
            {
                label.push_str(&format!(" · {}", self.relative_file(&note.path)));
            }
            (form, label)
        })
    }

    pub(super) fn has_unsent_forms(&self) -> bool {
        self.unsent_form().is_some() || self.has_unsent_scene()
    }

    pub(super) fn has_unsent_scene(&self) -> bool {
        self.scene_field()
            .is_some_and(|(_, words)| !words.is_empty())
    }

    /// Each form and file that is not saved: its name, the words of the close prompt, and advice.
    pub fn unsaved_work(&self) -> Vec<(CloseWork, String, String, String)> {
        let forms = self.named_forms().map(|(form, label)| {
            let line = form.close_line(&label);
            let name = match (&form.editing, form.title.trim()) {
                (Some(_), _) => format!("{label} · Details"),
                (None, "") => label,
                (None, title) => title.to_owned(),
            };
            (CloseWork::Form(form.owner()), name, line, String::new())
        });
        let mut items: Vec<_> = forms.collect();
        for (item, draft) in self.pending_files() {
            let name = crate::sessions::file_stem(&draft.path);
            let (label, line) = if item == CloseWork::Note {
                let title = self.note_name().unwrap_or_else(|| name.clone());
                let line = format!("Notes in “{title}” are not saved.");
                let name = if self.selected.is_some_and(|id| self.shares_label(id)) {
                    title
                } else {
                    name
                };
                (name, line)
            } else {
                let line = format!("Template “{name}” is not saved.");
                (name, line)
            };
            let advice = match &draft.state {
                DraftState::Failed(_) => {
                    let error = draft.problem().unwrap_or_default();
                    error.trim_start_matches("Not saved. ").to_owned()
                }
                DraftState::Conflict { .. } => {
                    "The file changed on disk. Compare both copies before saving.".to_owned()
                }
                DraftState::Missing { .. } => self.recreation_advice(draft),
                _ => String::new(),
            };
            items.push((item, label, line, advice));
        }
        items.extend(self.scene_work());
        items
    }

    fn scene_work(&self) -> impl Iterator<Item = (CloseWork, String, String, String)> {
        // A repeated opening can fill the entire preview. Keep the owner and the first
        // words after the common start, even when it runs past the end of the preview.
        let mut starts: HashMap<String, (&str, Option<usize>)> = HashMap::new();
        let scenes = self
            .scene_drafts
            .texts()
            .map(|(id, words)| {
                let name = design::short_name(words, "New scene");
                starts
                    .entry(name.clone())
                    .and_modify(|(first, shared)| {
                        let common = first
                            .split_whitespace()
                            .zip(words.split_whitespace())
                            .take_while(|(a, b)| a == b)
                            .count();
                        *shared = Some(shared.unwrap_or(common).min(common));
                    })
                    .or_insert((words, None));
                (id, words, name)
            })
            .collect::<Vec<_>>();
        scenes.into_iter().map(move |(id, words, scene)| {
            let session = self.scene_owner_name(id);
            let session = session.unwrap_or_else(|| format!("Missing session {id}"));
            let line = format!("The new scene for “{session}” is not added to the plan yet.");
            let scene = if let Some(skip) = starts[&scene].1 {
                let rest = words
                    .split_whitespace()
                    .skip(skip.saturating_sub(2))
                    .collect::<Vec<_>>()
                    .join(" ");
                let preview = if skip <= 2 || rest.is_empty() {
                    scene
                } else {
                    format!("…{}", design::short_name(&rest, "New scene"))
                };
                format!("{session} · {preview}")
            } else {
                scene
            };
            (CloseWork::Scene(id), scene, line, String::new())
        })
    }

    pub fn can_save_on_close(&self, item: CloseWork) -> bool {
        match item {
            CloseWork::Form(owner) => self.form.as_ref().is_some_and(|form| {
                self.other_forms.is_empty()
                    && owner.is_some()
                    && form.owner() == owner
                    && self.check_form(form, None).is_ok()
            }),
            _ => (self.edited_files()).any(|(of, draft)| of == item && draft.can_save()),
        }
    }

    pub fn save_for_close(&mut self, save_details: bool, book: &Book) -> bool {
        self.flush();
        if self.busy_with_edit() {
            return false;
        }
        if save_details {
            if !self.can_save_on_close(CloseWork::Form(self.selected)) {
                return false;
            }
            self.gv_form_create(book, None);
        }
        !save_details || self.form.is_none()
    }

    pub fn keep_editing(&mut self, item: CloseWork) {
        match item {
            CloseWork::Template => {
                self.view = View::Templates;
                self.templates_list_only = false;
                self.new_template = None;
            }
            CloseWork::Form(owner) => {
                if self.form.as_ref().is_none_or(|form| form.owner() != owner) {
                    if !self.other_forms.iter().any(|form| form.owner() == owner) {
                        return;
                    }
                    if owner.is_some() {
                        self.select(owner);
                        if self.selected != owner {
                            return;
                        }
                    }
                    self.leave_form();
                    self.resume_form(owner);
                }
                self.view = View::Notes;
                self.focus_form = Some(FormFocus::Title);
            }
            CloseWork::Note => {
                self.uncover_note();
                self.gv_cancel_note_jump();
                self.refocus_note = true;
            }
            CloseWork::Scene(id) => {
                self.view = View::Notes;
                self.select(Some(id));
                // A note that waits for the DM keeps its place, and says why.
                if self.selected == Some(id) {
                    self.uncover_note();
                    self.agenda = true;
                    self.open_scene_field();
                }
            }
        }
    }

    /// Show the note of the open session. Only its own details stay with it: another form waits.
    fn uncover_note(&mut self) {
        self.view = View::Notes;
        let owner = self.unsent_form().map(Form::owner);
        if owner.is_none_or(|owner| owner != self.selected && !self.gv_locked()) {
            self.leave_form();
        }
    }

    pub fn edited_files(&self) -> impl Iterator<Item = (CloseWork, &Draft)> {
        let note = self.draft.iter().map(|draft| (CloseWork::Note, draft));
        let template = self.template_draft.iter();
        note.chain(template.map(|draft| (CloseWork::Template, draft)))
    }

    /// Drafts and World file actions protect the same unfinished words.
    pub(super) fn pending_files(&self) -> impl Iterator<Item = (CloseWork, &Draft)> {
        self.edited_files()
            .filter(|(_, draft)| draft.pending_words())
    }

    pub fn busy_with_edit(&self) -> bool {
        self.edited_files().any(|(_, draft)| draft.locks())
    }

    pub fn attention_files(
        &self,
    ) -> impl Iterator<Item = (CloseWork, Status<'static>, &'static str)> {
        let files = self.edited_files();
        let files = files.filter(|(_, draft)| draft.locks());
        files.map(|(owner, draft)| {
            let word = match (owner, draft.state.is_conflict()) {
                (CloseWork::Template, true) => "Template changed",
                (CloseWork::Template, false) => "Template not saved",
                (_, true) => "Notes changed",
                (_, false) => "Notes not saved",
            };
            (owner, Self::note_state_status(draft), word)
        })
    }

    pub fn note_state_status(draft: &Draft) -> Status<'static> {
        match &draft.state {
            DraftState::Clean | DraftState::Saved => Status {
                color: colors().document.clean,
                ..SaveWord::Saved.status()
            },
            DraftState::Unsaved => SaveWord::Edited.status(),
            DraftState::Conflict { .. } => SaveWord::ChangedOnDisk.status(),
            DraftState::Missing { .. } if !draft.pending_words() => Status {
                word: "File missing",
                ..SaveWord::CannotSave.status()
            },
            DraftState::Missing { .. } | DraftState::Failed(_) => SaveWord::NotSaved.status(),
        }
    }
}

fn form_key(session: Option<Uuid>) -> String {
    let session = session.map(|id| id.to_string());
    format!("form:{}", session.as_deref().unwrap_or("new"))
}
