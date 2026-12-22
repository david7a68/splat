//! The open editor as one value: it leaves with all that belongs to it, and comes back whole.

use super::*;
use splat_content::recovery::{Drafts, Kind};
use std::cell::Cell;

/// One encounter with its groups, or one group.
#[derive(Default, Serialize, Deserialize)]
pub struct Open {
    pub draft: Option<Encounter>,
    pub group: Option<Doc<Team>>,
    pub(super) creature: Option<CreatureDraft>,
    /// Results of the rows. Each names the opening of the note that it belongs to.
    #[serde(skip)]
    pub row_acts: Acts<Encounters>,
    /// How the last save ended.
    #[serde(skip)]
    pub(super) saved: Option<Result<(), String>>,
    /// The session that opened the editor.
    pub from_session: Option<Uuid>,
    /// The first save links the encounter in the plan of that session.
    pub(super) plan_on_save: bool,
    /// The group belongs to a session plan, which shows it in place of Encounters.
    pub(super) in_plan: bool,
    pub expanded: Option<String>,
}

impl From<Encounter> for Open {
    fn from(draft: Encounter) -> Self {
        Self {
            draft: Some(draft),
            ..Self::default()
        }
    }
}

impl From<Doc<Team>> for Open {
    fn from(group: Doc<Team>) -> Self {
        Self {
            group: Some(group),
            ..Self::default()
        }
    }
}

impl Open {
    pub fn id(&self) -> Option<Uuid> {
        let group = self.group.as_ref().map(|group| group.id);
        self.draft.as_ref().map(|draft| draft.id).or(group)
    }

    /// The key and the name of the open draft.
    pub fn title(&self) -> Option<(Uuid, String)> {
        let group = self.group.as_ref();
        let group = group.map(|group| (group.key, group.name.clone()));
        let draft = self.draft.as_ref();
        group.or_else(|| draft.map(|draft| (draft.key, draft.name.clone())))
    }

    /// The object that the result of a discard belongs to.
    fn object(&self) -> Option<String> {
        let word = [ENCOUNTER_DRAFT, GROUP_DRAFT][usize::from(self.group.is_some())];
        self.id().map(|id| format!("{word} {id}"))
    }

    /// Whether the file is gone, and its path when the editor has one.
    fn file(&self) -> (bool, Option<&str>) {
        fn file<M>(doc: &Doc<M>) -> (bool, Option<&str>) {
            let path = doc.baseline.as_ref().map(|_| &*doc.path);
            (doc.disk.file_gone(), path)
        }
        let group = self.group.as_ref().map(file);
        let draft = self.draft.as_ref().map(|draft| file(&draft.doc));
        draft.or(group).unwrap_or_default()
    }

    pub(super) fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Encounter::dirty)
            || self.group.as_ref().is_some_and(Doc::dirty)
    }

    /// Whether a row uses this creature. `new` does not count while it is as Splat made it.
    pub(super) fn uses(&self, id: Uuid, new: Option<&Row>) -> bool {
        fn uses<M>(doc: &Doc<M>, id: Uuid, new: Option<&Row>) -> bool {
            let made = |row: &Row| Some(row) == new && !edit::half_typed(&doc.typed, &row.key);
            let mut rows = doc.rows.iter().filter(|row| !made(row));
            rows.any(|row| row.creature.as_ref().is_some_and(|c| c.id == Some(id)))
        }
        let groups = self.draft.iter().flat_map(|draft| &draft.groups);
        let mut gone = self.draft.iter().flat_map(|draft| &draft.deleted);
        self.draft.iter().any(|draft| uses(&draft.doc, id, new))
            || groups.chain(&self.group).any(|group| uses(group, id, new))
            || gone.any(|group| uses(group, id, None))
    }
}

impl Encounters {
    /// Put this editor on screen in place of what was open. A group of a plan sets a clean
    /// editor aside, and gives it back when it closes.
    pub(super) fn show(&mut self, next: Open) {
        let was = std::mem::replace(&mut self.open, next);
        if !self.open.in_plan {
            let aside = std::mem::take(&mut self.aside);
            if was.in_plan && self.open.id().is_none() {
                self.open = self.fresh(&aside).ok().flatten().unwrap_or(aside);
            }
        } else if !was.in_plan {
            self.aside = was;
        }
        let group = self.open.group.as_ref();
        let empty = group.is_some_and(|group| group.rows.is_empty());
        self.pane = [NarrowPane::Roster, NarrowPane::Add][usize::from(empty)];
        self.search.clear();
        self.take_refusal();
    }

    /// The Encounters page is on screen: a clean group of a plan gives way to its own editor.
    pub fn on_page(&mut self) {
        if self.open.in_plan && !self.draft_dirty() {
            self.show(Open::default());
        }
    }

    /// Discard the open editor and read its file again. Undo brings back all of it.
    pub fn discard(&mut self) {
        self.close_creature();
        let Some(object) = self.open.object() else {
            return;
        };
        let open = std::mem::take(&mut self.open);
        self.open.in_plan = open.in_plan;
        let gone = match self.fresh(&open) {
            Ok(Some(fresh)) => {
                self.open = fresh;
                false
            }
            Ok(None) => open.file().0,
            Err(error) => {
                self.fail(error);
                false
            }
        };
        let name = open.title().map(|(_, name)| name).unwrap_or_default();
        let (words, undo) = save::discarded(&name, gone);
        let open = Cell::new(Some(open));
        self.acts.done(object, words, undo, move |world| {
            if world.draft_dirty() {
                return Err(BLOCKED_BY_DRAFT.into());
            }
            if let Some(open) = open.take() {
                world.show(open);
            }
            Ok(())
        });
    }

    /// The editor as its file has it now. `None` without a file.
    fn fresh(&self, open: &Open) -> Result<Option<Open>, String> {
        let ((false, Some(path)), Some(active)) = (open.file(), &self.active) else {
            return Ok(None);
        };
        let again = if open.group.is_some() {
            Doc::open_group(&active.path, path, self.snapshot.as_ref()).map(Open::from)
        } else {
            Encounter::open(&active.path, path).map(Open::from)
        };
        again.map(|again| {
            Some(Open {
                from_session: open.from_session,
                in_plan: open.in_plan,
                ..again
            })
        })
    }

    /// A change of a draft ends the Undo of its last discard.
    pub(super) fn end_discards(&mut self) {
        let open = self.open.object().filter(|_| self.open.dirty());
        let creature = self.open.creature.as_ref().filter(|form| form.dirty());
        let creature = creature.map(CreatureDraft::object);
        for object in open.into_iter().chain(creature) {
            self.acts.changed(object);
        }
    }

    /// Take back the drafts of the last session once, then keep the open ones.
    pub fn recover(&mut self, drafts: &mut Drafts) {
        let (Some(active), Some(snapshot)) = (&self.active, &self.snapshot) else {
            return;
        };
        if Some(active.id) != drafts.campaign() {
            return;
        }
        let (handle, kept) = drafts.claim::<Open>(&self.draft_editor, Kind::ENCOUNTERS);
        if let Some(mut kept) = kept {
            if self.draft_dirty() {
                return;
            }
            let draft = kept.draft.iter_mut();
            for draft in draft {
                draft.doc.resume(snapshot);
                draft
                    .groups
                    .iter_mut()
                    .for_each(|group| group.resume(snapshot));
            }
            kept.group
                .iter_mut()
                .for_each(|group| group.resume(snapshot));
            let creature = kept.creature.take().filter(CreatureDraft::dirty);
            kept.creature = creature.and_then(|form| form.resume(snapshot));
            let creature = kept.creature.is_some();
            self.show(kept);
            if creature {
                self.pane = NarrowPane::Add;
            }
        }
        handle.changes(drafts, self.draft_dirty(), || &self.open);
    }
}
