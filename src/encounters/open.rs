//! The open editor as one value: it leaves with all that belongs to it, and comes back whole.

use super::*;
use splat_content::recovery::{Drafts, Kind};
use std::cell::Cell;

/// A closed note's pending roll belongs to a row and its creature, or to the note itself.
type RollPlace = Option<(String, Uuid)>;
pub(super) type Rolls = BTreeMap<Uuid, Vec<(RollPlace, String)>>;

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

    fn lists(&mut self) -> impl Iterator<Item = (Uuid, Uuid, &[Row], &mut edit::Typed)> {
        let draft = self.draft.iter_mut().flat_map(|draft| {
            let groups = draft.groups.iter_mut().map(Doc::lists);
            std::iter::once(draft.doc.lists()).chain(groups)
        });
        draft.chain(self.group.iter_mut().map(Doc::lists))
    }

    pub(super) fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Encounter::dirty)
            || self.group.as_ref().is_some_and(Doc::dirty)
    }

    pub(super) fn all_groups_mut(&mut self) -> impl Iterator<Item = &mut Doc<Team>> {
        let owned = self.draft.iter_mut().flat_map(|draft| &mut draft.groups);
        self.group.iter_mut().chain(owned)
    }

    /// Follow a background read without closing the editor or moving its scroll position.
    pub(super) fn refresh(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        let mut result = self
            .draft
            .as_mut()
            .map_or(Ok(()), |draft| draft.doc.refresh(snapshot));
        // Report the first error and still refresh the other files.
        for group in self.all_groups_mut() {
            result = result.and(group.refresh(snapshot));
        }
        result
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
        self.keep_rolls();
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
        self.take_rolls();
    }

    /// The open editor closes: its rolls wait for their notes.
    pub(super) fn keep_rolls(&mut self) {
        let Some(Snapshot { catalogue, .. }) = &self.snapshot else {
            return;
        };
        let roster = self.open.draft.as_ref().map(|draft| draft.id);
        for (id, own, rows, typed) in self.open.lists() {
            let own = own.to_string();
            for (name, roll) in typed.extract_if(.., |name, _| is_roll(name)) {
                let Some((key, _)) = name.rsplit_once(':') else {
                    continue;
                };
                let place = if own == key {
                    None
                } else {
                    let Some(at) = edit::index(rows, key) else {
                        continue;
                    };
                    let Some(creature) = rows[at].id_in(catalogue) else {
                        continue;
                    };
                    if Some(id) != roster && unique_member(rows, catalogue, creature).is_none() {
                        continue;
                    }
                    Some((key.to_owned(), creature))
                };
                self.rolls.entry(id).or_default().push((place, roll));
            }
        }
    }

    /// Roster keys survive a reorder. Group members have no saved key.
    pub(super) fn take_rolls(&mut self) {
        let Some(Snapshot { catalogue, .. }) = &self.snapshot else {
            return;
        };
        let roster = self.open.draft.as_ref().map(|draft| draft.id);
        for (id, own, rows, typed) in self.open.lists() {
            for (place, roll) in self.rolls.remove(&id).into_iter().flatten() {
                let key = match place {
                    None => own.to_string(),
                    Some((key, creature)) if Some(id) == roster => {
                        if !rows
                            .iter()
                            .any(|row| row.key == key && row.id_in(catalogue) == Some(creature))
                        {
                            continue;
                        }
                        key
                    }
                    Some((_, creature)) => {
                        let Some(row) = unique_member(rows, catalogue, creature) else {
                            continue;
                        };
                        row.key.clone()
                    }
                };
                typed.insert(format!("{key}:{ROLL}"), roll);
            }
        }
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

    /// The editor as its file has it now, also after a move of the file. `None` without a file.
    fn fresh(&self, open: &Open) -> Result<Option<Open>, String> {
        let ((false, Some(path)), Some(active)) = (open.file(), &self.active) else {
            return Ok(None);
        };
        let read = |path: &str| {
            let again: Open = if open.group.is_some() {
                Doc::open_group(&active.path, path, self.snapshot.as_ref())?.into()
            } else {
                Encounter::open(&active.path, path)?.into()
            };
            let mine = again.id() == open.id();
            mine.then_some(again)
                .ok_or_else(|| format!("{path} holds another note now."))
        };
        let moved = || self.snapshot.as_ref()?.own_file(open.id()?);
        let again = read(path).or_else(|why| moved().map_or(Err(why), |(path, _)| read(path)));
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
        // Unreadable rolls can be rolled again. Their loss must not set aside a draft.
        let (waiting, rolls) =
            drafts.claim::<serde_json::Value>(&self.draft_editor, Kind::ENCOUNTER_ROLLS);
        if let Some(rolls) = rolls.and_then(|value| serde_json::from_value::<Rolls>(value).ok()) {
            self.rolls.extend(rolls);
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
            if !self.draft_dirty() {
                // Only a roll was kept: the note opens as it is now.
                let again = self.fresh(&self.open).ok().flatten();
                self.show(again.unwrap_or_default());
            }
            if creature {
                self.pane = NarrowPane::Add;
            }
        }
        let mut typed = self.all_typed();
        let rolled = typed.any(|typed| typed.keys().any(|name| is_roll(name)));
        waiting.changes(drafts, !self.rolls.is_empty(), || &self.rolls);
        handle.changes(drafts, self.draft_dirty() || rolled, || &self.open);
    }
}

fn unique_member<'a>(rows: &'a [Row], catalogue: &Catalogue, creature: Uuid) -> Option<&'a Row> {
    let mut members = rows
        .iter()
        .filter(|row| row.id_in(catalogue) == Some(creature));
    let row = members.next()?;
    members.next().is_none().then_some(row)
}
