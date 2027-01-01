//! The open editor as one value: it leaves with all that belongs to it, and comes back whole.

use super::*;
use crate::file_batch::Print;
use splat_content::recovery::{Drafts, Kind};

/// A roll can return to the same place only in the same file and the same lists.
pub(super) type Rolls = BTreeMap<Uuid, (Print, Vec<(usize, String)>)>;

type List<'a> = (Uuid, Print, Vec<String>, &'a mut edit::Typed);

pub(super) fn keep_list(rolls_by_file: &mut Rolls, (id, seen, keys, typed): List<'_>) {
    let places = keys.iter().enumerate();
    let rolls: Vec<_> = places
        .filter_map(|(i, key)| Some((i, typed.remove(key)?)))
        .collect();
    if !rolls.is_empty() {
        rolls_by_file.insert(id, (seen, rolls));
    }
}

/// The control of an editor that takes the keyboard when the editor next shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorFocus {
    Name,
    Search,
    /// A read brought the draft back. The DM can be at work in another place by then.
    Recovered,
}

/// One encounter with its groups, or one group.
#[derive(Default, Serialize, Deserialize)]
pub struct Open {
    pub draft: Option<Encounter>,
    pub group: Option<Doc<Team>>,
    pub(super) creature: Option<CreatureDraft>,
    /// Results of the open documents and the encounter’s group list.
    #[serde(skip)]
    pub row_acts: Acts<Encounters>,
    /// The count edit where keyboard Undo stopped, in this version of its table.
    #[serde(skip)]
    pub(super) count_edit: Option<edit::CountEdit>,
    /// How the last save ended.
    #[serde(skip)]
    pub(super) saved: Option<Result<(), String>>,
    /// The session that opened the editor.
    pub from_session: Option<Uuid>,
    /// Only this visit can return to an interrupted start.
    #[serde(skip)]
    pub(super) retry: Option<PlanRetry>,
    /// The first save links the encounter in the plan of that session.
    pub(super) plan_on_save: bool,
    /// The number belongs to this editor through discard, Undo and recovery.
    pub(super) draft_number: Option<list::DraftNumber>,
    pub expanded: Option<String>,
    /// The DM went on from the name to the search.
    pub past_name: bool,
    #[serde(skip)]
    pub focus: Option<EditorFocus>,
}

/// An Undo may restore a draft over a newer file and show the conflict.
/// Redo must still refer to the file the DM chose at the original discard.
struct DiskChoice {
    id: Uuid,
    path: String,
    seen: Option<Print>,
}

impl DiskChoice {
    fn of(old: &Open, id: Uuid, read: Option<&Open>) -> Self {
        let path = old.file(id).and_then(|(_, path)| path).unwrap_or_default();
        let seen = read.and_then(|open| {
            let file = open.draft.as_ref().and_then(|d| d.baseline.as_ref());
            let text = file.or_else(|| open.group.as_ref()?.baseline.as_ref())?;
            Some(Print::of(text.as_bytes()))
        });
        Self {
            id,
            path: path.into(),
            seen,
        }
    }

    fn check(&self, world: &Encounters) -> Result<(), String> {
        self.checked_file(world).map(drop)
    }

    fn checked_file(&self, world: &Encounters) -> Result<Option<(String, String)>, String> {
        let root = &world.active.as_ref().ok_or(STILL_READING)?.path;
        let snapshot = world.snapshot.as_ref().ok_or(STILL_READING)?;
        let files = disk::Files::new(root, snapshot)?;
        let claims = files.claiming(self.id);
        let path = match claims {
            [one] => one.as_str(),
            _ => &self.path,
        };
        let text = if path.is_empty() {
            None
        } else {
            disk::read(root, path)?
        };
        if claims.len() > 1 || text.as_ref().map(|t| Print::of(t.as_bytes())) != self.seen {
            return Err(format!(
                "{path} changed again. Check the file before discarding the draft."
            ));
        }
        Ok(text.map(|text| (path.to_owned(), text)))
    }
}

const NEWER: &str = "This draft already has newer changes.";

/// The active editor keeps its place at the top level of the local draft.
#[derive(Serialize, Deserialize)]
struct Backup<T, W> {
    #[serde(flatten)]
    active: T,
    waiting: W,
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
    /// The control takes the keyboard once.
    pub fn take_focus(&mut self, to: EditorFocus) -> bool {
        self.focus.take_if(|focus| *focus == to).is_some()
    }

    /// Where the DM goes on in a draft that comes back. In a new encounter with nothing but its
    /// name, the DM was at the name.
    fn place(&self) -> EditorFocus {
        let at_name = !self.past_name && self.creature.is_none();
        match &self.draft {
            Some(draft) if at_name && draft.only_named() => EditorFocus::Name,
            _ => EditorFocus::Search,
        }
    }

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

    fn dirty_notes(&self) -> impl Iterator<Item = Uuid> {
        let own = self.draft.iter().filter(|d| d.doc.dirty()).map(|d| d.id);
        let groups = self
            .groups()
            .filter(|group| group.dirty())
            .map(|group| group.id);
        own.chain(groups)
    }

    fn changed(&self, id: Uuid) -> bool {
        self.dirty_notes().any(|note| note == id)
            || self
                .draft
                .iter()
                .flat_map(|d| &d.deleted)
                .any(|g| g.id == id)
    }

    /// Only editable values matter here. Selection, focus and clean cards that
    /// the editor can reread do not count as later edits.
    fn unchanged_note(&self) -> impl Fn(&Open) -> bool + use<> {
        let draft = self.draft.as_ref().map(|d| d.doc.clone());
        let group = self.group.clone();
        move |open| {
            if let Some(draft) = &draft {
                open.draft
                    .as_ref()
                    .is_some_and(|d| draft.same_draft(&d.doc))
            } else {
                group
                    .as_ref()
                    .is_some_and(|g| open.groups().any(|now| g.same_draft(now)))
            }
        }
    }

    fn unchanged_editor(&self) -> impl Fn(&Open) -> bool + use<> {
        let same = self.unchanged_note();
        let cards = self.draft.as_ref().map(|d| {
            let edited: Vec<_> = d.groups.iter().filter(|g| g.dirty()).cloned().collect();
            (edited, d.deleted.clone())
        });
        move |open| {
            if !same(open) || open.creature.is_some() {
                return false;
            }
            let Some((groups, deleted)) = &cards else {
                return true;
            };
            let Some(draft) = &open.draft else {
                return false;
            };
            let edited = draft.groups.iter().filter(|g| g.dirty());
            groups.len() == edited.clone().count()
                && groups.iter().zip(edited).all(|(a, b)| a.same_draft(b))
                && deleted.len() == draft.deleted.len()
                && deleted
                    .iter()
                    .zip(&draft.deleted)
                    .all(|(a, b)| a.same_draft(b))
        }
    }

    /// `other` holds just the document being exchanged. An absent owned group
    /// represents a deleted file. Its pending edits and results still travel together.
    fn swap_note(&mut self, id: Uuid, other: &mut Open, order: &[Uuid]) -> Result<(), String> {
        let incoming = other.title();
        match (&mut self.draft, &mut other.draft) {
            (Some(a), Some(b)) if a.id == id => std::mem::swap(&mut a.doc, &mut b.doc),
            (None, None) if self.group.as_ref().is_some_and(|group| group.id == id) => {
                std::mem::swap(&mut self.group, &mut other.group);
            }
            (Some(draft), None) if draft.id != id => {
                if let Some(at) = draft.groups.iter().position(|group| group.id == id) {
                    other.group = draft.groups.splice(at..=at, other.group.take()).next();
                } else if let Some(group) = other.group.take() {
                    draft.restore_card(group, order);
                } else {
                    return Err("Open the original note first.".into());
                }
            }
            _ => return Err("Open the original note first.".into()),
        }
        if let Some((key, _)) = other.title() {
            self.row_acts.move_owner(key, &mut other.row_acts);
        }
        if let Some((key, _)) = incoming {
            other.row_acts.move_owner(key, &mut self.row_acts);
        }
        Ok(())
    }

    /// The object that the result of a discard belongs to.
    fn object(&self) -> Option<String> {
        let word = [ENCOUNTER_DRAFT, GROUP_DRAFT][usize::from(self.group.is_some())];
        self.id().map(|id| format!("{word} {id}"))
    }

    /// Whether the file is gone, and its path when the editor has one.
    fn file(&self, id: Uuid) -> Option<(bool, Option<&str>)> {
        fn file<M>(doc: &Doc<M>) -> (bool, Option<&str>) {
            let path = doc.baseline.as_ref().map(|_| &*doc.path);
            (doc.disk.file_gone(), path)
        }
        let group = self.groups().find(|group| group.id == id).map(file);
        let draft = self
            .draft
            .as_ref()
            .filter(|d| d.id == id)
            .map(|draft| file(&draft.doc));
        draft.or(group)
    }

    fn lists(&mut self) -> impl Iterator<Item = (Uuid, List<'_>)> {
        let draft = self.draft.iter_mut().flat_map(|draft| {
            let groups = draft.groups.iter_mut().map(|doc| (doc.key, doc.lists()));
            std::iter::once((draft.doc.key, draft.doc.lists())).chain(groups)
        });
        draft.chain(self.group.iter_mut().map(|doc| (doc.key, doc.lists())))
    }

    fn keep_rolls(&mut self, rolls: &mut Rolls, file: Option<Uuid>) {
        for (_, list) in self.lists() {
            if file.is_none_or(|id| id == list.0) {
                keep_list(rolls, list);
            }
        }
    }

    pub(super) fn dirty(&self, snapshot: Option<&Snapshot>) -> bool {
        self.draft.as_ref().is_some_and(|d| d.dirty(snapshot))
            || self.group.as_ref().is_some_and(Doc::dirty)
    }

    /// A new form can be saved explicitly, but opening it is not an edit.
    pub fn kept(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.edited(None))
            || self.group.as_ref().is_some_and(|g| g.edited(None))
            || self.creature.as_ref().is_some_and(CreatureDraft::dirty)
    }

    /// The last save wrote no file.
    pub fn not_saved(&self) -> bool {
        matches!(self.saved, Some(Err(_)))
    }

    pub(super) fn groups(&self) -> impl Iterator<Item = &Doc<Team>> {
        self.group
            .iter()
            .chain(self.draft.iter().flat_map(|d| &d.groups))
    }

    /// These group files move with their encounter, even while deletion waits for Save.
    pub(super) fn owned_edits(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.draft.iter().flat_map(|draft| {
            draft
                .groups
                .iter()
                .filter(|g| g.dirty())
                .chain(&draft.deleted)
                .map(|g| g.id)
        })
    }

    fn owns_card(&self, id: Uuid) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            draft.groups.iter().any(|g| {
                g.id == id
                    && self
                        .row_acts
                        .last_step_for(Some(&g.key.to_string()))
                        .is_some()
            })
        })
    }

    /// Take a card after its caller checked the edits it may remove.
    fn take_card(&mut self, id: Uuid) -> Option<Open> {
        let draft = self.draft.as_mut()?;
        let at = draft.groups.iter().position(|g| g.id == id)?;
        let group = draft.groups.remove(at);
        draft.groups_read = false;
        draft.add_to.take_if(|target| *target == id);
        let key = group.key;
        let mut card = Open::from(group);
        self.row_acts.move_owner(key, &mut card.row_acts);
        Some(card)
    }

    fn release_clean_groups(&mut self, rolls: &mut Rolls) {
        if let Some(draft) = &mut self.draft {
            draft.groups.retain_mut(|group| {
                if group.dirty()
                    || self
                        .row_acts
                        .last_step_for(Some(&group.key.to_string()))
                        .is_some()
                {
                    return true;
                }
                keep_list(rolls, group.lists());
                false
            });
            draft.group_faults.clear();
            draft.groups_read = draft.baseline.is_none();
        }
    }

    pub(super) fn missing_parent(&self) -> Option<&Encounter> {
        self.draft.as_ref().filter(|draft| draft.source.is_empty())
    }

    pub(super) fn follow(&mut self, snapshot: &Snapshot, files: &disk::Files<'_>) {
        let refreshed = self.refresh(snapshot);
        self.check_files(files, refreshed);
    }

    // Navigation can follow Save before the campaign has been read again.
    // Check the actual files without importing the old roster from the snapshot.
    fn check_files(&mut self, files: &disk::Files<'_>, mut result: Result<(), String>) {
        let conflict = self.conflict();
        if let Some(draft) = self.draft.as_mut().filter(|d| !d.source.is_empty()) {
            result = result.and(draft.check_disk(files));
        }
        for group in self.all_groups_mut() {
            result = result.and(group.check_disk(files));
        }
        if let Some(form) = self.creature.as_mut().filter(|form| form.dirty()) {
            result = result.and(form.check_disk(files));
        }
        // The files say nothing about a write that failed: its words still wait.
        if result.is_err() || conflict || !self.not_saved() {
            self.saved = result.err().map(Err);
        }
    }

    /// Whether a file of this editor was not as its draft read it.
    pub(super) fn conflict(&self) -> bool {
        let draft = self.draft.iter().map(|draft| &draft.disk);
        let groups = self.groups().map(|group| &group.disk);
        let form = self.creature.iter().map(|form| &form.disk);
        draft.chain(groups).chain(form).any(disk::Conflict::differs)
    }

    pub(super) fn all_groups_mut(&mut self) -> impl Iterator<Item = &mut Doc<Team>> {
        let owned = self.draft.iter_mut().flat_map(|draft| &mut draft.groups);
        self.group.iter_mut().chain(owned)
    }

    /// Follow a confirmed read without closing the editor or moving its scroll position.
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

    /// Whether a row uses this creature, apart from the one Undo will remove.
    pub(super) fn uses(&self, id: Uuid, new: Option<&edit::UntouchedRow>) -> bool {
        self.roster_rows(new).any(|row| row.uses_creature(id))
    }

    fn roster_rows(&self, new: Option<&edit::UntouchedRow>) -> impl Iterator<Item = &Row> {
        let roster = self.draft.iter().map(|d| (d.doc.key, &d.rows));
        let groups = self.groups().map(|g| (g.key, &g.rows));
        let deleted = self
            .draft
            .iter()
            .flat_map(|d| &d.deleted)
            .flat_map(|g| &g.rows);
        roster
            .chain(groups)
            .flat_map(move |(key, rows)| {
                rows.iter().enumerate().filter_map(move |(at, row)| {
                    (!new.is_some_and(|added| added.is_at(key, at))).then_some(row)
                })
            })
            .chain(deleted)
    }
}

/// Where an editor should appear, independently of where it was last used.
pub(super) enum Destination {
    Page,
    FromSession(Option<Uuid>),
    Creature(CreatureField),
}

impl Encounters {
    /// A discarded or replaced document takes its reader results with it.
    /// Call after the documents have traded places, including on Undo.
    fn exchange_reader_steps(&mut self, held: &mut Open) {
        if let Some(draft) = &held.draft {
            Self::move_reader_steps(draft, &mut self.acts, &mut held.row_acts);
        }
        // A note swap moves the document, but leaves its reader results in the held editor.
        if let Some(draft) = &self.open.draft {
            Self::move_reader_steps(draft, &mut held.row_acts, &mut self.acts);
        }
    }

    fn move_reader_steps(draft: &Encounter, from: &mut Acts<Self>, to: &mut Acts<Self>) {
        let owner = format!("roster:{}", draft.key);
        if from.last_step_for(Some(&owner)).is_some() {
            from.move_owner(owner, to);
        }
    }

    fn last_row_step(&self, open: &Open) -> Option<design::ResultOrder> {
        let key = open
            .draft
            .as_ref()
            .map(|draft| format!("roster:{}", draft.key));
        let reader = key.and_then(|owner| self.acts.last_step_for(Some(&owner)));
        open.row_acts.last_step_for(None).max(reader)
    }

    /// History alone must neither add a draft to the ledger nor prompt on close.
    /// Bound the clean cache to the same 100 most recent owners as the action history.
    fn trim_history(&mut self) {
        let mut owners: Vec<_> = self
            .clean_history
            .iter()
            .map(|(&id, open)| (self.last_row_step(open), id))
            .collect();
        owners.sort_unstable();
        let excess = owners.len().saturating_sub(100);
        for (at, (last, id)) in owners.into_iter().enumerate() {
            if last.is_some() && at >= excess {
                break;
            }
            if let Some(open) = self.clean_history.remove(&id)
                && let Some((key, _)) = open.title()
            {
                self.acts
                    .move_owner(format!("roster:{key}"), &mut Acts::default());
            }
        }
    }

    fn set_aside(&mut self, id: Uuid, mut open: Open) {
        if open.kept() {
            self.park(id, open);
        } else {
            // A clean editor can disappear now or when its last row step expires.
            open.keep_rolls(&mut self.rolls, None);
            self.drafts.forget_title(&open);
            if self.last_row_step(&open).is_some() {
                self.clean_history.insert(id, open);
                self.trim_history();
            }
        }
        self.ledger.forget();
    }

    /// A list deletion takes only the history of the deleted file. A surviving
    /// group can still open on its own until its encounter returns.
    pub(super) fn take_deleted_history(&mut self, id: Uuid) -> Option<Open> {
        let editor = if self.open.id() == Some(id) {
            self.open.row_acts.move_copies(&mut self.acts);
            let old = std::mem::take(&mut self.open);
            self.leave();
            Some(old)
        } else {
            self.take_parked(id)
        };
        if let Some(mut removed) = editor {
            self.drafts.forget_title(&removed);
            if let Some(draft) = &removed.draft {
                self.acts
                    .move_owner(format!("roster:{}", draft.key), &mut removed.row_acts);
                while let Some(group) = removed.draft.as_ref()?.groups.last() {
                    let group_id = group.id;
                    let card = removed.take_card(group_id)?;
                    self.set_aside(group_id, card);
                }
            }
            return Some(removed);
        }
        let owner = self
            .editors_and_history()
            .find(|open| open.groups().any(|group| group.id == id))?
            .id()?;
        self.with_editor(owner, |page| page.open.take_card(id))
            .flatten()
    }

    pub(super) fn restore_history(&mut self, id: Uuid, mut removed: Open) {
        if let Some(draft) = &removed.draft {
            removed
                .row_acts
                .move_owner(format!("roster:{}", draft.key), &mut self.acts);
        }
        // A visible parent may already have read its groups while this file
        // was absent. Return the card and its history to that same editor.
        if let Some(draft) = &mut self.open.draft
            && !draft.groups.iter().any(|card| card.id == id)
            && let Some(group) = removed.group.take_if(|group| group.belongs_to(draft.id))
        {
            removed
                .row_acts
                .move_owner(group.key, &mut self.open.row_acts);
            draft.restore_card(group, &[]);
            return;
        }
        self.set_aside(id, removed);
    }

    /// Run a row operation in its own editor without navigating, changing focus or
    /// transferring any other editor's pending fields. Reindex only that draft.
    pub(super) fn with_editor<T>(
        &mut self,
        id: Uuid,
        edit: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        if self.open.id() == Some(id) {
            return Some(edit(self));
        }
        let mut parked = self.take_parked(id)?;
        std::mem::swap(&mut self.open, &mut parked);
        let result = edit(self);
        std::mem::swap(&mut self.open, &mut parked);
        self.set_aside(id, parked);
        Some(result)
    }

    /// Parked row stores compete in the same order as the one on screen.
    pub fn row_step(&mut self, redo: bool, retry: bool) -> Option<design::acts::Choice> {
        let choose = |open: &mut Open| match (retry, redo) {
            (false, _) => open.row_acts.next(redo),
            (true, false) => open.row_acts.refused(),
            (true, true) => open.row_acts.refused_redo(),
        };
        let shown = choose(&mut self.open).map(|step| (None, step));
        let waiting = self
            .waiting_rows
            .iter()
            .filter_map(|&id| choose(self.waiting.get_mut(&id)?).map(|step| (Some(id), step)));
        let clean = self
            .clean_history
            .iter_mut()
            .filter_map(|(&id, open)| choose(open).map(|step| (Some(id), step)));
        let choices = waiting.chain(clean).chain(shown);
        let (owner, mut step) = if retry && redo {
            choices.min_by_key(|(_, step)| step.order)
        } else {
            choices.max_by_key(|(_, step)| (step.order, step.id))
        }?;
        let Some(id) = owner else { return Some(step) };
        let open = self
            .waiting
            .get(&id)
            .or_else(|| self.clean_history.get(&id))?;
        let name = self.editor_label(open)?;
        step.label = format!("{name} · {}", step.label);
        Some(step)
    }

    pub fn parked_row_owner(&self, ticket: design::ResultOrder) -> Option<(Uuid, bool)> {
        self.waiting_rows
            .iter()
            .chain(self.clean_history.keys())
            .find_map(|&id| {
                let open = self
                    .waiting
                    .get(&id)
                    .or_else(|| self.clean_history.get(&id))?;
                Some((id, open.row_acts.applied(ticket)?))
            })
    }

    pub fn take_parked_row(
        &mut self,
        owner: Uuid,
        ticket: design::ResultOrder,
    ) -> Option<(design::ResultOrder, String)> {
        self.with_editor(owner, |page| {
            let result = design::acts::undo_result(page, |p| &mut p.open.row_acts, ticket);
            // A hidden editor never goes through show() after a refusal.
            page.open.row_acts.move_copies(&mut page.acts);
            result
        })
        .flatten()
    }

    pub(super) fn park(&mut self, id: Uuid, mut open: Open) {
        self.clean_history.remove(&id);
        if open.row_acts.last_step_for(None).is_some() {
            self.waiting_rows.insert(id);
        } else {
            self.waiting_rows.remove(&id);
        }
        self.drafts.put(id, &mut open);
        self.waiting.insert(id, open);
    }

    pub(super) fn take_parked(&mut self, id: Uuid) -> Option<Open> {
        let Some(open) = self.waiting.remove(&id) else {
            return self.clean_history.remove(&id);
        };
        self.waiting_rows.remove(&id);
        self.drafts.unpark(id);
        Some(open)
    }

    pub fn editors(&self) -> impl Iterator<Item = &Open> {
        std::iter::once(&self.open).chain(self.waiting.values())
    }

    /// Back can leave a live row step without a draft.
    pub(super) fn editors_and_history(&self) -> impl Iterator<Item = &Open> {
        self.editors().chain(self.clean_history.values())
    }

    pub fn editor(&self, id: Uuid) -> Option<&Open> {
        self.waiting
            .get(&id)
            .or_else(|| (self.open.id() == Some(id)).then_some(&self.open))
    }

    /// A clean editor can still own the only copy of a removed row.
    pub(super) fn editor_with_history(&self, id: Uuid) -> Option<&Open> {
        self.editor(id).or_else(|| self.clean_history.get(&id))
    }

    fn card_owner(&self, id: Uuid) -> Option<Uuid> {
        self.editors_and_history()
            .find(|open| open.owns_card(id))
            .and_then(Open::id)
    }

    /// The list has a row for what this editor holds: it has a file, or a draft that is kept.
    pub fn has_row(&self, id: Uuid) -> bool {
        let filed = |open: &Open| matches!(open.file(id), Some((false, Some(_))));
        self.editor(id)
            .is_some_and(|open| open.kept() || filed(open))
    }

    fn owner(&self, id: Uuid) -> Option<Uuid> {
        if self.editor(id).is_some_and(Open::kept) {
            return Some(id);
        }
        self.editors()
            .find(|open| {
                open.owned_edits().any(|group| group == id)
                    || open
                        .creature
                        .as_ref()
                        .is_some_and(|form| form.id() == Some(id))
            })?
            .id()
    }

    pub(super) fn has_draft(&self, id: Uuid) -> bool {
        self.owner(id).is_some()
    }

    /// A note can be a whole editor or one part of an encounter. Resolve its owner
    /// before choosing a destination. A file read supplies only a missing editor.
    pub(super) fn visit(
        &mut self,
        id: Uuid,
        to: Destination,
        file: Option<Open>,
    ) -> Result<(), String> {
        let owner = self.owner(id);
        if let Destination::Creature(focus) = to
            && owner.is_none()
        {
            return self.read_creature(id, focus);
        }
        // A file read may find a live card. Undo of discard supplies the editor
        // itself and must install it even when a clean card has since been read.
        let restoring = file.as_ref().is_some_and(Open::kept);
        let owner = owner
            .or_else(|| {
                if restoring {
                    return None;
                }
                self.card_owner(id)
            })
            .unwrap_or(id);
        let active = self.open.id() == Some(owner)
            && (file.is_none()
                || self.open.kept()
                || owner != id
                || !restoring && self.last_row_step(&self.open).is_some());
        let next = if active {
            None
        } else {
            Some(
                self.take_parked(owner)
                    .filter(|open| !restoring || open.kept())
                    .or(file)
                    .or_else(|| self.read_note(owner))
                    .ok_or("This note is no longer in the campaign. Open it from Encounters.")?,
            )
        };
        let session = match to {
            Destination::FromSession(session) if owner == id => session,
            _ => None,
        };
        if let Some(next) = next {
            self.show(next);
        }
        if self.open.id() != Some(owner) {
            return Err(self
                .take_refusal()
                .unwrap_or_else(|| "Restore the missing encounter first.".into()));
        }
        if let Destination::Creature(focus) = to {
            self.pane = NarrowPane::Add;
            if let Some(form) = &mut self.open.creature {
                form.focus = Some(focus);
            }
            return Ok(());
        }
        if self.open.plan_on_save && matches!(to, Destination::Page) {
            return Ok(());
        }
        if self.open.from_session != session {
            self.open.plan_on_save = false;
        }
        self.open.from_session = session;
        // A visit from the drafts menu can stay in this editor. Only a switch ends its retry.
        Ok(())
    }

    pub fn resume_draft(&mut self, id: Uuid) -> bool {
        if !self.has_draft(id) {
            return false;
        }
        let there = self.return_to(Some(id));
        if there {
            self.resume_open();
        }
        there
    }

    /// The keyboard goes where the DM goes on in the open draft, and a narrow editor shows that part.
    pub fn resume_open(&mut self) {
        let place = self.open.place();
        if place == EditorFocus::Search {
            self.pane = NarrowPane::Add;
        }
        self.open.focus = Some(place);
    }

    /// `busy`: the DM has the keyboard in another place, and keeps it.
    pub fn place_recovered(&mut self, busy: bool) {
        if self.open.take_focus(EditorFocus::Recovered) && !busy {
            self.resume_open();
        }
    }

    pub(super) fn edit_file(
        &mut self,
        path: &str,
        group: bool,
        active: &Campaign,
    ) -> Result<(), String> {
        let read = if group {
            Open::from(Doc::open_group(&active.path, path, self.snapshot.as_ref())?)
        } else {
            Open::from(Encounter::open(&active.path, path)?)
        };
        self.visit(
            read.id().expect("read a note"),
            Destination::Page,
            Some(read),
        )?;
        self.ask_search();
        Ok(())
    }

    pub(super) fn create(&mut self, editor: Open, to: Destination) {
        let id = editor.id().expect("a new note");
        self.visit(id, to, Some(editor))
            .expect("a new note has its own editor");
        self.refocus_draft();
    }

    pub(super) fn leave(&mut self) {
        self.show(Open::default());
    }

    /// A draft moves whole. Only the editor on screen owns its editable values.
    fn show(&mut self, mut next: Open) {
        self.pending_save = None;
        next.row_acts.take_refusal();
        self.end_session_route();
        self.keep_rolls(None);
        self.open.row_acts.move_copies(&mut self.acts);
        let keep =
            self.open.kept()
                || self.open.row_acts.last_step_for(None).is_some()
                || self.open.draft.as_ref().is_some_and(|draft| {
                    self.acts.owner_has_redo(&format!("roster:{}", draft.key))
                });
        let mut old = self.open.id().filter(|_| keep).map(|id| {
            let mut was = std::mem::take(&mut self.open);
            was.creature = was.creature.filter(CreatureDraft::dirty);
            was.focus = None;
            was.release_clean_groups(&mut self.rolls);
            (id, was)
        });
        if let Some((key, _)) = self.open.title() {
            self.drafts.forget_title(&self.open);
            // A result of `Add to encounter` ends with the draft that it can change.
            self.acts
                .move_owner(format!("roster:{key}"), &mut Acts::default());
        }
        let check = next.kept() || self.last_row_step(&next).is_some();
        if (check || old.is_some())
            && let (Some(active), Some(snapshot)) = (&self.active, &self.snapshot)
            && let Ok(files) = disk::Files::new(&active.path, snapshot)
        {
            if let Some((_, was)) = &mut old {
                was.check_files(&files, Ok(()));
            }
            if check {
                next.check_files(&files, Ok(()));
            }
        }
        if let Some((id, was)) = old
            && next.id() != Some(id)
        {
            self.set_aside(id, was);
        }
        if let Some(group) = &next.group {
            self.clean_history.remove(&group.id);
            for parent in self
                .waiting
                .values_mut()
                .chain(self.clean_history.values_mut())
            {
                if parent
                    .groups()
                    .any(|card| card.id == group.id && !card.dirty())
                {
                    parent.take_card(group.id);
                }
            }
        }
        self.take_refusal();
        if let Some(parent) = next.missing_parent() {
            self.fail(format!(
                "Restore {} to resume this draft. Splat kept your changes.",
                parent.path
            ));
            let id = parent.id;
            let held = std::mem::take(&mut next);
            self.set_aside(id, held);
        }
        // A discard or a restart releases the number while the editor is away.
        if next.draft_number.is_some()
            && let Some(id) = next.id()
        {
            self.drafts.put_title(id, &mut next);
        }
        if let Some(draft) = &next.draft {
            Self::move_reader_steps(draft, &mut next.row_acts, &mut self.acts);
        }
        self.open = next;
        self.ledger.forget();
        let empty = self
            .open
            .group
            .as_ref()
            .is_some_and(|group| group.rows.is_empty());
        let add = empty || self.open.creature.is_some();
        self.pane = [NarrowPane::Roster, NarrowPane::Add][usize::from(add)];
        self.search.clear();
        self.finder.continuing = None;
        self.take_rolls();
    }

    pub(super) fn restore_deleted_group(&mut self, owner: Uuid, mut card: Open, order: &[Uuid]) {
        let mut group = card.group.take().expect("a deleted group");
        group.disk = Default::default();
        if let Some(draft) = self.open.draft.as_mut().filter(|draft| draft.id == owner) {
            card.row_acts.move_owner(group.key, &mut self.open.row_acts);
            draft.restore_card(group, order);
            self.open.saved.take_if(|result| result.is_ok());
            self.take_rolls();
        } else if !group.dirty() {
            // A parked editor reads clean cards from disk when it resumes.
            if let Some(draft) = self
                .waiting
                .get_mut(&owner)
                .or_else(|| self.clean_history.get_mut(&owner))
                .and_then(|open| open.draft.as_mut())
            {
                draft.restore_order(group.id, order);
            }
            let id = group.id;
            card.group = Some(group);
            self.set_aside(id, card);
        } else {
            // Never switch away from another editor. If the parent is gone,
            // its group is still a complete note with a draft of its own.
            let parent = self.take_parked(owner).or_else(|| self.read_note(owner));
            if let Some(mut open) = parent {
                if let Some(draft) = &mut open.draft {
                    card.row_acts.move_owner(group.key, &mut open.row_acts);
                    draft.restore_card(group, order);
                    open.saved.take_if(|result| result.is_ok());
                    self.park(owner, open);
                    return;
                }
                if open.kept() {
                    self.park(owner, open);
                }
            }
            let id = group.id;
            card.group = Some(group);
            self.park(id, card);
        }
    }

    /// Redo may take back the edits this deletion restored, never a later
    /// draft. A clean card may have been released and read from disk again.
    pub(super) fn check_restored_group(
        &self,
        owner: Uuid,
        group: &Doc<Team>,
    ) -> Result<(), String> {
        let id = group.id;
        let mut restored = false;
        let changed = || format!("{} has other edits. Keep the group.", group.path);
        for open in self.editors_and_history() {
            if open
                .draft
                .iter()
                .flat_map(|d| &d.deleted)
                .any(|g| g.id == id)
            {
                return Err(changed());
            }
            for current in open.groups().filter(|g| g.id == id) {
                if open.id() == Some(id) && open.creature.is_some() {
                    return Err(changed());
                }
                if current.dirty() || group.dirty() {
                    if !current.same_draft(group)
                        || !matches!(open.id(), Some(key) if key == owner || key == id)
                    {
                        return Err(changed());
                    }
                    restored = true;
                }
            }
        }
        if group.dirty() && !restored {
            return Err(changed());
        }
        Ok(())
    }

    fn read_note(&self, id: Uuid) -> Option<Open> {
        let (snapshot, root) = (self.snapshot.as_ref()?, &self.active.as_ref()?.path);
        // The row of a new encounter is there before the campaign is read again.
        let row = || Some(&*snapshot.templates.first_with_id(id)?.path);
        let path = snapshot.own_file(id).map(|(path, _)| path).or_else(row)?;
        if snapshot.groups.by_id(id).is_some() {
            Doc::open_group(root, path, Some(snapshot))
                .ok()
                .map(Open::from)
        } else {
            Encounter::open(root, path).ok().map(Open::from)
        }
        .filter(|open| open.id() == Some(id))
    }

    /// Set aside rolls for the file being replaced, or for the whole editor on close or reload.
    pub(super) fn keep_rolls(&mut self, file: Option<Uuid>) {
        self.open.keep_rolls(&mut self.rolls, file);
    }

    pub(super) fn take_rolls(&mut self) {
        let mut lost = Vec::new();
        for (opening, (id, now, keys, typed)) in self.open.lists() {
            let Some((seen, rolls)) = self.rolls.remove(&id) else {
                continue;
            };
            if now != seen {
                lost.push(opening);
                continue;
            }
            for (at, roll) in rolls {
                if let Some(key) = keys.get(at) {
                    typed.insert(key.clone(), roll);
                }
            }
        }
        for key in lost {
            self.open.row_acts.warn(
                format!("{key}:rolls"),
                "This note changed. Splat cleared its pending loot rolls.",
            );
            self.open.row_acts.owned_by(key);
        }
    }

    fn reviewed_note(&mut self, id: Uuid) -> Result<Option<Open>, String> {
        let (open, files) = self.review_files()?;
        if let Some(draft) = &mut open.draft
            && draft.id == id
            && draft.disk.change.is_some()
        {
            let doc = draft.take_file(&files)?;
            return Ok(doc.map(Encounter::with_doc).map(Open::from));
        }
        if let Some(group) = open.all_groups_mut().find(|group| group.id == id)
            && group.disk.change.is_some()
        {
            return Ok(group.take_file(&files)?.map(Open::from));
        }
        // A plain discard without a comparison.
        self.fresh(&self.open, id)
    }

    /// A disk choice applies to one file. The other forms keep their edits and baselines.
    pub(super) fn take_disk_note(&mut self, id: Uuid) -> Result<(), String> {
        let owner = self.open.id().ok_or("Open the original note first.")?;
        let read = self.reviewed_note(id)?;
        if read.is_none() && owner == id {
            if self.creature_dirty() || self.open.owned_edits().next().is_some() {
                return Err(
                    "Restore the missing file first. Removing it would discard other edits.".into(),
                );
            }
            self.discard();
            return Ok(());
        }
        let disk = DiskChoice::of(&self.open, id, read.as_ref());
        let gone = read.is_none();
        let mut old = read.unwrap_or_default();
        old.from_session = self.open.from_session;
        // Undo can reopen the encounter after the editor has released its clean cards.
        let order = self
            .open
            .draft
            .as_ref()
            .filter(|_| owner != id)
            .map(|draft| draft.group_order.clone())
            .unwrap_or_default();
        self.exchange_note(id, &mut old, &[])?;
        let mut same = old.unchanged_note();
        let (_, name) = old.title().expect("the note just read");
        let (words, label) = save::discarded(&name, gone);
        let ids = self.creature_ids(old.roster_rows(None));
        let object = format!("reload:{id}");
        self.acts.end(&object);
        self.roster_swap(object, words, label, ids, move |world, restoring| {
            world.read_now()?;
            if restoring {
                if world.editors().any(|open| open.changed(id)) {
                    return Err(NEWER.into());
                }
                // An owned group may have moved out of the list on disk.
                world.observe_held(&mut old)?;
                // Back can have released the clean editor, and the file may
                // have vanished since. The held draft is still complete.
                if owner == id && world.editor_with_history(owner).is_none() {
                    world.restore_editor(&mut old)?;
                    same = world.open.unchanged_note();
                    return Ok(());
                }
            } else {
                let current = world.editor(owner).filter(|open| same(open)).ok_or(NEWER)?;
                // Undo can recover the draft without a card, or over a different
                // file. Redo installs the bytes just checked, never that other card.
                let file = disk.checked_file(world)?;
                if DiskChoice::of(current, id, Some(&old)).seen != disk.seen {
                    old = match file {
                        None => Open::default(),
                        Some((path, text)) => {
                            let links = &world.snapshot.as_ref().ok_or(STILL_READING)?.group_links;
                            if let Some(draft) = current.draft.as_ref().filter(|d| d.id == id) {
                                Encounter::with_doc(draft.doc.version(&path, text, links)?).into()
                            } else {
                                let group = current.groups().find(|g| g.id == id).ok_or(NEWER)?;
                                group.version(&path, text, links)?.into()
                            }
                        }
                    };
                }
            }
            if world.open.id() != Some(owner) {
                let to = Destination::FromSession(old.from_session);
                world.visit(owner, to, None)?;
            }
            if owner != id {
                world.read_owned_groups();
            }
            if world.open.id() != Some(owner) {
                return Err("Open the original note first.".into());
            }
            world.exchange_note(id, &mut old, &order)
        });
        Ok(())
    }

    fn exchange_note(&mut self, id: Uuid, held: &mut Open, order: &[Uuid]) -> Result<(), String> {
        self.open.swap_note(id, held, order)?;
        self.exchange_reader_steps(held);
        Ok(())
    }

    fn observe_held(&self, held: &mut Open) -> Result<(), String> {
        let root = &self.active.as_ref().ok_or(STILL_READING)?.path;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let files = disk::Files::new(root, snapshot)?;
        if let Some(draft) = &mut held.draft {
            draft.restore_draft(&files)?;
        }
        for group in held.all_groups_mut() {
            group.restore_draft(&files)?;
        }
        Ok(())
    }

    /// Discard the open editor and read its file again. Undo brings back all of it.
    pub fn discard(&mut self) {
        self.close_creature();
        let Some(object) = self.open.object() else {
            return;
        };
        let name = self.editor_label(&self.open).expect("discarded editor");
        let id = self.open.id().expect("discarded editor");
        let fresh = match self.fresh(&self.open, id) {
            Ok(fresh) => fresh,
            Err(error) => {
                self.fail(error);
                return;
            }
        };
        let disk = DiskChoice::of(&self.open, id, fresh.as_ref());
        let gone = self.open.file(id).is_some_and(|(gone, _)| gone);
        let mut held = self.take_editor(fresh);
        let cards: Vec<_> = held
            .draft
            .iter()
            .flat_map(|d| d.groups.iter().chain(&d.deleted))
            .map(|g| DiskChoice {
                id: g.id,
                path: g.path.clone(),
                seen: g
                    .disk
                    .change
                    .as_ref()
                    .map_or(g.baseline.as_ref(), |change| change.text.as_ref())
                    .map(|text| Print::of(text.as_bytes())),
            })
            .collect();
        let mut same = held.unchanged_editor();
        let (words, undo) = save::discarded(&name, gone);
        let ids = self.creature_ids(held.roster_rows(None));
        self.acts.end(&object);
        self.roster_swap(object, words, undo, ids, move |world, restoring| {
            world.read_now()?;
            if restoring {
                if world.has_draft(id) || held.owned_edits().any(|group| world.has_draft(group)) {
                    return Err(NEWER.into());
                }
                world.observe_held(&mut held)?;
                world.restore_editor(&mut held)?;
                same = world.open.unchanged_editor();
            } else {
                let current = world.editor(id).filter(|open| same(open)).ok_or(NEWER)?;
                disk.check(world)?;
                for card in &cards {
                    card.check(world)?;
                }
                let fresh = world.fresh(current, id)?;
                if world.open.id() != Some(id) {
                    world.visit(id, Destination::Page, None)?;
                }
                held = world.take_editor(fresh);
            }
            Ok(())
        });
    }

    fn restore_editor(&mut self, held: &mut Open) -> Result<(), String> {
        let id = held.id().expect("discarded editor");
        // A whole editor cannot replace a later Undo, even after Back.
        if self
            .editor_with_history(id)
            .and_then(|open| self.last_row_step(open))
            .is_some()
        {
            return Err(NEWER.into());
        }
        // A group can have become a card since Back. Keep the live opening
        // for a notes-only restore. Never replace two sets of row edits.
        if let Some(owner) = self.card_owner(id) {
            if self.last_row_step(held).is_some() {
                return Err(NEWER.into());
            }
            let group = held.group.as_mut().ok_or(NEWER)?;
            self.with_editor(owner, |page| {
                if !group.resume_card(page.group(id)?) {
                    return None;
                }
                page.open.row_acts.move_owner(group.key, &mut held.row_acts);
                Some(())
            })
            .flatten()
            .ok_or(NEWER)?;
        }
        self.clean_history.remove(&id);
        let opens = self.open.id() != Some(id);
        let retry = self.open.retry.take_if(|line| line.encounter == id);
        self.show(std::mem::take(held));
        self.exchange_reader_steps(held);
        self.open.retry = retry;
        if opens {
            self.resume_open();
        }
        Ok(())
    }

    fn take_editor(&mut self, fresh: Option<Open>) -> Open {
        let mut held = std::mem::take(&mut self.open);
        self.exchange_reader_steps(&mut held);
        held.release_clean_groups(&mut self.rolls);
        self.drafts.forget_title(&held);
        self.open.from_session = held.from_session;
        // A return to the plan belongs only to the current visit.
        if let Some(mut fresh) = fresh {
            fresh.retry = held.retry.take();
            self.open = fresh;
        } else {
            held.retry = None;
        }
        self.open.focus = held.focus.take();
        held
    }

    /// The editor as its file has it now, also after a move of the file. `None` without a file.
    fn fresh(&self, open: &Open, id: Uuid) -> Result<Option<Open>, String> {
        let file = open.file(id).ok_or("Open the original note first.")?;
        let active = self.active.as_ref().ok_or("Open a campaign first.")?;
        let (false, Some(path)) = file else {
            return Ok(None);
        };
        let read = |path: &str| {
            let again: Open = if open.group.is_some() || open.id() != Some(id) {
                Doc::open_group(&active.path, path, self.snapshot.as_ref())?.into()
            } else {
                Encounter::open(&active.path, path)?.into()
            };
            let mine = again.id() == Some(id);
            mine.then_some(again)
                .ok_or_else(|| format!("{path} holds another note now."))
        };
        let moved = || self.snapshot.as_ref()?.own_file(id);
        let again = read(path).or_else(|why| moved().map_or(Err(why), |(path, _)| read(path)));
        again.map(|again| {
            Some(Open {
                from_session: open.from_session,
                ..again
            })
        })
    }

    /// A change of a draft ends the Undo of its last discard.
    pub(super) fn end_discards(&mut self) {
        let notes = self.open.dirty_notes().map(|id| format!("reload:{id}"));
        let open = self.open.object().filter(|_| self.open.dirty(None));
        let creature = self.open.creature.as_ref().filter(|form| form.dirty());
        let creature = creature.map(CreatureDraft::object);
        for object in notes.chain(open).chain(creature) {
            // After Undo the restored draft is dirty by design. Only a
            // still-applied discard can be superseded by a new edit.
            let applied = self
                .acts
                .newest_first()
                .find(|act| act.object == object)
                .map(|act| act.id);
            if let Some(id) = applied {
                self.acts.forget(id);
            }
        }
    }

    /// Take back the drafts of the last session once, then keep the open ones.
    pub fn recover(&mut self, drafts: &mut Drafts) {
        self.trim_history();
        let (Some(active), Some(snapshot)) = (&self.active, &self.snapshot) else {
            return;
        };
        if Some(active.id) != drafts.campaign() {
            return;
        }
        let (waiting, rolls) = drafts.claim::<Rolls>(&self.draft_editor, Kind::ENCOUNTER_ROLLS);
        self.rolls.extend(rolls.into_iter().flatten());
        type Kept = Backup<Open, BTreeMap<Uuid, Open>>;
        let (handle, kept) = drafts.claim::<Kept>(&self.draft_editor, Kind::ENCOUNTERS);
        if let Some(mut kept) = kept {
            if self.open.kept() || !self.waiting.is_empty() {
                return;
            }
            let files = disk::Files::new(&active.path, snapshot).ok();
            for open in std::iter::once(&mut kept.active).chain(kept.waiting.values_mut()) {
                if let Some(draft) = &mut open.draft {
                    // Only a file deletion waits for Save. A new group that the DM
                    // removed was already gone. Cancel the pending file deletions.
                    draft.groups.extend(
                        draft
                            .deleted
                            .drain(..)
                            .filter(|group| group.baseline.is_some()),
                    );
                    draft.order_groups();
                    draft.doc.resume(snapshot);
                }
                open.release_clean_groups(&mut self.rolls);
                open.all_groups_mut()
                    .for_each(|group| group.resume(snapshot));
                let creature = open.creature.take().filter(CreatureDraft::dirty);
                open.creature = creature.and_then(|form| form.resume(snapshot));
                if let Some(files) = &files {
                    open.follow(snapshot, files);
                }
            }
            kept.waiting.retain(|_, open| open.kept());
            for (id, open) in kept.waiting {
                self.park(id, open);
            }
            self.show(kept.active);
            self.open.focus = Some(EditorFocus::Recovered);
        }
        let rolled = self
            .all_typed()
            .any(|typed| typed.keys().any(|name| is_roll(name)));
        let active = self.open.kept() || rolled;
        if rolled {
            self.keep_rolls(None);
        }
        waiting.changes(drafts, !self.rolls.is_empty(), || &self.rolls);
        let empty = Open::default();
        handle.changes(drafts, active || !self.waiting.is_empty(), || Backup {
            active: if active { &self.open } else { &empty },
            waiting: &self.waiting,
        });
        if rolled {
            self.take_rolls();
        }
    }
}
