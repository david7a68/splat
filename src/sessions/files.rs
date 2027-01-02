//! Acts on the session files, each with one Undo: the DM's choice for a draft whose file
//! changed, a separate copy, deletion, the templates and the session folder.
use super::*;
use crate::design::{HasUndo, ResultOrder, acts::Redo};
use crate::sessions::{CampaignDocument, NoteUndo, WriteUndo};
use splat_campaign::file_batch::{self, NoteDeletion, Print, trash::Bin};
use std::{borrow::Cow, collections::HashMap};

const FILES_CHANGED: &str =
    "Not deleted. The session files changed. Check the files and try again.";
const CHANGED_SINCE: &str = "The note changed after this. Nothing was put back.";

/// A session act owns its Undo. The next poll supplies the current Timeline and runs.
pub(super) type IdentityUndo = (
    ResultOrder,
    Box<dyn FnOnce(&mut Sessions, &mut Book, &SavedRuns) -> Result<(), String>>,
);

pub(super) enum Left {
    Dropped,
    Overwrote(WriteUndo),
}

impl Left {
    fn live(&self, draft: &Draft) -> bool {
        match self {
            Self::Dropped => draft.dropped.is_some(),
            Self::Overwrote(write) => draft.as_left_by(write),
        }
    }

    fn undo(&self, draft: &mut Draft) -> Result<(), String> {
        match self {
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

pub type SeenFile = (PathBuf, Option<Print>);

fn note_paths(note: &Note) -> impl Iterator<Item = &PathBuf> {
    std::iter::once(&note.path).chain(&note.also)
}

/// The files in the warning, with the one Splat opened first.
#[derive(PartialEq)]
pub struct SessionCopies {
    campaign: Uuid,
    session: Uuid,
    files: Vec<SeenFile>,
}

impl SessionCopies {
    fn is_open(&self, file: &Path) -> bool {
        self.files[0].0 == file
    }

    /// Separate the other files first. If the open one is separated, the next file in the
    /// folder's order takes its place.
    pub fn choices(&self) -> impl Iterator<Item = (&Path, &Path)> {
        let open = self.files[0].0.as_path();
        let others = self.files[1..]
            .iter()
            .map(move |(file, _)| (file.as_path(), open));
        others.chain([(open, self.files[1].0.as_path())])
    }
}

#[derive(Clone, PartialEq)]
pub struct SessionRemoval {
    pub id: Uuid,
    pub label: String,
    pub files: Vec<SeenFile>,
    pub stays: String,
    pub permanent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderAct {
    Save,
    Move,
    WithoutMoving,
    Review,
}

#[derive(Default)]
pub(super) enum FolderDecision {
    #[default]
    Idle,
    Refused(String),
    /// A move left a different set behind. Keep its recovery instructions.
    Interrupted(String),
    Recheck(String),
    Changed(FolderSetting, String),
    Discard(Option<&'static str>),
    /// Discard released the edit, but the saved folder could not be opened.
    Discarded(String),
    Retry(Option<&'static str>),
}

impl FolderDecision {
    /// A failed review still belongs to the setting the DM saw. Keep the
    /// choice pending so a retry checks that setting before opening it.
    fn refused(&mut self, why: String) {
        match self {
            Self::Changed(_, reason) => *reason = why,
            Self::Retry(_) => *self = Self::Discarded(why),
            _ => *self = Self::Refused(why),
        }
    }

    fn files_changed(&mut self) {
        let notice = "The files in the current folder changed. Check them, then choose again.";
        match self {
            Self::Idle | Self::Refused(_) => *self = Self::Recheck(notice.to_owned()),
            Self::Interrupted(why) => *self = Self::Recheck(format!("{why} {notice}")),
            Self::Recheck(_)
            | Self::Changed(..)
            | Self::Discard(_)
            | Self::Retry(_)
            | Self::Discarded(_) => {}
        }
    }
}

fn check_location(folder: &Path) -> Result<(), String> {
    fs::read_dir(folder)
        .map(drop)
        .map_err(splat_content::file_fault::on_read(folder))
}

// A failed listing, a dangling link or a missing child is not a missing root.
fn missing_root(folder: &Path) -> bool {
    fs::symlink_metadata(folder).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// The owner of a result that each session's page shows: the DM can be on any of them next.
pub(super) const EACH_PAGE: Uuid = Uuid::nil();

/// The open file can still be read when Splat cannot list its folder. Only its editor
/// uses this information. No row, creation action or delete can draw on it.
pub(super) struct TemplateFault {
    pub(super) why: String,
    editor: Option<Box<Template>>,
}

/// The form of a new template.
#[derive(Clone, Debug, Default)]
pub struct NewTemplate {
    pub of_world: bool,
    /// For World notes, the type.
    pub name: String,
}

impl NewTemplate {
    /// The name and the first words of the file, or why there is no file yet.
    pub fn file(&self) -> Result<(String, String), String> {
        use crate::world::{WorldType, type_label};
        use splat_content_ui::note_template::{SESSION_TITLE, WORLD_TITLE, note_from};
        let name = crate::sessions::file_safe(&self.name);
        if name.is_empty() {
            return Err("Type a name first.".to_owned());
        }
        if !self.of_world {
            return Ok((name, format!("{SESSION_TITLE}\n\n")));
        }
        let kind = WorldType::from_words(&self.name);
        if let Some(why) = kind.problem() {
            return Err(why);
        }
        let own = [("splat_type".into(), kind.as_str().into())];
        let text = note_from(
            &format!("{WORLD_TITLE}\n\n"),
            &own.into_iter().collect(),
            "",
        )?;
        Ok((type_label(&kind), text))
    }
}

fn template_key(name: &str) -> String {
    format!("template:{name}")
}

impl Sessions {
    fn on_templates(&self) -> bool {
        self.on_page && self.view == View::Templates
    }

    /// The owner of a refusal: what the DM looks at now.
    pub(super) fn page_shown(&self) -> String {
        match self.on_templates() {
            true => template_key(self.template.as_deref().unwrap_or_default()),
            false => self.selected.unwrap_or(EACH_PAGE).to_string(),
        }
    }

    /// The results of the page, and those of the open session or of the templates.
    pub fn acts_here(&self) -> impl Iterator<Item = &design::acts::Act<Self>> {
        self.acts.shown(self.shown_owners())
    }

    pub fn shown_owners(&self) -> impl Fn(&str) -> bool + use<> {
        let templates = self.on_templates();
        let owners = [EACH_PAGE, self.selected.unwrap_or(EACH_PAGE)].map(|id| id.to_string());
        move |owner| {
            owner == owners[0]
                || match templates {
                    true => owner.starts_with("template:"),
                    false => owner == owners[1],
                }
        }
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

    pub(super) fn left(&mut self) -> &mut HashMap<String, (Left, u64)> {
        self.left.entry(self.campaign_id()).or_default()
    }

    fn undo_left(&mut self, key: &str) -> Result<(), String> {
        let (left, seen) = self.left().remove(key).ok_or(CHANGED_SINCE)?;
        let undone = match self.draft_for(key) {
            Some(draft) => left.undo(draft),
            None => Err("Open the note first.".to_owned()),
        };
        if undone.is_err() {
            self.left().insert(key.to_owned(), (left, seen));
        }
        undone
    }

    pub(super) fn note_done(&mut self, words: String, undo: String, redo: Redo, mut act: NoteUndo) {
        let id = act.note;
        self.left().remove(&id.to_string());
        let order = ResultOrder::step(HasUndo::Now);
        self.acts.swap_at(order, id, words, undo, redo, move |s| {
            if s.acts.applied(order) == Some(false)
                && let Err((why, text)) = s.check_scene_redo(order)
            {
                s.acts
                    .keep_redo_at(order, design::acts::RedoWords::Copy(text));
                return Err(why);
            }
            s.swap_note(&mut act)
        });
    }

    fn left_done(
        &mut self,
        key: String,
        owner: Option<Uuid>,
        words: String,
        undo: String,
        left: Left,
    ) {
        let revision = self.draft_for(&key).map(|draft| draft.revision());
        let writes = matches!(left, Left::Overwrote(_));
        self.left()
            .insert(key.clone(), (left, revision.unwrap_or_default()));
        self.acts.done(key.clone(), words, undo, move |s| {
            // A missing file can still get its draft back. Only Undo overwrite writes it.
            if let Some(id) = owner
                && (writes || s.gv_note_of(id).is_some())
            {
                s.single_note(id)
                    .map_err(|fault| fault.words().to_owned())?;
            }
            s.undo_left(&key)
        });
        if let Some(owner) = owner {
            self.acts.owned_by(owner);
        }
    }

    pub(super) fn follow_left(&mut self) {
        let template = self.template.as_ref().map(|name| template_key(name));
        for key in [self.selected.map(|id| id.to_string()), template]
            .into_iter()
            .flatten()
        {
            let Some((left, seen)) = self.left().remove(&key) else {
                continue;
            };
            match self.draft_for(&key) {
                Some(draft) if draft.revision() != seen && !left.live(draft) => {
                    self.acts.changed(key);
                }
                draft => {
                    let seen = draft.map_or(seen, |draft| draft.revision());
                    self.left().insert(key, (left, seen));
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

    pub fn draft_act(&mut self, template: bool, revision: u64, act: DraftAct) {
        let (key, name, draft) = if template {
            let name = self.template.clone();
            (
                name.as_deref().map(template_key),
                name,
                &mut self.template_draft,
            )
        } else {
            let key = self.selected.map(|id| id.to_string());
            (key, self.note_name(), &mut self.draft)
        };
        let Some(draft) = draft.as_mut().filter(|draft| draft.revision() == revision) else {
            return;
        };
        let same_conflict =
            |draft: &Draft| draft.state.is_conflict() && draft.revision() == revision;
        let mut left = None;
        match act {
            DraftAct::Overwrite => match draft.overwrite() {
                Ok(write) if write.written() != write.replaced() => {
                    let words = "Replaced the file with your draft.";
                    left = Some((Left::Overwrote(write), words, "overwrite"));
                }
                Err(why) if same_conflict(draft) => self.acts.refuse(why),
                _ => {}
            },
            DraftAct::Reload => match draft.reload_keeping_undo() {
                Ok(()) => {
                    let words = match template {
                        true => {
                            "Reloaded from disk. Undo before you edit or open another template."
                        }
                        false => "Reloaded from disk. Undo before you edit the note.",
                    };
                    left = Some((Left::Dropped, words, "reload"));
                }
                Err(why) if same_conflict(draft) => self.acts.refuse(why),
                _ => {}
            },
            DraftAct::Discard => {
                if draft.discard() {
                    left = Some((Left::Dropped, "Draft discarded.", "discard of"));
                }
            }
            DraftAct::SaveAgain => {
                draft.save_again();
                // The optional offer after Discard disappears when the path
                // becomes unavailable. Keep the reason for a refused press.
                if !draft.pending_words()
                    && draft.recreate_wait.is_some()
                    && let Some(why) = draft.problem()
                {
                    self.acts.refuse(why);
                }
            }
            DraftAct::SaveMoved => draft.save_moved(),
            DraftAct::Save => self.save_editor(template),
        }
        if let Some((left, words, undo)) = left
            && let Some(key) = key
        {
            let name = name.unwrap_or_default();
            let undo = format!("Undo {undo} {name}");
            let owner = self.selected.filter(|_| !template);
            let words = if template {
                format!("Template “{name}” · {words}")
            } else {
                format!("{name} · {words}")
            };
            self.left_done(key, owner, words, undo, left);
        }
    }

    pub fn relative_file(&self, path: &Path) -> String {
        self.folder_read.relative_file(path)
    }

    pub fn recreation_advice(&self, draft: &Draft) -> String {
        let path = self.relative_file(&draft.path);
        if draft.owner().is_some() {
            format!("Saving a new file creates a new session at “{path}”.")
        } else {
            format!("Saving a new file restores the template at “{path}”.")
        }
    }

    pub fn keeps_history(&self, path: &Path) -> String {
        let name = self.relative_file(path);
        format!("{name} keeps the recordings, fights and Timeline events.")
    }

    fn note_files(&self, note: &Note) -> Vec<SeenFile> {
        note_paths(note)
            .map(|path| (path.clone(), self.folder_read.note_print(path)))
            .collect()
    }

    pub fn copies(&self) -> Option<SessionCopies> {
        let note = self
            .gv_selected_note()
            .filter(|note| !self.scan_warnings(&note.also).is_empty())?;
        Some(SessionCopies {
            campaign: self.campaign_id()?,
            session: note.id,
            files: self.note_files(note),
        })
    }

    /// A change of identity must leave a draft and its Undo with the same file.
    pub(super) fn check_drafts(
        &self,
        affected: impl Fn(&Path, Option<Uuid>) -> bool,
        editing: impl FnOnce() -> String,
    ) -> Result<(), String> {
        let editing_form = |form: &Form| {
            form.editing
                .as_ref()
                .is_some_and(|note| affected(&note.path, Some(note.id)))
        };
        let open = self
            .draft
            .as_ref()
            .filter(|draft| affected(&draft.path, self.selected));
        if open.is_some_and(|draft| draft.pending_words() || self.draft_held())
            || self.form.iter().chain(&self.other_forms).any(editing_form)
        {
            return Err(editing());
        }
        let current = open
            .filter(|draft| draft.dropped.is_some())
            .map(|draft| (self.selected, draft.path.as_path()));
        let mut parked = self
            .rewards
            .dropped()
            .filter(|(id, path)| affected(path, Some(*id)))
            .map(|(id, path)| (Some(id), path));
        let Some((id, path)) = current.or_else(|| parked.next()) else {
            return Ok(());
        };
        let undo = id
            .and_then(|id| {
                let key = id.to_string();
                self.acts
                    .newest_first()
                    .filter(|act| act.object == key)
                    .find_map(|act| act.undo.as_deref())
            })
            .unwrap_or("Undo");
        let name = self.relative_file(path);
        let copies = id
            .and_then(|id| self.place_of(id))
            .is_some_and(|at| !self.notes[at].also.is_empty());
        let first = if copies {
            "Move the other copies out of the session folder for now. Press F5. "
        } else {
            ""
        };
        Err(format!(
            "{first}Open {name} and use “{undo}” before editing to recover your earlier words. Save what you need before trying again."
        ))
    }

    /// Check both the file that gets the new id and the one that keeps the history.
    fn split_copy(
        &mut self,
        seen: &SessionCopies,
        copy: &Path,
        kept: &Path,
        book: &mut Book,
    ) -> Result<(Uuid, WriteUndo), String> {
        const CHANGED: &str = "The session files changed. Check the files and try again.";
        if self.copies().as_ref() != Some(seen) {
            return Err(CHANGED.to_owned());
        }
        self.check_owners(seen.files.iter().map(|(path, _)| path.as_path()))?;
        let owner = seen.is_open(copy).then_some(seen.session);
        self.check_drafts(
            |path, id| path == copy || owner.is_some() && owner == id,
            || {
                format!(
                    "Finish editing {} before separating it.",
                    self.relative_file(copy)
                )
            },
        )?;
        let mut checked = None;
        for (path, print) in &seen.files {
            let name = self.relative_file(path);
            let file = crate::sessions::CheckedCopy::read(path, &name, seen.session, *print)?;
            if path == copy {
                checked = Some(file);
            }
        }
        self.refresh();
        if self.copies().as_ref() != Some(seen) {
            return Err(CHANGED.to_owned());
        }
        let folder = self.checked_folder()?;
        self.link_book(book);
        let id = crate::hermetic::new_uuid();
        let mut after = book.session_links.clone();
        after.insert(seen.session, crate::sessions::file_stem(kept));
        after.insert(id, crate::sessions::file_stem(copy));
        if !book.keeps_sessions(&folder, &after)? {
            let name = self.relative_file(copy);
            // The other copy adds its file name to the links, whichever file gets the new ID.
            let added = if seen.is_open(copy) { kept } else { copy };
            let key = timeline::formats::session_link_key(&crate::sessions::file_stem(added));
            let clash = book.session_links.iter().find(|(id, stem)| {
                **id != seen.session && timeline::formats::session_link_key(stem) == key
            });
            if let Some((id, _)) = clash
                && let Some(at) = self.place_of(*id)
            {
                let other = self.relative_file(&self.notes[at].path);
                let history = if added == kept {
                    " Use the new name without the folder only for this session’s events."
                } else {
                    ""
                };
                let file = self.relative_file(added);
                return Err(format!(
                    "An event would leave its session. {file} and {other} have the same link name. Give {file} a unique name. In Timeline.md, keep links to {other} unchanged.{history} Try again."
                ));
            }
            let link = crate::sessions::file_stem(kept);
            let kept = self.relative_file(kept);
            return Err(format!(
                "An event would leave its session. Rename {name}. Obsidian may update links. In Timeline.md, point each affected Session link to {kept}, which keeps the history. Use [[{link}]] without the folder. Then choose the renamed file."
            ));
        }
        checked
            .ok_or(CHANGED)?
            .new_identity(id)
            .map(|write| (id, write))
    }

    pub(super) fn check_owners<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> Result<(), String> {
        if let Some(campaign) = self.file_owner() {
            campaign.check_files(paths)?;
        }
        Ok(())
    }

    fn checked_folder(&self) -> Result<PathBuf, String> {
        let campaign = self.campaign.as_ref().ok_or("No campaign is open.")?;
        let folder = match &self.manifest {
            Some(document) => crate::sessions::folder_of(&document.again()?)?,
            None => crate::sessions::folder(campaign)?,
        };
        if self.folder.as_ref() != Some(&folder) || self.folder_missing() {
            return Err("The session folder changed. Open the campaign again.".into());
        }
        Ok(folder)
    }

    pub(super) fn with_timeline(
        &mut self,
        order: ResultOrder,
        undo: impl FnOnce(&mut Self, &mut Book, &SavedRuns) -> Result<(), String> + 'static,
    ) -> Result<(), String> {
        if self.identity_undo.is_some() || self.using_old_notes() {
            return Err("Wait for the session files to finish saving.".into());
        }
        self.acts.wait(order);
        self.identity_undo = Some((order, Box::new(undo)));
        Ok(())
    }

    /// Read the current runs only for a pending Undo. A large conversion answers when
    /// its writer finishes.
    pub fn answer_identity_undo(&mut self, book: &mut Book, runs: impl FnOnce() -> SavedRuns) {
        let Some((order, undo)) = self.identity_undo.take() else {
            return;
        };
        if self.acts.applied(order).is_none() {
            return;
        }
        self.refresh();
        self.link_book(book);
        let answer = self
            .checked_folder()
            .and_then(|_| undo(self, book, &runs()));
        if !self.using_old_notes() {
            self.record_identity_answer(order, answer);
        }
    }

    pub(super) fn record_identity_answer(
        &mut self,
        order: ResultOrder,
        answer: Result<(), String>,
    ) {
        let why = answer.err();
        if self.acts.answered(order, why.clone()) {
            self.identity_refusal = why;
        }
    }

    /// A split and a conversion can both create a session without changing its note again.
    /// Check only those identities, and read the tracker ledger once for the whole Undo.
    pub(super) fn may_remove_sessions(
        &self,
        book: &Book,
        runs: &SavedRuns,
        removing: &BTreeSet<Uuid>,
        restore: Option<(Uuid, &Path)>,
    ) -> Result<(), String> {
        use splat_campaign::trackers::ledger;
        let folder = self.folder.as_deref().ok_or("No session folder.")?;
        let mut after = book.session_links.clone();
        if let Some((owner, path)) = restore {
            after.insert(owner, crate::sessions::file_stem(path));
        }
        let affected = |id| removing.contains(&id);
        for id in removing {
            if let Some(reason) = self.recording_lock(*id) {
                return Err(reason.into());
            }
            after.remove(id);
        }
        if self.in_play().is_some_and(affected) || self.explicit_play().is_some_and(affected) {
            return Err("End play to undo.".into());
        }
        if self.scene_drafts.texts().any(|(id, _)| affected(id)) {
            return Err("Finish editing the scene to undo.".into());
        }
        if !book.keeps_sessions(folder, &after)? {
            return Err(
                "Keep this session for its Timeline history. To undo, first move its events to a session you keep."
                    .into(),
            );
        }
        let root = self.campaign_root().ok_or("No campaign is open.")?;
        let bytes = ledger::read_bytes(&ledger::path(&root))?;
        let ledger = ledger::parse_bytes(bytes.as_deref())?;
        if ledger
            .changes
            .iter()
            .any(|change| change.session.is_some_and(affected))
        {
            return Err(
                "Keep this session for its tracker history, or undo the tracker change first."
                    .into(),
            );
        }
        let mut folders = crate::sessions::CampaignFolders::new(self.file_owner());
        for id in removing {
            let owner = || {
                self.place_of(*id)
                    .map(|at| self.relative_file(&self.notes[at].path))
                    .unwrap_or_else(|| "This session".into())
            };
            if runs.unfinished_from_plan(*id).next().is_some() {
                let file = owner();
                return Err(format!(
                    "{file} has an unfinished fight. Keep the session to resume it from the plan."
                ));
            }
            let (clips, error) =
                crate::sessions::clip::read_recordings_in(folder, *id, &mut folders);
            if let Some(why) = error {
                return Err(why);
            }
            if !clips.is_empty() {
                let file = owner();
                let directory = crate::sessions::recordings_folder(folder, *id);
                let location = self.relative_file(&directory);
                return Err(format!(
                    "Undo would leave a recording without its session. {file} has recordings in {location}. Keep the session, or move those files first."
                ));
            }
        }
        Ok(())
    }

    pub fn separate_copy(&mut self, seen: &SessionCopies, copy: &Path, book: &mut Book) {
        let Some((_, kept)) = seen.choices().find(|(path, _)| *path == copy) else {
            return;
        };
        let (id, write) = match self.split_copy(seen, copy, kept, book) {
            Ok(done) => done,
            Err(why) => {
                self.read_folder();
                return self.acts.refuse(why);
            }
        };
        self.read_folder();
        let session = seen.session;
        let was_open = seen.is_open(copy);
        let kept = kept.to_owned();
        let name = self.relative_file(copy);
        let owner = self.keeps_history(&kept);
        let words = format!("{name} is now a separate session. {owner}");
        let order = ResultOrder::step(HasUndo::Now);
        let undo = move |sessions: &mut Sessions, book: &mut Book, runs: &SavedRuns| {
            let path = write.path();
            sessions.check_owners([path, kept.as_path()])?;
            let split = sessions.place_of(id).map(|at| &sessions.notes[at]);
            if let Some(note) = split.filter(|note| !note.also.is_empty())
                && note_paths(note).any(|file| file == path)
            {
                let others = note_paths(note)
                    .filter(|file| file.as_path() != path)
                    .map(|file| sessions.relative_file(file))
                    .collect::<Vec<_>>();
                let others = splat_campaign::and_list(&others);
                let keep = sessions.relative_file(path);
                return Err(format!(
                    "{keep} and {others} share a session ID. Move {others} out of the session folder, then try Undo again."
                ));
            }
            if split.is_none_or(|note| note.path != path)
                || sessions
                    .gv_note_of(session)
                    .is_none_or(|note| note.path != kept)
            {
                return Err("The session files changed. Check the files and try again.".into());
            }
            sessions.check_drafts(
                |file, owner| {
                    file == path
                        || owner == Some(id)
                        || was_open && (file == kept || owner == Some(session))
                },
                || "Finish editing this draft to undo.".to_owned(),
            )?;
            let restore = was_open.then_some((session, path));
            sessions.may_remove_sessions(book, runs, &BTreeSet::from([id]), restore)?;
            write.restore_session()?;
            sessions.refresh_preferring(restore);
            if sessions.selected == Some(id) {
                sessions.select(Some(session));
            } else if sessions.selected == Some(session) {
                sessions.follow_note_path();
            }
            Ok(())
        };
        self.acts.done_at(
            order,
            copy.display(),
            words,
            format!("Undo separating {name}"),
            move |sessions| sessions.with_timeline(order, undo.clone()),
        );
        self.acts.owned_by(EACH_PAGE);
    }

    pub fn delete_label(&mut self, id: Uuid) -> &'static str {
        match self.gv_note_of(id) {
            Some(note) if !note.also.is_empty() => "Delete session…",
            _ => "Delete session",
        }
    }

    pub fn delete_blocked(&self, book: &Book, id: Uuid) -> Option<&'static str> {
        if (book.open_id()).is_some_and(|run| book.run_is_in(run, Some(id))) {
            Some("Not deleted. A fight of this session is open. Close the fight first.")
        } else {
            self.recording_lock(id)
        }
    }

    fn recording_lock(&self, id: Uuid) -> Option<&'static str> {
        if self.live.as_ref().is_some_and(|live| live.session == id) {
            Some("This session is recording. Stop the recording first.")
        } else if self.job.as_ref().is_some_and(|(_, session)| *session == id) {
            Some("A recording of this session is processing. Wait for it, or cancel it.")
        } else {
            None
        }
    }

    /// The files of a session with the words that its row and menu show now.
    pub fn session_files(&mut self, id: Uuid) -> Vec<SeenFile> {
        self.flush();
        let at = self.note_places().get(&id).copied();
        at.map_or_else(Vec::new, |at| self.note_files(&self.notes[at]))
    }

    fn removal(&mut self, book: &Book, id: Uuid) -> Result<SessionRemoval, String> {
        if let Some(words) = self.delete_blocked(book, id) {
            return Err(words.to_owned());
        }
        let files = self.session_files(id);
        let label = self
            .distinct_name(id)
            .ok_or("This session is gone from the folder.")?;
        if self.has_unsaved_words() {
            return Err(format!(
                "Not deleted. “{label}” has words that are not saved. Save them first."
            ));
        }
        let folder = self.folder.as_deref().ok_or("No session folder.")?;
        let shape = book.shape();
        let of_session = shape.of_session(Some(id));
        let fights = of_session
            .iter()
            .filter(|at| book.events()[**at].run.is_some());
        let fights = fights.count();
        let recordings = crate::sessions::clip::read_recordings(folder, id, self.campaign.as_ref())
            .0
            .len();
        let mut kept = vec![
            design::count(fights, "fight", "fights"),
            design::count(
                of_session.len() - fights,
                "Timeline event",
                "Timeline events",
            ),
            design::count(recordings, "recording", "recordings"),
        ];
        kept.retain(|words| !words.is_empty());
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
            files,
            stays,
            permanent: !Bin::of(folder).is_trash(),
        })
    }

    /// `seen`: the files as the menu showed them.
    pub fn ask_to_delete(&mut self, book: &Book, id: Uuid, seen: &[SeenFile]) {
        if self.form.is_some() || self.gv_locked() {
            return;
        }
        self.select(Some(id));
        if self.selected != Some(id) {
            return;
        }
        match self.removal(book, id) {
            Err(why) => self.acts.refuse(why),
            Ok(ask) if ask.files != seen => self.acts.refuse(FILES_CHANGED),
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
            Ok(_) => return self.acts.refuse(FILES_CHANGED),
            Err(why) => return self.acts.refuse(why),
        }
        let Some(bin) = self.folder.as_deref().map(Bin::of) else {
            return;
        };
        if let Err(why) = self.check_owners(ask.files.iter().map(|(path, _)| path.as_path())) {
            return self.acts.refuse(why);
        }
        let (mut trashed, mut gone, mut fault) = (Vec::new(), 0, None);
        for (path, print) in &ask.files {
            let result = match print {
                Some(print) => file_batch::trash_seen(path, print, &bin),
                None => Err(file_batch::Refusal::Changed),
            };
            match result {
                Ok(slot) => trashed.extend(slot),
                Err(refusal) => {
                    fault = Some(refusal.words(Path::new(&self.relative_file(path))));
                    break;
                }
            }
            gone += 1;
        }
        if gone > 0 {
            let next = self.next_in_list(id);
            self.draft = None;
            self.left().remove(&id.to_string());
            // The draft waits for its session, even after the delete's Undo ends.
            self.scene_drafts.park();
            self.selected = None;
            self.scenes = Default::default();
            self.refresh();
            let waits = self.resume_offer().filter(|place| place.session == id);
            let waits = waits.filter(|_| self.place_of(id).is_none()).cloned();
            if waits.is_some() {
                self.remember(None);
                self.play.deleted = waits;
            } else if self.explicit_play() == Some(id) && self.gv_note_of(id).is_none() {
                self.gv_end_play();
            }
            self.select(next);
            let words = if let Some(why) = &fault {
                let remaining = ask.files[gone..]
                    .iter()
                    .map(|(path, _)| self.relative_file(path))
                    .collect::<Vec<_>>();
                format!(
                    "Deleted {gone} of {} files for “{}”. Splat left {} alone. {why}{}",
                    ask.files.len(),
                    ask.label,
                    splat_campaign::and_list(&remaining),
                    ask.stays
                )
            } else {
                format!("Deleted “{}”.{}", ask.label, ask.stays)
            };
            if trashed.is_empty() {
                self.acts.say(id, words);
            } else {
                let undo = format!("Undo delete {}", ask.label);
                self.acts.done(id, words, undo, move |sessions| {
                    sessions.check_owners(trashed.iter().map(|file| file.path()))?;
                    let back = trashed.iter().try_for_each(|trashed| {
                        let back = file_batch::take_back(trashed);
                        back.map_err(|refusal| refusal.words(trashed.path()))
                    });
                    sessions.refresh();
                    if sessions.place_of(id).is_some() {
                        let waits = &mut sessions.play.deleted;
                        if let Some(waits) = waits.take_if(|place| place.session == id) {
                            sessions.remember(Some(waits));
                        }
                        sessions.select(Some(id));
                    }
                    back
                });
            }
            if fault.is_some() {
                self.acts.warn_last();
            }
            self.acts.owned_by(EACH_PAGE);
        } else if let Some(why) = fault {
            self.acts.refuse(why);
        }
    }

    pub fn gv_templates_shown(&self) -> bool {
        self.view == View::Templates
    }

    pub fn gv_show_notes(&mut self) {
        self.view = View::Notes;
    }

    /// False when another template is open with words that it cannot save.
    pub(super) fn select_template(&mut self, name: &str) -> bool {
        self.flush();
        if self.template_locked() {
            return self.template.as_deref() == Some(name);
        }
        let path = self
            .listed_template(name)
            .and_then(|template| template.path.clone());
        if self.template.as_deref() == Some(name)
            && let Some(draft) = &mut self.template_draft
            && path.as_ref() == Some(&draft.path)
        {
            draft.follow_disk();
            return true;
        }
        // Only the departing draft holds the words for Undo reload or discard.
        // An overwrite keeps its own copy and can be undone after reopening.
        if let Some(key) = self.template.as_deref().map(template_key)
            && matches!(self.left().get(&key), Some((Left::Dropped, _)))
        {
            self.left().remove(&key);
            self.acts.changed(key);
        }
        self.template_draft = path
            .filter(|path| self.owns_note(path))
            .and_then(|path| Draft::without_id(&path).ok())
            .map(|draft| self.owned_draft(draft));
        self.template = Some(name.to_owned());
        true
    }

    pub(super) fn read_templates(&mut self) {
        let failed = self.template_error().is_some();
        self.templates = self.folder.as_deref().map(|folder| {
            list_templates(folder, self.campaign.as_ref()).map_err(|why| {
                let open = self.template.as_ref().zip(self.template_draft.as_ref());
                let editor = open.map(|(name, draft)| {
                    let text = draft
                        .file_text()
                        .map_or_else(|| draft.text(), str::to_owned);
                    Box::new(Template {
                        name: name.clone(),
                        path: Some(draft.path.clone()),
                        body: Ok(crate::sessions::TemplateText::new(text)),
                    })
                });
                TemplateFault { why, editor }
            })
        });
        // On a narrow page the list hides the form. Choosing a row would cancel it.
        if failed && self.template_error().is_none() && self.gv_new_template_open() {
            self.templates_list_only = false;
        }
    }

    pub fn templates(&self) -> &[Template] {
        self.templates
            .as_ref()
            .and_then(|files| files.as_deref().ok())
            .unwrap_or_default()
    }

    pub fn template_error(&self) -> Option<&str> {
        self.templates
            .as_ref()?
            .as_ref()
            .err()
            .map(|fault| fault.why.as_str())
    }

    pub fn template_action_blocked(&self) -> Option<&'static str> {
        self.template_error()
            .map(|_| "Restore access to Templates, then choose Try again.")
    }

    pub fn editor_template(&self, name: &str) -> Option<&Template> {
        match self.templates.as_ref()? {
            Ok(_) => self.listed_template(name),
            Err(fault) => {
                let path = &self.template_draft.as_ref()?.path;
                fault
                    .editor
                    .as_deref()
                    .filter(|file| file.name == name && file.path.as_ref() == Some(path))
            }
        }
    }

    pub fn listed_template(&self, name: &str) -> Option<&Template> {
        self.templates()
            .iter()
            .find(|template| template.name == name)
    }

    /// The name of the open template. Its draft stays open while it holds words that no file has, or
    /// while its Discard has an Undo.
    pub fn open_template(&mut self) -> Option<String> {
        let draft = self.template_draft.as_ref();
        let keeps = draft.is_some_and(|draft| draft.dropped.is_some() || draft.locks());
        let name = self.template.as_ref();
        if !keeps
            && name.is_none_or(|name| self.listed_template(name).is_none())
            && let Some(first) = self.templates().first().map(|t| t.name.clone())
        {
            self.select_template(&first);
        }
        self.template.clone()
    }

    pub fn gv_choose_template(&mut self, name: &str) -> bool {
        self.templates_list_only = false;
        let chosen = self.select_template(name);
        // The form waits behind a template that needs a choice, with the name in it.
        if !self.template_locked() {
            self.new_template = None;
        }
        chosen
    }

    fn template_locked(&self) -> bool {
        self.template_draft.as_ref().is_some_and(Draft::locks)
    }

    pub fn gv_new_template(&mut self, of_world: bool) {
        self.templates_list_only = false;
        self.new_template.get_or_insert_default().of_world = of_world;
    }

    pub fn gv_new_template_open(&self) -> bool {
        self.gv_new_template_name().is_some()
    }

    /// The form of a new template, while the page shows it.
    pub fn new_template_form(&self) -> Option<&NewTemplate> {
        let form = self.new_template.as_ref();
        form.filter(|_| !self.template_locked())
    }

    pub fn gv_new_template_name(&self) -> Option<&str> {
        Some(self.new_template_form()?.name.as_str())
    }

    pub fn gv_set_new_template_name(&mut self, name: &str) {
        if let Some(form) = &mut self.new_template {
            name.clone_into(&mut form.name);
        }
    }

    pub fn gv_create_template(&mut self) {
        let Some(form) = &self.new_template else {
            return;
        };
        if self.template_action_blocked().is_some() {
            return;
        }
        match form.file() {
            Ok((name, text)) if self.write_template(&name, &text) => self.new_template = None,
            Ok(_) => {}
            Err(why) => self.acts.refuse(why),
        }
    }

    pub fn gv_customize_template(&mut self) {
        if let Some(name) = self.open_template()
            && let Some(template) = self.listed_template(&name)
            && let Ok(body) = &template.body
        {
            let source = body.source.clone();
            self.write_template(&name, &source);
        }
    }

    fn write_template(&mut self, name: &str, text: &str) -> bool {
        let Some(folder) = &self.folder else {
            return false;
        };
        match crate::sessions::create_template_in(folder, name, text, self.campaign.as_ref()) {
            Ok(template) => {
                self.refresh_templates();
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

    fn refresh_templates(&mut self) {
        self.folder_files = None;
        self.read_templates();
        if let Some(campaign) = &self.campaign {
            self.index_change
                .add(crate::lookup::Changed::templates(campaign.id));
        }
    }

    pub fn gv_retry_templates(&mut self) {
        if self.folder.is_some() {
            self.refresh_templates();
            if self.gv_templates_shown()
                && self.template_draft.is_none()
                && let Some(name) = self.template.clone()
            {
                self.select_template(&name);
            }
        }
    }

    /// The words of a campaign's template that its row and menu show now.
    pub fn template_print(&mut self, name: &str) -> Option<Print> {
        let template = self.listed_template(name)?;
        let source = template.body.as_ref().ok().map(|body| body.source.clone());
        let path = template.path.clone()?;
        let words = match self.template_draft.as_mut().filter(|d| d.path == path) {
            Some(draft) => {
                draft.save();
                draft.file_text().map(str::to_owned)
            }
            None => source,
        };
        words.map(|words| Print::of(words.as_bytes()))
    }

    pub fn template_deletion(&self, name: &str, seen: Option<Print>) -> Option<NoteDeletion> {
        let path = self.listed_template(name)?.path.as_deref()?;
        Some(NoteDeletion::new(path, seen?))
    }

    /// `seen`: the words as the menu or the page showed them.
    pub fn delete_template(&mut self, name: &str, seen: Option<Print>, plan: &NoteDeletion) {
        let template = self.listed_template(name);
        let path = template.and_then(|template| template.path.clone());
        let (Some(path), Some(seen)) = (path, seen) else {
            return;
        };
        let open = self.template_draft.as_ref().filter(|d| d.path == path);
        if open.is_some_and(|draft| draft.unsaved()) {
            return self.acts.refuse(format!(
                "Not deleted. “{name}” has words that are not saved. Save them first."
            ));
        }
        let is_open = open.is_some();
        if let Err(why) = self.check_owners([path.as_path()]) {
            return self.acts.refuse(why);
        }
        let act = match plan.delete(&path, &seen) {
            Ok(act) => act,
            Err(why) => return self.acts.refuse(why),
        };
        if is_open {
            self.template_draft = None;
            self.template = None;
        }
        self.refresh_templates();
        self.left().remove(&template_key(name));
        let (words, undo) = (format!("Deleted “{name}”."), format!("Undo delete {name}"));
        let name = name.to_owned();
        // Undo keeps its own words even if another template later uses this name.
        self.acts
            .checked(template_key(&name), words, undo, move |sessions| {
                sessions.check_owners([path.as_path()])?;
                crate::sessions::restore_template(&act)?;
                sessions.refresh_templates();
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

    /// Words that the page put in the editor already.
    pub fn gv_template_insert(
        &mut self,
        path: &Path,
        base: BodyRevision,
        edit: Edit,
    ) -> Option<Snapshot> {
        let changed = self.change_template(path, |body| body.edit_stating(base, edit));
        changed.map(|(_, now)| now)
    }

    pub fn gv_template_step(&mut self, path: &Path, back: bool) -> Option<Snapshot> {
        let changed = self.change_template(path, |body| body.step(back));
        changed.map(|(_, now)| now)
    }

    /// An explicit retry can beat the next file check. Follow the original file
    /// first so a change needs a choice and a missing file is never recreated.
    pub(super) fn save_editor(&mut self, template: bool) {
        let draft = if template {
            &mut self.template_draft
        } else {
            &mut self.draft
        };
        let Some(draft) = draft.as_mut().filter(|_| !self.modal) else {
            return;
        };
        if draft.state.is_missing() {
            draft.follow_disk();
        }
        draft.save();
        if self.folder_read_failed() {
            self.check_files();
        }
    }

    pub fn gv_save_template(&mut self) {
        self.save_editor(true);
    }

    /// The words in the field of the settings, also before the DM saves them.
    pub fn typed_folder(&self) -> &str {
        &self.folder_text
    }

    /// The folder that Splat reads, as the DM saved it.
    pub fn saved_folder(&self) -> &str {
        &self.saved_folder_text
    }

    pub fn set_folder_text(&mut self, words: &str) {
        if self.folder_text != words {
            words.clone_into(&mut self.folder_text);
            self.folder_saved = false;
            self.folder_decision = FolderDecision::Idle;
            self.folder_review = None;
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

    /// Poll supplies the Timeline before the first frame that could show another folder.
    pub fn discard_folder(&mut self) {
        self.discard_folder_when(None);
    }

    pub fn discard_folder_when(&mut self, lock: Option<&'static str>) {
        self.folder_decision = FolderDecision::Discard(lock);
    }

    pub fn can_retry_saved_folder(&self) -> bool {
        matches!(self.folder_decision, FolderDecision::Discarded(_))
    }

    pub fn retry_saved_folder(&mut self, lock: Option<&'static str>) {
        if self.can_retry_saved_folder() {
            self.folder_decision = FolderDecision::Retry(lock);
        }
    }

    pub(super) fn finish_folder_discard(&mut self, book: &Book) {
        if let FolderDecision::Discard(lock) | FolderDecision::Retry(lock) = self.folder_decision
            && let Err(why) = self.follow_setting(book, lock, false)
        {
            self.folder_text.clone_from(&self.saved_folder_text);
            self.folder_review = None;
            self.folder_decision = FolderDecision::Discarded(why);
        }
    }

    pub fn folder_changed_outside(&self) -> bool {
        matches!(self.folder_decision, FolderDecision::Changed(..))
    }

    /// What the folder's save row shows. An unchanged folder does not say why Save waits.
    pub fn folder_save<'a>(&mut self, book: &Book, locked: Option<&'a str>) -> design::Save<'a> {
        let changed = self.folder_unsaved();
        let waits = locked.map(Cow::from).or_else(|| {
            if changed {
                self.folder_wait(book)
            } else {
                None
            }
        });
        let waits = waits.or_else(|| {
            (self.folder_changed_outside() || self.folder_keeps().is_some())
                .then(|| "Choose how to save below.".into())
        });
        design::Save {
            changed,
            waits: waits.filter(|_| changed),
            failed: matches!(
                self.folder_decision,
                FolderDecision::Refused(_)
                    | FolderDecision::Interrupted(_)
                    | FolderDecision::Recheck(_)
                    | FolderDecision::Changed(..)
            ) || matches!(self.folder_error, Some(FolderFault::NotSaved(_))),
            saved: self.folder_saved,
            ..Default::default()
        }
    }

    /// What the settings say under the field.
    pub fn folder_problem(&self) -> Option<String> {
        match &self.folder_decision {
            FolderDecision::Refused(why)
            | FolderDecision::Interrupted(why)
            | FolderDecision::Recheck(why)
            | FolderDecision::Changed(_, why) => Some(why.clone()),
            FolderDecision::Discarded(why) => Some(format!("Folder edit discarded. {why}")),
            _ => self.folder_fault(),
        }
    }

    pub fn folder_fault(&self) -> Option<String> {
        self.folder_error.clone().map(String::from)
    }

    pub fn folder_move_wait(&self) -> Option<&'static str> {
        let review = self.folder_review.as_ref()?;
        (!review.links.is_empty()).then_some("Move the links by hand first.")
    }

    pub fn folder_question(&mut self) -> Option<String> {
        if self.folder_changed_outside() {
            return None;
        }
        let now = self.folder_keeps();
        if let (Some(before), Some(after)) = (&self.folder_review, &now)
            && !Rc::ptr_eq(before, after)
            && !before.same_question(after)
        {
            self.folder_decision.files_changed();
        }
        self.folder_review = now;
        let review = self.folder_review.as_ref()?;
        let count = review.count();
        let mut kept = Vec::new();
        if count.files > 0 {
            kept.push(design::count(count.files, "file", "files"));
        }
        let warning = if let Some(why) = review.link_warning() {
            kept.push(design::count(
                count.links,
                "symbolic link",
                "symbolic links",
            ));
            format!(" The session list skips linked files and folders. {why}")
        } else {
            String::new()
        };
        let kept = kept.join(" and ");
        Some(format!(
            "The folder “{}” keeps {kept}. If you save without moving, Splat only shows files from “{}”.{warning}",
            self.saved_folder_text,
            self.folder_text.trim()
        ))
    }

    fn folder_busy(&self, book: &Book) -> Option<&'static str> {
        if self.live.is_some() {
            Some("Stop the recording first.")
        } else if self.processing() {
            Some("Wait for processing to finish.")
        } else if self.using_old_notes() || self.identity_undo.is_some() {
            Some("Wait for the session files to finish saving.")
        } else if self.busy_with_edit() || book.not_saved() || book.unsaved() {
            Some("Choose what to do with the unsaved file first.")
        } else if (!self.other_forms.is_empty() || self.has_unsent_forms())
            && (self.has_unsent_scene()
                || !self.current_folder().as_deref().is_some_and(missing_root))
        {
            Some("Finish or cancel the form on the Session page first.")
        } else {
            None
        }
    }

    pub fn folder_wait(&mut self, book: &Book) -> Option<Cow<'static, str>> {
        self.folder_busy(book)
            .map(Into::into)
            .or_else(|| self.folder_files().as_ref().err().cloned().map(Into::into))
    }

    fn current_folder(&self) -> Option<Cow<'_, Path>> {
        let campaign = self.campaign.as_ref()?;
        self.folder.as_deref().map(Cow::Borrowed).or_else(|| {
            crate::sessions::resolve(campaign, &self.saved_folder_text)
                .ok()
                .map(Cow::Owned)
        })
    }

    fn folder_files(&mut self) -> &Result<Rc<StorageFiles>, String> {
        if self.folder_files.is_none() {
            self.folder_files = Some(self.read_folder_files());
        }
        self.folder_files.as_ref().unwrap()
    }

    fn read_folder_files(&self) -> Result<Rc<StorageFiles>, String> {
        let Some(folder) = self.current_folder() else {
            return Ok(Rc::default());
        };
        if missing_root(&folder) {
            return Ok(Rc::new(StorageFiles {
                missing: true,
                ..Default::default()
            }));
        }
        crate::sessions::storage_files(&folder, self.campaign.as_ref()).map(Rc::new)
    }

    fn folder_keeps(&mut self) -> Option<Rc<StorageFiles>> {
        if !self.folder_unsaved() {
            return None;
        }
        let review = self.folder_files().as_ref().ok()?;
        let count = review.count();
        (count.files > 0 || count.links > 0).then(|| Rc::clone(review))
    }

    pub fn folder_act(&mut self, book: &Book, act: FolderAct) {
        let result = match act {
            FolderAct::Review => self.follow_setting(book, None, true),
            _ => self.change_folder(book, act),
        };
        if let Err(why) = result {
            self.folder_decision.refused(why);
        }
    }

    // The first comparison protects the edit. The second protects the active folder
    // when a repaired campaign opened a different folder during that edit.
    fn reviewed_setting(&self, setting: &FolderSetting) -> bool {
        self.folder_base.as_ref() == Some(setting)
            && setting.name().unwrap_or(DEFAULT_FOLDER) == self.saved_folder_text
    }

    fn ask_again(&mut self, document: &CampaignDocument, setting: FolderSetting) {
        let saved = setting.name().unwrap_or("an invalid folder");
        let why = format!(
            "The session folder changed in {}. It now says “{saved}”. Choose Review saved folder to keep your edit. Choose Discard to use “{saved}”.",
            document.path
        );
        self.folder_review = None;
        self.folder_decision = FolderDecision::Changed(setting, why);
    }

    /// Both choices follow the saved folder before any new review. A lock leaves
    /// the choice pending. Only a failed read or an unusable setting returns an error.
    fn follow_setting(
        &mut self,
        book: &Book,
        lock: Option<&str>,
        keep: bool,
    ) -> Result<(), String> {
        let campaign = self.campaign.as_ref().ok_or("No campaign is open.")?;
        let current = self.folder.as_ref().map(|_| self.saved_folder_text.clone());
        let using = |why: String| match &current {
            Some(name) => format!("Still using {name}. {why}"),
            None if keep => format!("Cannot review the saved folder. {why}"),
            None => why,
        };
        let document = CampaignDocument::load(campaign).map_err(using)?;
        let setting = FolderSetting::read(&document).map_err(using)?;
        if keep
            && !matches!(&self.folder_decision, FolderDecision::Changed(seen, _) if *seen == setting)
        {
            self.ask_again(&document, setting);
            return Ok(());
        }
        if self.reviewed_setting(&setting) {
            if !keep {
                self.folder_text.clone_from(&self.saved_folder_text);
            }
            self.folder_decision = FolderDecision::Idle;
            self.folder_review = None;
            return Ok(());
        }
        let name = setting
            .name()
            .map_err(|why| using(format!("{}: {why}", document.path)))?
            .to_owned();
        let reason = |why: String| using(format!("Cannot switch to {name}. {why}"));
        // A lock keeps the original choice available, even after the edit is gone.
        if let Some(wait) = lock.or_else(|| self.folder_busy(book)) {
            self.folder_decision.refused(reason(wait.to_owned()));
            return Ok(());
        }
        let choice = setting.choice(campaign).map_err(reason)?;
        let folder = crate::sessions::prepared_folder(campaign, &choice)
            .map_err(|why| reason(why.into()))?;
        check_location(&folder).map_err(reason)?;
        campaign
            .files_in(&folder)
            .check_note(&folder.join(splat_campaign::timeline::FILE))
            .map_err(reason)?;
        self.flush();
        if let Some(wait) = self.folder_busy(book) {
            self.folder_decision.refused(reason(wait.to_owned()));
            return Ok(());
        }
        if !keep {
            self.folder_text.clone_from(&name);
        }
        self.use_folder(document, folder, setting, name, false);
        Ok(())
    }

    fn change_folder(&mut self, book: &Book, act: FolderAct) -> Result<(), String> {
        if !self.folder_unsaved() {
            return Ok(());
        }
        let campaign = self.campaign.clone().ok_or("No campaign is open.")?;
        let document = CampaignDocument::load(&campaign)?;
        let setting = FolderSetting::read(&document)?;
        if !self.reviewed_setting(&setting) {
            self.ask_again(&document, setting);
            return Ok(());
        }
        self.flush();
        self.folder_files = None;
        if let Some(wait) = self.folder_wait(book) {
            return Err(format!("Not changed. {wait}"));
        }
        let now = self.folder_keeps();
        let as_shown = match act {
            FolderAct::Save => now.is_none(),
            _ => now.is_some() && now == self.folder_review,
        };
        if !as_shown {
            return Err("Not changed. The files in the current folder changed. Check them, then choose again.".to_owned());
        }
        let name = self.folder_text.trim().to_owned();
        let (folder, moved) = if act == FolderAct::Move {
            let old = setting.choice(&campaign)?.current(&campaign)?;
            let files = now.as_deref().expect("reviewed files");
            match crate::sessions::move_reviewed(&document, &old, &name, files) {
                Ok((folder, count)) => (folder, Some(count)),
                Err(why) => {
                    self.folder_files = None;
                    if self.folder_keeps() == now {
                        return Err(why);
                    }
                    self.folder_review = None;
                    self.folder_decision = FolderDecision::Interrupted(why);
                    return Ok(());
                }
            }
        } else {
            if self
                .folder_files()
                .as_ref()
                .is_ok_and(|files| files.missing)
            {
                let target = crate::sessions::resolve(&campaign, &name)?;
                check_location(&target)?;
            }
            (crate::sessions::save_folder_in(&document, &name)?, None)
        };
        self.folder_text.clone_from(&name);
        self.use_folder(document, folder, FolderSetting::selected(&name), name, true);
        if let Some(moved) = moved {
            let moved = design::count(moved, "file", "files");
            let words = format!("Moved {moved} to {}.", self.folder_text);
            self.acts.say("folder", words);
        }
        Ok(())
    }

    fn use_folder(
        &mut self,
        document: CampaignDocument,
        folder: PathBuf,
        setting: FolderSetting,
        name: String,
        saved: bool,
    ) {
        let same = self.folder.as_ref() == Some(&folder);
        self.folder = Some(folder);
        self.manifest = Some(document);
        self.folder_base = Some(setting);
        self.saved_folder_text = name;
        self.folder_saved = saved;
        self.folder_decision = FolderDecision::Idle;
        self.folder_review = None;
        self.asks.push(Ask::Manifest);
        if same {
            self.read_folder();
            return;
        }
        self.folder_error = None;
        self.acts.clear();
        self.left().clear();
        self.draft = None;
        self.template_draft = None;
        self.template = None;
        // The old folder may have moved while Details was open. Reopen only
        // the same session. A different folder leaves those words in Drafts.
        let details = self.form.as_ref().and_then(Form::owner);
        self.refresh();
        let found = details.filter(|id| self.place_of(*id).is_some());
        if found != details {
            self.leave_form();
        }
        self.select(found.or_else(|| self.opens_with()));
    }
}
