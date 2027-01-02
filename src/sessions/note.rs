//! The open note: its focus, its caret, the edits of the page's editor, and the lines that
//! other pages add to it.
use super::*;
use crate::design::acts::Redo;
use crate::sessions::{NotShown, NoteView};
use splat_content_ui::note_editor::{FreshLine, history::Change};

pub type NotePreviews = design::memo::Revised<Arc<[NotePreview]>>;

#[derive(Clone, Debug)]
pub struct NotePreview {
    pub range: std::ops::Range<usize>,
    pub content: PreviewContent,
}

#[derive(Clone, Debug)]
pub enum PreviewContent {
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

pub(super) struct WaitingWords {
    owner: (Uuid, BodyRevision),
    words: String,
}

pub const NOTE_WAITS: &str =
    "The note open in Session has unsaved changes. Choose what to keep first.";

pub(super) enum NoteLine {
    Play,
    Created(BodyRevision),
    /// The start of the section after one with no words.
    Before(splat_content_ui::note_editor::history::Place),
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
    let brk = Change { at, old: 0, new: 2 };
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

pub(super) struct SceneTask {
    session: Uuid,
    scene: String,
    before: String,
    after: String,
}

impl SceneTask {
    fn change(&self, undo: bool) -> (&str, &str) {
        if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        }
    }

    /// The line number for a write and the byte of its checkbox for the reader.
    fn locate(
        &self,
        headings: &crate::sessions::Headings<'_>,
        undo: bool,
    ) -> Option<(usize, usize)> {
        let (expected, other) = self.change(undo);
        scene_task_line(headings, &self.scene, expected, other)
    }
}

/// Find the same task even if earlier lines moved. Neither a repeated heading nor a
/// second copy of the task (checked or unchecked) identifies one line.
fn scene_task_line(
    headings: &crate::sessions::Headings<'_>,
    scene: &str,
    expected: &str,
    other: &str,
) -> Option<(usize, usize)> {
    use crate::sessions::Kind;
    let mut sections = headings.sections(scene);
    let section = sections.next()?;
    if sections.next().is_some() {
        return None;
    }
    let mut tasks = headings
        .blocks(section.words)
        .take_while(|block| block.kind != Kind::Heading)
        .filter(
            |block| matches!(block.kind, Kind::Words(line) if line == expected || line == other),
        );
    let task = tasks.next()?;
    let byte = task.lines.start + expected.find('[')?;
    (task.kind == Kind::Words(expected) && tasks.next().is_none()).then_some((task.number, byte))
}

impl Sessions {
    pub(super) fn draft_owner(&self) -> Option<(Uuid, BodyRevision)> {
        Some((self.selected?, self.draft.as_ref()?.body.snapshot().load))
    }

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

    /// The open form takes the keyboard, else the note.
    pub fn gv_focus_words(&mut self) {
        match self.form {
            Some(_) => self.focus_form = Some(FormFocus::TitleEnd),
            None => self.refocus_note = true,
        }
    }

    pub fn gv_note_outline(&self) -> Option<(Snapshot, usize)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.word_count()))
    }

    pub fn gv_show_in_note(&mut self, at: usize) {
        self.show_added(at);
        if self.caret_to_show.is_some() {
            self.refocus_note = true;
        }
    }

    /// The keyboard goes to the first word under the heading whose line ends at `from`. With no
    /// word it goes to a line for them, as the outline does. It never stands in another heading.
    pub fn gv_write_under(&mut self, from: usize) {
        let Some(draft) = &self.draft else {
            return;
        };
        let (note, headings) = (draft.body.as_str(), draft.body.headings());
        let mut after = headings.iter().map(|heading| heading.lines.start);
        let next = after.find(|start| *start >= from).unwrap_or(note.len());
        let Some(words) = note.get(from..next) else {
            return;
        };
        match words.find(|one: char| !one.is_whitespace()) {
            Some(first) => self.gv_show_in_note(from + first),
            None => self.focus_notes = draft.body.place_now(next..next).map(NoteLine::Before),
        }
    }

    /// The note brings the line that an act added into view. The keyboard stays at the act.
    pub(super) fn show_added(&mut self, at: usize) {
        let Some(session) = self.selected else {
            return;
        };
        self.caret_to_show = self
            .draft
            .as_ref()
            .and_then(|draft| draft.body.place_now(at..at))
            .map(|place| (session, place));
    }

    pub fn gv_cancel_note_jump(&mut self) {
        self.caret_to_show = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn gv_fail_note_writes(&mut self, code: Option<i32>) {
        let file = self.draft.as_ref().map(|draft| draft.path.clone());
        splat_content_ui::note_draft::FAILING_FILE.set(file.zip(code));
    }

    pub fn gv_note_snapshot(&self) -> Option<Snapshot> {
        let mut now = self.draft.as_ref()?.body.snapshot();
        now.header = self.gv_selected_note().map_or(0, |note| {
            crate::sessions::editor_body_start(&now.words, note, self.campaign_names())
        });
        Some(now)
    }

    pub fn scene_task(&self, session: Uuid) -> Option<&design::acts::Act<Self>> {
        self.acts.of(format!("scene-task:{session}"))
    }

    pub fn ticked_scene(&mut self, session: Uuid, at: usize, before: &Snapshot, after: &Snapshot) {
        let headings = before.headings();
        let Some(scene) = headings.iter().rfind(|heading| heading.lines.end <= at) else {
            return;
        };
        let scene = scene.words.clone();
        let number = before.words[..at].matches('\n').count();
        let (Some(back), Some(expected)) = (
            before.words.lines().nth(number),
            after.words.lines().nth(number),
        ) else {
            return;
        };
        let task = plain_links(crate::sessions::bare(expected));
        let target = Rc::new(SceneTask {
            session,
            scene: scene.clone(),
            before: back.to_owned(),
            after: expected.to_owned(),
        });
        let unique = target.locate(&headings, false) == Some((number, at));
        let order = design::ResultOrder::step(design::HasUndo::Now);
        self.task_targets.retain(|_, task| task.strong_count() > 0);
        self.task_targets.insert(order, Rc::downgrade(&target));
        self.acts.swap_at(
            order,
            format!("scene-task:{session}"),
            format!("Changed task “{task}” in “{scene}”."),
            format!("Undo task “{task}” in “{scene}”"),
            Redo::NoWords,
            move |sessions| {
                let undo = sessions.acts.applied(order) == Some(true);
                sessions.with_note(session, |draft| {
                    draft.apply(session, |body| {
                        let (expected, back) = target.change(undo);
                        let line = target.locate(&crate::sessions::headings(body), undo);
                        line.filter(|_| unique)
                            .and_then(|(line, _)| crate::sessions::change_line(body, line, expected, back))
                            .ok_or_else(|| ActFault::Why("The scene or task changed or has a copy. Check the note first.".into()))
                    })
                }).map_err(|fault| fault.words().to_owned())?;
                Ok(())
            },
        );
        self.pair_step(session, format!("scene-task:{session}"));
    }

    /// Resolve the current position only on a history key. A later edit may
    /// have moved the task without changing its heading or words.
    pub fn task_position(
        &mut self,
        order: design::ResultOrder,
    ) -> Option<(Uuid, BodyRevision, usize)> {
        let task = self.task_targets.get(&order)?.upgrade()?;
        let undo = self.acts.applied(order)?;
        let note = self.gv_shown_snapshot(task.session)?;
        let (_, at) = task.locate(&note.headings(), undo)?;
        Some((task.session, note.revision, at))
    }

    /// The words of the session on the DM screen: its open draft, also while that waits for the
    /// DM's choice, else its file. Reading them opens no note.
    pub fn gv_shown_snapshot(&mut self, shown: Uuid) -> Option<Snapshot> {
        if self.session_draft(shown).is_some() {
            return self.gv_note_snapshot();
        }
        let shows = self.on_screen().session() == Some(shown);
        shows.then(|| self.read_snapshot(shown)).flatten()
    }

    pub fn gv_check_link(&self, base: BodyRevision) -> Result<(), crate::world::UnmakeError> {
        self.draft
            .iter()
            .chain(&self.template_draft)
            .find(|draft| draft.body.revision() == base)
            .ok_or_else(crate::world::UnmakeError::host_changed)?
            .check_link(base)
    }

    /// Play can keep writing in its own draft after the file goes away.
    pub(super) fn play_note(&self) -> Option<Uuid> {
        self.explicit_play().filter(|id| {
            self.selected == Some(*id) && self.draft.is_some() || self.place_of(*id).is_some()
        })
    }

    pub fn missing_play_note(&self) -> bool {
        self.explicit_play().is_some() && self.play_note().is_none()
    }

    pub fn gv_open_played(&mut self) -> Option<Uuid> {
        if self.draft_held() {
            return self.selected;
        }
        let played = self.play_note()?;
        if self.selected != Some(played) && !self.gv_locked() {
            self.select(Some(played));
        }
        (self.selected == Some(played) && self.draft.is_some()).then_some(played)
    }

    /// Go from the DM screen to a session's note, in place of what the Session page showed. A form
    /// with words stays a draft. The page of a session whose file is gone says so. The error says
    /// why the page still has another note.
    pub fn gv_go_to_note(&mut self, session: Uuid) -> Result<(), &'static str> {
        if !self.draft_held() {
            self.open(session);
        }
        let here = self.selected == Some(session);
        here.then_some(()).ok_or(NOTE_WAITS)
    }

    pub fn gv_go_to_shown(&mut self) -> Result<(), &'static str> {
        let shown = self.on_screen().session();
        self.gv_go_to_note(shown.ok_or(super::play::NO_FILE)?)
    }

    pub fn gv_composing(&mut self, session: Option<Uuid>) {
        self.composing_view = session;
    }

    pub fn gv_note_headings(&self) -> Option<(Snapshot, crate::sessions::SharedHeadings)> {
        let body = &self.draft.as_ref()?.body;
        Some((body.snapshot(), body.headings()))
    }

    pub fn gv_take_caret_to_show(&mut self, view: &NoteView) -> Option<usize> {
        if !matches!(view, NoteView::Page) {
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
            NoteLine::Play => crate::sessions::fresh_line_in_note(body.as_str()),
            NoteLine::Created(revision) => {
                let (now, line) = self.gv_first_line()?;
                (now == revision).then_some(line)?
            }
            NoteLine::Before(next) => {
                crate::sessions::fresh_line_at(body.as_str(), body.read(&next)?.start)
            }
        };
        self.caret_to_show = None;
        self.break_before_words = None;
        Some(line)
    }

    /// Where the words of a session start: the line under its first empty heading, the plan first.
    pub fn gv_first_line(&self) -> Option<(BodyRevision, FreshLine)> {
        let (body, note) = (&self.draft.as_ref()?.body, self.gv_selected_note()?);
        let line = crate::sessions::new_note_line(&body.headings(), note, self.campaign_names());
        Some((body.revision(), line))
    }

    pub fn gv_wants_focus(&self) -> bool {
        self.focus_notes.is_some() || self.refocus_note
    }

    pub fn gv_conflict_texts(&self, template: bool) -> Option<(u64, Arc<str>, Arc<str>)> {
        let draft = self.editor_draft(template)?;
        let DraftState::Conflict { seen_at, words, .. } = &draft.state else {
            return None;
        };
        Some((*seen_at, draft.body.shared(), words.clone()))
    }

    pub fn gv_has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub fn gv_note_status(&self) -> Option<Status<'static>> {
        let draft = self.draft.as_ref()?;
        Some(Self::note_state_status(draft))
    }

    pub fn gv_save_note(&mut self) {
        self.save_editor(false);
    }

    pub fn gv_note_edit(&mut self, base: BodyRevision, edit: Edit) -> Option<Applied> {
        let draft = self.draft.as_mut()?;
        let now = (self.selected, Some(draft.body.revision()));
        let new_step = self.break_before_words.take();
        let new_step = new_step.is_some_and(|(id, at)| (Some(id), Some(at)) == now && base == at);
        let thought = new_step.then(|| new_thought(draft.body.as_str(), &edit));
        let applied = match thought.flatten() {
            Some(thought) => draft.body.edit_stating(base, thought),
            None => draft.body.edit(base, edit),
        };
        draft.edited();
        Some(applied)
    }

    pub fn gv_note_step(&mut self, back: bool) {
        if !back
            && let Some(order) = self
                .draft
                .as_ref()
                .and_then(|draft| draft.body.redo_result())
            && let Err((why, text)) = self.check_scene_redo(order)
        {
            self.acts.refuse(why);
            let refusal = self.acts.newest_first().next().map(|act| act.id);
            if let Some(act) = refusal.and_then(|id| self.acts.show_result(id)) {
                act.refusal_copies
                    .push(("Copy scene".to_owned(), text.to_string()));
            }
            return;
        }
        if let Some(draft) = &mut self.draft
            && draft
                .body
                .step_with_result(back, |id| self.acts.set_suspended(id, back))
        {
            draft.edited();
            self.break_before_words = None;
        }
    }

    pub fn gv_note_own(&mut self, words: String, caret: usize) {
        self.own_words(words, Some((caret..caret, false)));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn gv_note_set(&mut self, words: &str) {
        self.own_words(words.to_owned(), None);
    }

    fn own_words(&mut self, words: String, caret: Option<(std::ops::Range<usize>, bool)>) {
        if let Some(draft) = &mut self.draft {
            if draft.body.own_words(words, caret) {
                draft.edited();
            }
            self.break_before_words = None;
        }
    }

    pub fn words_for_note(&mut self, words: String) {
        let owner = self.draft_owner();
        self.waiting_words = owner.map(|owner| WaitingWords { owner, words });
        self.refocus_note |= self.waiting_words.is_some();
    }

    pub fn gv_take_words(
        &mut self,
        insert: impl FnOnce(BodyRevision, &str) -> Option<Edit>,
    ) -> Option<bool> {
        if !self.refocus_note {
            return None;
        }
        let owner = self.draft_owner().filter(|_| self.notes_open);
        let waiting = self.waiting_words.take();
        if let Some(waiting) = waiting.filter(|waiting| Some(waiting.owner) == owner) {
            let draft = self.draft.as_mut()?;
            let revision = draft.body.revision();
            let Some(edit) = insert(revision, &waiting.words) else {
                self.waiting_words = Some(waiting);
                return Some(false);
            };
            let edit = new_thought(draft.body.as_str(), &edit).unwrap_or(edit);
            draft.body.edit_stating(revision, edit);
            draft.edited();
            self.break_before_words = None;
        }
        self.refocus_note = false;
        Some(true)
    }

    pub(super) fn insert_line(
        &mut self,
        undo: String,
        redo: Redo,
        insert: impl FnOnce(&mut String) -> Result<String, NotShown>,
    ) -> Result<(), String> {
        let (Some(draft), Some(session)) = (&mut self.draft, self.selected) else {
            return Err("Open a session first, then add it.".to_owned());
        };
        let mut said = String::new();
        let act = draft.insert(session, |body| {
            let mut body = body.to_owned();
            said = insert(&mut body)?;
            Ok(body)
        });
        self.note_done(
            said,
            undo,
            redo,
            act.map_err(|fault| fault.words().to_owned())?,
        );
        self.pair_step(session, session);
        Ok(())
    }

    fn pair_step(&mut self, session: Uuid, owner: impl ToString) {
        let result = self.acts.of(owner).map(|act| act.id);
        if let Some(id) = result
            && let Some(draft) = self.session_draft(session)
        {
            draft.body.attach_result(id);
        }
    }

    /// A line for the plan, shown in the note. The result says when the plan section is new.
    pub(super) fn insert_planned(
        &mut self,
        said: String,
        undo: String,
        redo: Redo,
        insert: impl FnOnce(&mut String) -> Result<std::ops::Range<usize>, NotShown>,
    ) -> Result<(), String> {
        let mut at = 0;
        self.insert_line(undo, redo, |body| {
            let said = said_of_plan(body, said);
            at = insert(body)?.end;
            Ok(said)
        })?;
        self.show_added(at);
        Ok(())
    }

    pub fn add_to_note(&mut self, words: &str, name: String) -> bool {
        let mut end = 0;
        let said = format!("Added “{name}” to the notes.");
        let added = self.insert_line(format!("Undo add {name}"), Redo::NoWords, |body| {
            end = insert_in_note(body, words);
            Ok(said)
        });
        match added {
            Ok(()) => self.gv_show_in_note(end),
            Err(why) if self.draft.is_some() => {
                self.acts.refuse(why);
                return false;
            }
            Err(_) => return false,
        }
        true
    }

    pub fn add_saved_to_plan(&mut self, link: Result<String, String>) {
        if self.draft.is_some()
            && let Err(why) = link.and_then(|link| self.add_link_to_plan(&link))
        {
            self.acts.refuse(why);
        }
    }

    pub fn add_link_to_plan(&mut self, link: &str) -> Result<(), String> {
        let (line, name) = (format!("- {link}"), plain_links(link));
        let said = format!("Added “{name}” to the plan.");
        self.insert_planned(said, format!("Undo add {name}"), Redo::NoWords, |body| {
            insert_in_plan(body, &line)
        })?;
        self.scenes.reveal = Some(plan::Reveal::Added);
        Ok(())
    }

    pub fn gv_open_link(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        target: &str,
        from: Option<&crate::lookup::NoteFile>,
    ) {
        let to = crate::lookup::card::Destination::from_note(index, target, from);
        self.gv_open_destination(&to);
    }
}
