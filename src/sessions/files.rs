//! Acts on the session files, each with one Undo: the DM's choice for a draft whose file
//! changed, a separate copy, deletion, the templates and the session folder.
use super::*;
use crate::sessions::{NoteUndo, StorageCounts, WriteUndo};
use splat_campaign::file_batch::{self, Change, FileAct, Print, trash::Bin};
use std::cell::RefCell;

const CHANGED_SINCE: &str = "The note changed after this. Nothing was put back.";

/// What the last act on an open note left, and the draft's revision that was checked last.
pub(super) enum Left {
    Act(NoteUndo),
    /// A reload or a discard: the draft keeps the words.
    Dropped,
    Overwrote(WriteUndo),
}

impl Left {
    fn live(&self, draft: &Draft) -> bool {
        match self {
            Self::Act(undo) => undo.live(draft),
            Self::Dropped => draft.dropped.is_some(),
            Self::Overwrote(write) => {
                !draft.unsaved() && draft.file_text() == Some(write.written())
            }
        }
    }

    fn undo(&self, draft: &mut Draft) -> Result<(), String> {
        match self {
            Self::Act(undo) => match undo.undo(draft) {
                Ok(()) | Err(ActFault::NotSaved(..)) => Ok(()),
                Err(ActFault::LineChanged) => Err(CHANGED_SINCE.to_owned()),
                Err(fault) => Err(format!("{} Nothing was put back.", fault.words())),
            },
            Self::Dropped if draft.dropped.is_some() => {
                draft.undo_dropped();
                Ok(())
            }
            Self::Dropped => Err(CHANGED_SINCE.to_owned()),
            Self::Overwrote(write) => draft.undo_overwrite(write),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftAct {
    Overwrite,
    Reload,
    SaveAgain,
    SaveMoved,
    Discard,
    Save,
}

/// The files of one session that the DM is asked about before they go.
#[derive(Clone, PartialEq)]
pub struct SessionRemoval {
    pub id: Uuid,
    pub label: String,
    pub files: Vec<(PathBuf, Option<Print>)>,
    pub stays: String,
    pub permanent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderAct {
    Save,
    Move,
    WithoutMoving,
}

pub(super) type FolderFiles = Result<Option<StorageCounts>, String>;

fn template_key(name: &str) -> String {
    format!("template:{name}")
}

impl Sessions {
    /// The act stands in the footer of the open session: it is on that session, or on something
    /// that has no other place. Templates, events and the folder show their own.
    pub fn act_here(&self, act: &design::acts::Act<Self>) -> bool {
        let (kind, id) = act.object.split_once(':').unwrap_or(("", &act.object));
        let id = Uuid::parse_str(id).ok();
        matches!(kind, "" | "form")
            && act.object != "folder"
            && id.is_none_or(|id| Some(id) == self.selected || self.place_of(id).is_none())
    }

    fn draft_for(&mut self, key: &str) -> Option<&mut Draft> {
        if self
            .template
            .as_ref()
            .is_some_and(|name| template_key(name) == key)
        {
            return self.template_draft.as_mut();
        }
        let open = self.selected.is_some_and(|id| id.to_string() == key);
        self.draft.as_mut().filter(|_| open)
    }

    /// Keep what an act left on a note, for `undo_left`.
    pub(super) fn keep_left(&mut self, key: &str, left: Left) {
        let revision = self.draft_for(key).map(|draft| draft.revision());
        self.left
            .insert(key.to_owned(), (left, revision.unwrap_or_default()));
    }

    pub(super) fn undo_left(&mut self, key: &str) -> Result<(), String> {
        let (left, seen) = self.left.remove(key).ok_or(CHANGED_SINCE)?;
        let undone = match self.draft_for(key) {
            Some(draft) => left.undo(draft),
            None => Err("Open the note first.".to_owned()),
        };
        if undone.is_err() {
            self.left.insert(key.to_owned(), (left, seen));
        }
        undone
    }

    /// The file of a note has a new place: the Undo follows it.
    pub(super) fn left_moved(&mut self, id: Uuid, from: &Path, to: &Path) {
        if let Some((Left::Act(undo), _)) = self.left.get_mut(&id.to_string()) {
            undo.moved(from, to);
        }
    }

    /// An act on the open note, with its Undo.
    pub(super) fn note_done(&mut self, words: String, undo: String, act: NoteUndo) {
        if let Some(id) = self.selected {
            self.left_done(id.to_string(), words, undo, Left::Act(act));
        }
    }

    fn left_done(&mut self, key: String, words: String, undo: String, left: Left) {
        self.keep_left(&key, left);
        self.acts
            .done(key.clone(), words, undo, move |s| s.undo_left(&key));
    }

    /// An edit of a note ends the result of the last act on it.
    pub(super) fn follow_left(&mut self) {
        let template = self.template.as_ref().map(|name| template_key(name));
        for key in [self.selected.map(|id| id.to_string()), template]
            .into_iter()
            .flatten()
        {
            let Some((left, seen)) = self.left.remove(&key) else {
                continue;
            };
            match self.draft_for(&key) {
                Some(draft) if draft.revision() != seen && !left.live(draft) => {
                    self.acts.changed(key);
                }
                draft => {
                    let seen = draft.map_or(seen, |draft| draft.revision());
                    self.left.insert(key, (left, seen));
                }
            }
        }
    }

    pub fn editor_draft(&self, template: bool) -> Option<&Draft> {
        match template {
            true => self.template_draft.as_ref(),
            false => self.draft.as_ref(),
        }
    }

    /// The DM's choice for a draft that needs attention, while the draft is as it was shown.
    pub fn draft_act(&mut self, template: bool, revision: u64, act: DraftAct) {
        let key = match template {
            true => self.template.as_ref().map(|name| template_key(name)),
            false => self.selected.map(|id| id.to_string()),
        };
        let name = if template {
            self.template.clone()
        } else {
            self.note_name()
        };
        let draft = if template {
            &mut self.template_draft
        } else {
            &mut self.draft
        };
        let Some(draft) = draft.as_mut().filter(|draft| draft.revision() == revision) else {
            return;
        };
        let mut left = None;
        match act {
            DraftAct::Overwrite => {
                let wrote = draft.overwrite();
                let wrote = wrote.filter(|write| write.written() != write.replaced());
                let words = "Replaced the file with your draft.";
                left = wrote.map(|write| (Left::Overwrote(write), words, "overwrite"));
            }
            DraftAct::Reload => {
                if draft.reload_keeping_undo().is_ok() {
                    let words = "Reloaded from disk. Undo before you edit, open another note or change the file.";
                    left = Some((Left::Dropped, words, "reload"));
                }
            }
            DraftAct::Discard => {
                draft.discard();
                left = Some((Left::Dropped, "Draft discarded.", "discard of"));
            }
            DraftAct::SaveAgain => draft.save_again(),
            DraftAct::SaveMoved => draft.save_moved(),
            DraftAct::Save => draft.save(),
        }
        if let Some((left, words, undo)) = left
            && let Some(key) = key
        {
            let undo = format!("Undo {undo} {}", name.unwrap_or_default());
            self.left_done(key, words.to_owned(), undo, left);
        }
    }

    /// Two files hold one session: give the copy an identity of its own.
    pub fn separate_copy(&mut self, session: Uuid, copy: &Path) {
        let note = self.gv_note_of(session);
        if !note.is_some_and(|note| note.also.iter().any(|path| path == copy)) {
            return;
        }
        let (id, write) = match crate::sessions::new_identity(copy, session) {
            Ok(done) => done,
            Err(why) => return self.acts.refuse(why),
        };
        self.refresh();
        let path = copy.to_owned();
        let words = format!(
            "{} is now a separate session.",
            super::super::path_name(copy)
        );
        self.acts.done(
            copy.display(),
            words,
            "Undo separate session",
            move |sessions| {
                let edited = |form: &Form| {
                    let mut note = form.editing.iter();
                    form.changed() && note.any(|note| note.id == id || note.path == path)
                };
                let draft = sessions.draft.as_ref().filter(|draft| draft.path == path);
                if draft.is_some_and(|draft| draft.unsaved() || sessions.draft_held())
                    || sessions
                        .form
                        .iter()
                        .chain(&sessions.other_forms)
                        .any(edited)
                {
                    return Err("Save or discard this draft to undo.".to_owned());
                }
                write.restore_session()?;
                sessions.refresh();
                Ok(())
            },
        );
    }

    pub fn delete_label(&mut self, id: Uuid) -> &'static str {
        match self.gv_note_of(id) {
            Some(note) if !note.also.is_empty() => "Delete session…",
            _ => "Delete session",
        }
    }

    pub fn delete_blocked(&self, book: &Book, id: Uuid) -> Option<&'static str> {
        if (book.open_id())
            .is_some_and(|run| book.of_run(run).any(|(_, event)| event.is_in(Some(id))))
        {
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

    /// The files of the open session as Splat last read them, or why they must stay.
    fn removal(&mut self, book: &Book, id: Uuid) -> Result<SessionRemoval, String> {
        if let Some(words) = self.delete_blocked(book, id) {
            return Err(words.to_owned());
        }
        self.flush();
        let note = self
            .gv_note_of(id)
            .ok_or("This session is gone from the folder.")?;
        let (label, note) = (note.label(), note.clone());
        if self.has_unsaved_words() {
            return Err(format!(
                "Not deleted. “{label}” has words that are not saved. Save them first."
            ));
        }
        let folder = self.folder.as_deref().ok_or("No session folder.")?;
        let paths = std::iter::once(&note.path).chain(&note.also);
        let files = paths.map(|path| (path.clone(), self.folder_read.note_print(path)));
        let shape = book.shape();
        let of_session = shape.of_session(Some(id));
        let fights = of_session
            .iter()
            .filter(|at| book.events()[**at].run.is_some());
        let fights = fights.count();
        let recordings = crate::sessions::list_recordings(folder, id).len();
        let kept = [
            design::count(fights, "fight", "fights"),
            design::count(
                of_session.len() - fights,
                "Timeline event",
                "Timeline events",
            ),
            design::count(recordings, "recording", "recordings"),
        ];
        let kept: Vec<_> = kept.into_iter().filter(|words| !words.is_empty()).collect();
        let stay = if of_session.len() + recordings == 1 {
            "stays"
        } else {
            "stay"
        };
        let stays = match kept.is_empty() {
            true => String::new(),
            false => format!(" Its {} {stay}.", splat_campaign::and_list(&kept)),
        };
        Ok(SessionRemoval {
            id,
            label,
            files: files.collect(),
            stays,
            permanent: !Bin::of(folder).is_trash(),
        })
    }

    /// Delete a session, or ask first when it has several files or the disk has no Trash.
    pub fn ask_to_delete(&mut self, book: &Book, id: Uuid) {
        if self.form.is_some() || self.gv_locked() {
            return;
        }
        self.select(Some(id));
        if self.selected != Some(id) {
            return;
        }
        match self.removal(book, id) {
            Err(why) => self.acts.refuse(why),
            Ok(ask) if ask.permanent || ask.files.len() > 1 => self.deleting = Some(ask),
            Ok(ask) => self.delete_session(book, &ask),
        }
    }

    pub fn delete_session(&mut self, book: &Book, ask: &SessionRemoval) {
        self.deleting = None;
        let id = ask.id;
        if self.selected != Some(id) || self.form.is_some() {
            return;
        }
        match self.removal(book, id) {
            Ok(now) if now.files == ask.files && now.permanent == ask.permanent => {}
            Ok(_) => {
                let why = "Not deleted. The session files changed. Check the files and try again.";
                return self.acts.refuse(why);
            }
            Err(why) => return self.acts.refuse(why),
        }
        let Some(bin) = self.folder.as_deref().map(Bin::of) else {
            return;
        };
        let (mut trashed, mut gone, mut fault) = (Vec::new(), 0, None);
        for (path, print) in &ask.files {
            let result = match print {
                Some(print) => file_batch::trash_seen(path, print, &bin),
                None => Err(file_batch::Refusal::Changed),
            };
            match result {
                Ok(slot) => trashed.extend(slot),
                Err(refusal) => {
                    fault = Some(crate::sessions::not_deleted_by(path, &refusal));
                    break;
                }
            }
            gone += 1;
        }
        if gone > 0 {
            let next = self.next_in_list(id);
            self.draft = None;
            self.left.remove(&id.to_string());
            let scene = RefCell::new(self.scene_drafts.delete(id, fault.is_none()));
            self.selected = None;
            self.scenes = plan::Scenes::default();
            self.refresh();
            if self.explicit_play() == Some(id) && self.gv_note_of(id).is_none() {
                self.gv_end_play();
            }
            self.select(next);
            let words = format!("Deleted “{}”.{}", ask.label, ask.stays);
            if trashed.is_empty() {
                self.acts.say(id, words);
            } else {
                let undo = format!("Undo delete {}", ask.label);
                self.acts.done(id, words, undo, move |sessions| {
                    let back = trashed.iter().try_for_each(|trashed| {
                        let refused =
                            |refusal| crate::sessions::not_put_back(trashed.path(), &refusal);
                        file_batch::take_back(trashed).map_err(refused)
                    });
                    sessions.refresh();
                    back?;
                    if let Some(scene) = scene.take() {
                        sessions.scene_drafts.undo(scene);
                    }
                    sessions.select(Some(id));
                    Ok(())
                });
            }
        }
        if let Some(why) = fault {
            self.acts.refuse(why);
        }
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

    /// The results that the templates view shows.
    pub fn template_acts(&self) -> impl Iterator<Item = &design::acts::Act<Self>> {
        self.acts.newest_first().filter(|act| {
            design::acts::Acts::is_refusal(act) || act.object.starts_with("template:")
        })
    }

    pub(super) fn select_template(&mut self, name: &str) {
        self.flush();
        if self
            .template_draft
            .as_ref()
            .is_some_and(Draft::needs_attention)
        {
            return;
        }
        self.template = Some(name.to_owned());
        let template = self.templates.iter().find(|template| template.name == name);
        let path = template.and_then(|template| template.path.as_deref());
        self.template_draft = path.and_then(|path| Draft::without_id(path).ok());
    }

    /// The open template: the first one when the DM chose none.
    pub fn open_template(&mut self) -> Option<&Template> {
        if self.template.is_none()
            && let Some(first) = self.templates.first().map(|t| t.name.clone())
        {
            self.select_template(&first);
        }
        let name = self.template.as_ref()?;
        self.templates
            .iter()
            .find(|template| &template.name == name)
    }

    pub fn gv_choose_template(&mut self, name: &str) {
        self.templates_list_only = false;
        self.select_template(name);
        self.leave_template_name();
    }

    pub fn gv_new_template(&mut self) {
        self.templates_list_only = false;
        if self.new_template.is_none() {
            self.new_template = Some(self.other_template.take().unwrap_or_default());
        }
    }

    pub fn gv_new_template_open(&self) -> bool {
        self.new_template.is_some()
    }

    pub fn gv_new_template_name(&self) -> Option<&str> {
        let locked = self
            .template_draft
            .as_ref()
            .is_some_and(Draft::needs_attention);
        self.new_template.as_deref().filter(|_| !locked)
    }

    pub fn gv_set_new_template_name(&mut self, name: &str) {
        if let Some(words) = &mut self.new_template {
            name.clone_into(words);
        }
    }

    pub fn gv_cancel_new_template(&mut self) {
        self.new_template = None;
    }

    pub fn leave_template_name(&mut self) {
        let name = self.new_template.take().filter(|name| !name.is_empty());
        self.other_template = name.or(self.other_template.take());
    }

    pub fn gv_create_template(&mut self) {
        use splat_content_ui::note_template::{SESSION_TITLE, WORLD_TITLE};
        let Some(name) = self.new_template.clone() else {
            return;
        };
        let world = crate::sessions::world_template(&crate::sessions::file_safe(&name));
        let title = if world { WORLD_TITLE } else { SESSION_TITLE };
        if self.write_template(&name, &format!("{title}\n\n")) {
            self.new_template = None;
        }
    }

    pub fn gv_customize_template(&mut self) {
        if let Some(template) = self.open_template()
            && let Ok(body) = &template.body
        {
            let (name, source) = (template.name.clone(), body.source.clone());
            self.write_template(&name, &source);
        }
    }

    fn write_template(&mut self, name: &str, text: &str) -> bool {
        let Some(folder) = &self.folder else {
            return false;
        };
        match crate::sessions::create_template(folder, name, text) {
            Ok(template) => {
                self.refresh();
                self.select_template(&template.name);
                self.acts.changed(template_key(&template.name));
                true
            }
            Err(error) => {
                self.acts.refuse(error);
                false
            }
        }
    }

    pub fn gv_retry_templates(&mut self) {
        if let Some(folder) = &self.folder {
            self.templates = list_templates(folder);
            if self.gv_templates_shown()
                && self.template_draft.is_none()
                && let Some(name) = self.template.clone()
            {
                self.select_template(&name);
            }
        }
    }

    pub fn gv_delete_template(&mut self, name: &str) {
        let Some(template) = self.templates.iter().find(|template| template.name == name) else {
            return;
        };
        let (Some(path), Ok(body)) = (template.path.clone(), &template.body) else {
            return;
        };
        let mut read = body.source.clone();
        let open = self
            .template_draft
            .as_mut()
            .filter(|draft| draft.path == path);
        let is_open = open.is_some();
        if let Some(draft) = open {
            draft.save();
            if draft.unsaved() {
                return self.acts.refuse(format!(
                    "Not deleted. “{name}” has words that are not saved. Save them first."
                ));
            }
            read = draft.file_text().unwrap_or_default().to_owned();
        }
        let change = Change {
            path,
            before: Some(read.into_bytes()),
            after: None,
        };
        let act = match FileAct::write(vec![change]) {
            Ok(act) => act,
            Err(why) => return self.acts.refuse(why),
        };
        if is_open {
            self.template_draft = None;
            self.template = None;
        }
        self.refresh();
        self.left.remove(&template_key(name));
        let (words, undo) = (format!("Deleted “{name}”."), format!("Undo delete {name}"));
        let name = name.to_owned();
        self.acts
            .done(template_key(&name), words, undo, move |sessions| {
                crate::sessions::restore_template(&act)?;
                sessions.refresh();
                sessions.select_template(&name);
                Ok(())
            });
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
        let changed = self.change_template(path, |body| body.step(back));
        changed.map(|(_, now)| now)
    }

    pub fn gv_save_template(&mut self) {
        if !self.modal
            && let Some(draft) = &mut self.template_draft
        {
            draft.save();
        }
    }

    pub fn folder_text(&self) -> &str {
        &self.folder_text
    }

    pub fn set_folder_text(&mut self, words: &str) {
        if self.folder_text != words {
            words.clone_into(&mut self.folder_text);
            self.acts.changed("folder");
        }
    }

    pub fn folder_unsaved(&self) -> bool {
        self.folder_text != self.saved_folder_text
            && self.campaign.as_ref().is_some_and(|campaign| {
                let typed = crate::sessions::resolve(campaign, &self.folder_text).ok();
                self.folder.is_none() || typed != self.folder
            })
    }

    pub fn discard_folder(&mut self) {
        if let Some(Ok(saved)) = self.campaign.as_ref().map(folder_setting) {
            self.saved_folder_text = saved;
        }
        self.folder_text.clone_from(&self.saved_folder_text);
        if self.folder.is_some() {
            self.folder_error = None;
        }
    }

    /// The save row of the session folder, and whether the typed folder is another one.
    pub fn folder_row<'a>(
        &mut self,
        book: &Book,
        locked: Option<&'a str>,
    ) -> Option<(design::DraftState<'a>, bool)> {
        use design::save_row::{Changed, DraftOrigin, Primary};
        self.campaign.as_ref()?;
        let changed = self.folder_unsaved();
        let state = match changed {
            true => Changed::Yes,
            false => Changed::No,
        };
        let state = design::DraftState::new(DraftOrigin::Saved, state, Primary::Draft);
        let state = if let Some(why) = locked.or(self.folder_wait(book)) {
            state.waits(why)
        } else if self.folder_question(book).is_some() {
            state.commits_elsewhere("Choose below to move the files or not.")
        } else {
            state
        };
        Some((state, changed))
    }

    pub fn folder_problem(&self) -> Option<String> {
        self.folder_error.clone().map(String::from)
    }

    /// What the current folder keeps when the typed folder is another one.
    pub fn folder_question(&mut self, book: &Book) -> Option<String> {
        let kept = self.folder_keeps(book)?;
        Some(format!(
            "The current folder keeps {kept}. If you save without moving, Splat no longer shows these files."
        ))
    }

    pub fn folder_wait(&mut self, book: &Book) -> Option<&'static str> {
        if self.live.is_some() {
            Some("Stop the recording first.")
        } else if self.processing() {
            Some("Wait for processing to finish.")
        } else if self.busy_with_edit() || book.not_saved() {
            Some("Choose what to do with the unsaved file first.")
        } else if self.has_unsent_forms() {
            Some("Finish or cancel the form on the Session page first.")
        } else if self.folder_files().is_err() {
            Some("Could not read the session files. Check the current folder first.")
        } else {
            None
        }
    }

    fn folder_files(&mut self) -> &FolderFiles {
        let folder = self.folder.as_deref();
        self.folder_files.get_or_insert_with(|| {
            folder.map_or(Ok(None), |folder| {
                let files = crate::sessions::storage_files(folder)?;
                Ok(Some(StorageCounts::of(folder, &files)))
            })
        })
    }

    fn folder_keeps(&mut self, book: &Book) -> Option<String> {
        if self.folder.is_none() || !self.folder_unsaved() {
            return None;
        }
        let counts = (*self.folder_files().as_ref().ok()?)?;
        counts.words(book.events().len())
    }

    pub fn folder_act(&mut self, book: &Book, act: FolderAct) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        let shown = self.folder_keeps(book);
        self.flush();
        self.folder_files = None;
        if let Some(wait) = self.folder_wait(book) {
            self.folder_error = Some(FolderFault::NotSaved(format!("Not changed. {wait}")));
            return;
        }
        let now = self.folder_keeps(book);
        let as_shown = match act {
            FolderAct::Move => true,
            FolderAct::Save => now.is_none(),
            FolderAct::WithoutMoving => now == shown,
        };
        if !as_shown {
            let why = "Not changed. The files in the current folder changed. Check them, then choose again.";
            self.folder_error = Some(FolderFault::NotSaved(why.to_owned()));
            return;
        }
        let saved = match act {
            FolderAct::Move => crate::sessions::move_storage(&campaign, &self.folder_text),
            _ => crate::sessions::save_folder(&campaign, &self.folder_text),
        };
        match saved {
            Ok(folder) => self.folder = Some(folder),
            Err(error) => {
                self.folder_error = Some(FolderFault::NotSaved(error));
                return;
            }
        }
        self.saved_folder_text.clone_from(&self.folder_text);
        self.folder_error = None;
        self.manifest_changed = Some(campaign.path);
        self.acts.clear();
        self.left.clear();
        self.draft = None;
        self.template_draft = None;
        self.template = None;
        self.refresh();
        self.select(self.notes.first().map(|note| note.id));
        if act == FolderAct::Move
            && let Some(moved) = now
        {
            let words = format!("Moved {moved} to {}.", self.folder_text);
            self.acts.say("folder", words);
        }
    }
}
