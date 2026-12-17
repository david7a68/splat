//! The editor as the DM left it. Keep the original file bytes with the fields, so the
//! ordinary Save still checks the same baseline. Undo, focus, caches and confirmations
//! belong to the old window.
use super::*;
use design::save_row::DraftOrigin;
use serde::{Deserializer, Serializer};
use splat_content::recovery::Drafts;

#[derive(Serialize, Deserialize)]
#[serde(remote = "DraftOrigin")]
pub(super) enum Origin {
    New,
    Saved,
}

pub(super) fn words<S: Serializer>(text: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(text)
}

pub(super) fn note<'de, D: Deserializer<'de>>(de: D) -> Result<NoteBody, D::Error> {
    String::deserialize(de).map(|words| NoteBody::new(&words))
}

pub(super) fn document<'de, D: Deserializer<'de>>(de: D) -> Result<TextDraft, D::Error> {
    String::deserialize(de).map(TextDraft::new)
}

pub(super) fn saved<'de, D: Deserializer<'de>>(de: D) -> Result<Revised<String>, D::Error> {
    String::deserialize(de).map(Revised::new)
}

#[derive(Serialize, Deserialize)]
struct Editor<E, G, C> {
    encounter: Option<E>,
    group: Option<G>,
    creature: Option<C>,
    from_session: Option<Uuid>,
    plan_on_save: bool,
    group_in_plan: bool,
    expanded: Option<String>,
    #[serde(default)]
    roster_numbers: BTreeMap<String, RejectedNumbers>,
}

/// A crash can come between the file write and retiring the draft. Check the actual
/// words by identity, even for a first Save that chose a new path.
pub(super) fn file(snapshot: &Snapshot, id: Uuid) -> Option<(&str, String)> {
    let catalogue = &snapshot.catalogue;
    let indexed = catalogue.entries.get(&id)?;
    if !indexed.private {
        return None;
    }
    Some((&indexed.entry.path, catalogue.text_of(id)?))
}

impl Draft {
    pub(super) fn resume(&mut self, snapshot: &Snapshot) {
        if let Some((path, text)) = file(snapshot, self.id)
            && self.baseline.as_ref() != Some(&text)
        {
            if self.write_text(snapshot).as_ref() == Ok(&text) {
                self.path = path.into();
                self.saved_text(text);
            } else if self.baseline.is_none() {
                // A note now has this draft's identity. Save must compare it before writing.
                self.path = path.into();
                self.baseline = Some(self.source.clone());
                self.origin = DraftOrigin::Saved;
            }
        }
        if let Ok(entry) = Entry::parse(&self.path, &self.source) {
            self.flags = entry.flags.clone();
        }
        for group in &mut self.groups {
            group.resume(snapshot);
        }
    }
}

impl CreatureEditor {
    fn resume(&mut self, snapshot: &Snapshot, active: &Campaign) -> bool {
        if let Some(copy) = &mut self.copy {
            // Make it yours always copies into this campaign, even if its folder moved.
            copy.plan.root.clone_from(&active.path);
        }
        let Some((path, text)) =
            crate::content_workspace::note_id(&self.baseline).and_then(|id| file(snapshot, id))
        else {
            return true;
        };
        if self.text().as_ref() == Ok(&text) {
            return false;
        }
        if self.origin == DraftOrigin::New {
            self.path = path.into();
            self.origin = DraftOrigin::Saved;
            self.copy = None;
        }
        true
    }
}

impl Encounters {
    pub fn editor_key(&self) -> Option<Uuid> {
        self.group_draft
            .as_ref()
            .map(GroupDraft::results_key)
            .or_else(|| self.draft.as_ref().map(|d| d.results_key.id()))
    }

    pub fn has_staged(&self) -> bool {
        self.staged_choice().is_some()
    }

    pub(super) fn staged_choice(&self) -> Option<model::PendingChoice> {
        let (owner, choice) = self.staged?;
        (Some(owner) == self.editor_key()).then_some(choice)
    }

    /// Staged choices (for example a loot roll) also need their otherwise clean parent.
    /// A page held open on a different campaign never contributes to this one's drafts.
    pub fn recover(
        &mut self,
        drafts: &mut Drafts,
        staged: impl FnOnce(&Self, &mut Drafts) -> model::DraftChoices,
    ) {
        let (Some(active), Some(snapshot)) = (&self.active, &self.snapshot) else {
            return;
        };
        if Some(active.id) != drafts.campaign() {
            return;
        }
        let (draft, draft_work) = drafts.claim::<Editor<Draft, GroupDraft, CreatureEditor>>(
            &self.draft_editor,
            splat_content::recovery::Kind::ENCOUNTERS,
        );
        if let Some(mut editor) = draft_work {
            if self.draft_dirty() {
                return;
            }
            if let Some(draft) = &mut editor.encounter {
                draft.resume(snapshot);
                for slot in &mut draft.setup.roster {
                    if let Some(rejected) = editor.roster_numbers.remove(&slot.key) {
                        slot.rejected = rejected;
                    }
                }
            }
            if let Some(group) = &mut editor.group {
                group.resume(snapshot);
            }
            self.draft = editor.encounter;
            self.group_draft = editor.group;
            self.from_session = editor.from_session;
            self.plan_on_save = editor.plan_on_save;
            self.group_in_plan = editor.group_in_plan;
            self.expanded = editor.expanded;
            if let Some(mut creature) = editor.creature
                && creature.resume(snapshot, active)
            {
                // An older draft kept only a row number. Recover its encounter
                // for Undo, but leave the copy destination for the DM to choose.
                if let Some(copy) = &mut creature.copy
                    && copy.encounter.is_none()
                {
                    copy.encounter = self.draft.as_ref().map(|draft| draft.id);
                }
                self.open_creature_form(creature);
            }
        }
        let pending = staged(self, drafts);
        self.staged = match pending {
            model::DraftChoices::Editing(choice) => self.editor_key().map(|key| (key, choice)),
            model::DraftChoices::None | model::DraftChoices::Preview => None,
        };
        let keep = self.draft_dirty() || pending != model::DraftChoices::None;
        draft.changes(drafts, keep, || Editor {
            encounter: self.draft.as_ref(),
            group: self.group_draft.as_ref(),
            creature: self.creature.as_ref().filter(|c| c.dirty()),
            from_session: self.from_session,
            plan_on_save: self.plan_on_save,
            group_in_plan: self.group_in_plan,
            expanded: self.expanded.clone(),
            roster_numbers: self
                .draft
                .iter()
                .flat_map(|draft| &draft.setup.roster)
                .filter(|slot| !slot.rejected.is_empty())
                .map(|slot| (slot.key.clone(), slot.rejected.clone()))
                .collect(),
        });
    }
}
