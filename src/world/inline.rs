//! A reader's open property editors. Each draft owns the original value used to
//! detect an outside edit. Only a new keystroke can arm its save after recovery.
use super::*;
use crate::{lookup::Changed, note_draft::SaveDeadline};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct InlineDraft {
    pub(super) field: InlineField,
    #[serde(skip, default = "crate::note_draft::next_revision")]
    pub(super) revision: u64,
    pub(super) start: String,
    pub(super) was_unread: bool,
    pub(super) words: String,
    pub(super) name: String,
    #[serde(skip)]
    save: Save,
    /// The list editor can still show an unfinished separator after a save.
    /// Compare the display to its own spelling and the disk to `start`.
    #[serde(skip)]
    saved_spelling: Option<String>,
}

#[derive(Clone, Default)]
enum Save {
    /// Clean, waiting for a choice, or just restored. None starts a write.
    #[default]
    Idle,
    Waiting(SaveDeadline<Instant>),
    Failed(String),
}

impl Save {
    fn deadline(&self) -> Option<SaveDeadline<Instant>> {
        match self {
            Self::Waiting(deadline) => Some(*deadline),
            _ => None,
        }
    }
}

impl InlineDraft {
    pub(super) fn dirty(&self) -> bool {
        self.words.trim() != self.saved_spelling.as_deref().unwrap_or(&self.start).trim()
    }
}

/// Only the visible note can have clean editors. Each list is bounded by
/// InlineField::ALL. The timer only consults the earliest pending edit.
#[derive(Default)]
pub(super) struct Fields {
    pub(super) drafts: BTreeMap<Uuid, Vec<InlineDraft>>,
    due: BTreeSet<(Instant, Uuid, InlineField)>,
    focus: Option<InlineField>,
}

impl Fields {
    pub(super) fn get(&self, id: Uuid, key: InlineField) -> Option<&InlineDraft> {
        self.drafts.get(&id)?.iter().find(|d| d.field == key)
    }

    pub(super) fn insert(&mut self, id: Uuid, draft: InlineDraft) {
        if self.get(id, draft.field).is_none() {
            self.drafts.entry(id).or_default().push(draft);
        }
    }

    pub(super) fn open(&mut self, item: &Item, field: InlineField) {
        let start = field.read(&item.entry);
        self.insert(
            item.entry.id,
            InlineDraft {
                field,
                revision: crate::note_draft::next_revision(),
                words: start.clone(),
                start,
                was_unread: field.unread(&item.entry).is_some(),
                name: item.entry.name.clone(),
                save: Save::Idle,
                saved_spelling: None,
            },
        );
        self.focus = Some(field);
    }

    pub(super) fn restore(&mut self, id: Uuid, draft: InlineDraft) {
        self.focus = Some(draft.field);
        self.insert(id, draft);
    }

    /// Install and cancel a timer together with the draft state. A draft
    /// waiting on a failed write cannot also have a live timer.
    fn transition(&mut self, id: Uuid, field: InlineField, next: Save) {
        if let Some(draft) = self
            .drafts
            .get_mut(&id)
            .and_then(|drafts| drafts.iter_mut().find(|d| d.field == field))
        {
            if let Some(deadline) = draft.save.deadline() {
                self.due.remove(&(deadline.due, id, field));
            }
            if let Some(deadline) = next.deadline() {
                self.due.insert((deadline.due, id, field));
            }
            draft.save = next;
        }
    }

    pub(super) fn failed(&mut self, id: Uuid, field: InlineField, reason: String) {
        self.transition(id, field, Save::Failed(reason));
    }

    fn pop_due(&mut self, now: Instant) -> Option<(Uuid, InlineField)> {
        while self.due.first().is_some_and(|(at, _, _)| *at <= now) {
            let (at, id, field) = self.due.pop_first()?;
            if let Some(draft) = self
                .drafts
                .get_mut(&id)
                .and_then(|drafts| drafts.iter_mut().find(|d| d.field == field))
                && draft
                    .save
                    .deadline()
                    .is_some_and(|pending| pending.due == at)
            {
                draft.save = Save::Idle;
                return Some((id, field));
            }
        }
        None
    }

    /// Close, cancel, and discard all advance through the same set of open
    /// fields. Keep a draft the DM has already started when it gets focus.
    fn advance(&mut self, id: Uuid, after: InlineField) {
        let Some(fields) = self.drafts.get(&id) else {
            return;
        };
        self.focus = fields
            .iter()
            .map(|draft| draft.field)
            .min_by_key(|&field| (field <= after, field));
    }

    fn take(&mut self, id: Uuid, field: InlineField) -> Option<InlineDraft> {
        self.transition(id, field, Save::Idle);
        let drafts = self.drafts.get_mut(&id)?;
        let at = drafts.iter().position(|draft| draft.field == field)?;
        let draft = drafts.remove(at);
        if drafts.is_empty() {
            self.drafts.remove(&id);
        }
        Some(draft)
    }

    pub(super) fn leave(&mut self, id: Option<Uuid>) {
        self.focus = None;
        if let Some(id) = id
            && let Some(fields) = self.drafts.get_mut(&id)
        {
            fields.retain(InlineDraft::dirty);
            if fields.is_empty() {
                self.drafts.remove(&id);
            }
        }
    }

    pub(super) fn gone(&mut self, id: Uuid) -> Vec<InlineDraft> {
        let drafts = self.drafts.remove(&id).unwrap_or_default();
        for draft in &drafts {
            if let Some(deadline) = draft.save.deadline() {
                self.due.remove(&(deadline.due, id, draft.field));
            }
        }
        drafts
    }

    pub(super) fn unsaved(&self) -> impl Iterator<Item = (Uuid, &InlineDraft)> {
        self.drafts.iter().flat_map(|(&id, fields)| {
            fields
                .iter()
                .filter(|draft| draft.dirty())
                .map(move |draft| (id, draft))
        })
    }

    fn edit(&mut self, id: Uuid, key: InlineField, words: &str, now: Instant) -> bool {
        let Some(draft) = self
            .drafts
            .get_mut(&id)
            .and_then(|fields| fields.iter_mut().find(|d| d.field == key))
        else {
            return false;
        };
        if draft.words == words {
            return false;
        }
        words.clone_into(&mut draft.words);
        draft.revision = crate::note_draft::next_revision();
        let dirty = draft.dirty();
        let save = if dirty && key.autosaves() {
            Save::Waiting(SaveDeadline::edited(draft.save.deadline(), now))
        } else {
            Save::Idle
        };
        self.transition(id, key, save);
        dirty
    }
}

impl InlineField {
    fn autosaves(self) -> bool {
        !matches!(self, Self::Visibility | Self::Relationships)
    }
}

impl Reader {
    pub(super) fn resume_inline(&mut self, entry: &Entry) {
        // A crash can leave a checkpoint behind a successful save. Restoring
        // the matching value would create a spurious, permanently dirty field.
        if let Some(drafts) = self.held.fields.write().inline.drafts.get_mut(&entry.id) {
            drafts.retain(|draft| {
                !matches!(draft.save, Save::Idle)
                    || draft.field.unread(entry).is_some()
                    || draft.words.trim() != draft.field.read(entry).trim()
            });
        }
    }

    pub fn has_open_fields(&self) -> bool {
        let inputs = self.held.fields.read();
        self.showing
            .and_then(|id| inputs.inline.drafts.get(&id))
            .is_some_and(|fields| !fields.is_empty())
    }

    /// Keep the normal field order even if the DM opened them in another order.
    pub fn open_fields(&self) -> impl Iterator<Item = InlineField> + '_ {
        InlineField::ALL
            .iter()
            .copied()
            .filter(|&field| self.field_open(field))
    }

    fn current_field(&self, field: InlineField) -> Option<std::cell::Ref<'_, InlineDraft>> {
        let id = self.showing?;
        std::cell::Ref::filter_map(self.held.fields.read(), |inputs| {
            inputs.inline.get(id, field)
        })
        .ok()
    }

    pub fn field_open(&self, field: InlineField) -> bool {
        self.current_field(field).is_some()
    }

    pub fn field_words(&self, field: InlineField) -> Option<String> {
        Some(self.current_field(field)?.words.clone())
    }

    pub fn field_unsaved(&self, field: InlineField) -> bool {
        self.current_field(field).is_some_and(|draft| draft.dirty())
    }

    pub fn field_error(&self, field: InlineField) -> Option<String> {
        let draft = self.current_field(field)?;
        draft.field.value(&draft.words).err()
    }

    pub fn field_failure(&self, field: InlineField) -> Option<String> {
        match &self.current_field(field)?.save {
            Save::Failed(reason) => Some(reason.clone()),
            _ => None,
        }
    }

    pub fn take_inline_select(&mut self, field: InlineField) -> bool {
        self.held
            .fields
            .write()
            .inline
            .focus
            .take_if(|key| *key == field)
            .is_some()
    }

    pub fn edit_text_fields(&mut self, item: &Item, index: &ContentIndex) {
        if self.showing != Some(item.entry.id) || !edit::editable(item, index) {
            return;
        }
        let mut first = None;
        for row in self.value_rows(item, index) {
            if let Some(key) = InlineField::of_key(row.key)
                && key.autosaves()
                && row.blocked.is_none()
            {
                first.get_or_insert(key);
                self.press_change(row.key, item);
            }
        }
        self.held.fields.write().inline.focus = first;
    }

    pub fn set_field_text(&mut self, campaign: Uuid, field: InlineField, words: &str) {
        if let Some(id) = self.showing
            && self
                .held
                .fields
                .write()
                .inline
                .edit(id, field, words, Instant::now())
        {
            self.end(Slot::Discarded(campaign, id));
            self.end_field_reload(id);
        }
    }

    pub fn discard_inline(&mut self, campaign: Uuid, id: Uuid, field: InlineField, expected: &str) {
        if self.showing == Some(id)
            && self.field_words(field).as_deref() == Some(expected)
            && self.field_unsaved(field)
        {
            let Some(draft) = self.held.fields.write().inline.take(id, field) else {
                return;
            };
            self.held
                .results
                .record(ReaderResult::InlineDiscarded((campaign, id), draft));
            self.held.fields.write().inline.advance(id, field);
        }
    }

    pub fn close_field(&mut self, id: Uuid, field: InlineField) {
        if self.showing == Some(id)
            && !self.field_unsaved(field)
            && self.held.fields.write().inline.take(id, field).is_some()
        {
            self.held.fields.write().inline.advance(id, field);
        }
    }

    /// Enter closes this editor and moves to the next open row, if any.
    pub fn accept_field(
        &mut self,
        key: InlineField,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<Nav> {
        if self.field_unsaved(key) {
            self.save_field(key, item, index, campaign)
        } else {
            self.close_field(item.entry.id, key);
            None
        }
    }

    pub fn save_field(
        &mut self,
        field: InlineField,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<Nav> {
        if self.showing != Some(item.entry.id) {
            return None;
        }
        let nav = self.commit_field(field, item, index, campaign, false)?;
        if !self.editing(item.entry.id, campaign) {
            self.held
                .fields
                .write()
                .inline
                .advance(item.entry.id, field);
        }
        Some(nav)
    }

    fn commit_field(
        &mut self,
        field: InlineField,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
        timer: bool,
    ) -> Option<Nav> {
        let id = item.entry.id;
        if !edit::editable(item, index) || self.editing(id, campaign) {
            return None;
        }
        let value = {
            let inputs = self.held.fields.read();
            let draft = inputs.inline.get(id, field).filter(|d| d.dirty())?;
            field.value(&draft.words).ok()?
        };
        let saved = field.words(Some(&value));
        let go = self.change(campaign, item, index, field.key(), value)?;
        self.end(recovery(Recovery::Inline(field), campaign.id, id));
        let mut draft = self.held.fields.write().inline.take(id, field)?;
        // A conflict transferred these words into the guarded review form. A
        // normal timer write leaves the active text box and its caret alone.
        if timer && self.showing == Some(id) && !self.held.fields.read().forms.contains_key(&id) {
            draft.saved_spelling = (draft.words != saved).then(|| draft.words.clone());
            draft.start = saved;
            draft.was_unread = false;
            self.held.fields.write().inline.insert(id, draft);
        }
        self.settle(go)
    }

    pub fn next_field_save(&self) -> Option<Instant> {
        self.held
            .fields
            .read()
            .inline
            .due
            .first()
            .map(|(at, _, _)| *at)
    }

    /// Save even after navigation. Never switch the visible note to the one a
    /// timer saved. A failed attempt waits for another edit or an explicit Save.
    pub fn save_fields_due(
        &mut self,
        now: Instant,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Changed {
        let mut refresh = Changed::Nothing;
        if index.campaign.as_ref().map(|active| active.id) != Some(campaign.id) {
            return refresh;
        }
        let next = |reader: &Self| reader.held.fields.write().inline.pop_due(now);
        while let Some((id, field)) = next(self) {
            // A pause is not an event in play. Keep the local draft until the
            // DM saves the field and its Log line as one action.
            if self.played.is_some() && logged_in_play(field.key()) {
                continue;
            }
            if self.editing(id, campaign) {
                // Only one field can be compared to disk at a time. Other
                // typed fields resume after that decision.
                self.held.fields.write().inline.transition(
                    id,
                    field,
                    Save::Waiting(SaveDeadline::edited(None, now)),
                );
                continue;
            }
            if let Some(position) = index.position(id)
                && self
                    .commit_field(field, &index.items[position], index, campaign, true)
                    .is_some()
            {
                refresh.add(index.changed_note(id));
            }
        }
        refresh
    }
}
