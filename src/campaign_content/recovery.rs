//! Local drafts for the three independent parts of Campaign → Packages. A background review
//! can belong to the open campaign before the page has loaded that campaign, or vice versa.
use super::{CampaignContent, CampaignDocument, PackageSelection, Repair, Selection, note_path};
use splat_content::recovery::Drafts;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

use splat_content::recovery::Kind;

pub(super) const CHANGED: &str = "Package selections changed on disk. Review your selections, then discard them to see the file.";

type Choices = (
    Vec<PackageSelection>,
    Vec<PackageSelection>,
    BTreeMap<Uuid, Selection>,
);
type Repairs = BTreeMap<String, (String, String)>;

/// A package can contain a hundred thousand individual choices. Any mutation, including
/// Save or Undo, invalidates the checkpoint. Polls in between skip the whole list.
pub(super) struct Document {
    value: CampaignDocument,
    checkpointed: bool,
    changed: std::cell::Cell<Option<bool>>,
    pub(super) recount: bool,
}

impl Document {
    pub(super) fn new(value: CampaignDocument) -> Self {
        Self {
            value,
            checkpointed: false,
            changed: std::cell::Cell::new(None),
            recount: true,
        }
    }

    /// Compare large explicit selections once per edit. Every mutation, including Save,
    /// goes through DerefMut and invalidates this answer.
    pub(super) fn changed(&self, saved: &[PackageSelection]) -> bool {
        if let Some(changed) = self.changed.get() {
            return changed;
        }
        let changed = self.value.selections != saved;
        self.changed.set(Some(changed));
        changed
    }

    #[cfg(test)]
    pub(super) fn into_inner(self) -> CampaignDocument {
        self.value
    }
}

impl std::ops::Deref for Document {
    type Target = CampaignDocument;
    fn deref(&self) -> &CampaignDocument {
        &self.value
    }
}

impl std::ops::DerefMut for Document {
    fn deref_mut(&mut self) -> &mut CampaignDocument {
        self.checkpointed = false;
        self.changed.set(None);
        self.recount = true;
        &mut self.value
    }
}

impl CampaignContent {
    pub fn recover(&mut self, drafts: &mut Drafts) {
        let Some(id) = drafts.campaign() else { return };
        if self.reconcile.campaign.is_none_or(|owner| owner == id) {
            let (review, review_work) =
                drafts.claim::<BTreeSet<String>>(&self.draft_editor, Kind::PACKAGE_REVIEW);
            if let Some(declined) = review_work {
                self.set_check_owner(Some(id));
                self.reconcile.declined = declined;
                if let super::LastCheck::Changes(changes) = &mut self.reconcile.latest {
                    changes.rows = None;
                }
            }
            let declined = &self.reconcile.declined;
            review.changes(drafts, !declined.is_empty(), || declined);
        }

        let Some(active) = self.active.as_ref().filter(|c| c.id == id) else {
            return;
        };
        if self.loading() && self.snapshot.is_none() && self.repairs.is_empty() {
            // Only Save, Discard or an explicit Reload can replace a dirty page.
            // A first load leaves the unopened drafts alone.
            for kind in [Kind::PACKAGE_CHOICES, Kind::PACKAGE_REPAIRS] {
                if let Some(claim) = drafts.open(&self.draft_editor, kind) {
                    claim.resolved(drafts);
                }
            }
            return;
        }
        if let Some(snapshot) = &mut self.snapshot {
            let (selection, selection_work) =
                drafts.claim::<Choices>(&self.draft_editor, Kind::PACKAGE_CHOICES);
            if let Some((before, choices, disabled)) = selection_work {
                snapshot.conflicting_choices = (before != self.saved_selections
                    && choices != self.saved_selections)
                    .then_some(before);
                snapshot.document.selections = choices;
                self.disabled_selections = disabled;
            }
            if snapshot.document.checkpointed {
                selection.unchanged(drafts);
            } else {
                let selected = &snapshot.document.selections;
                let before = snapshot
                    .conflicting_choices
                    .as_ref()
                    .unwrap_or(&self.saved_selections);
                selection.changes(drafts, *selected != self.saved_selections, || {
                    (before, selected, &self.disabled_selections)
                });
                snapshot.document.checkpointed = true;
            }
        }

        let (editing, editing_work) =
            drafts.claim::<Repairs>(&self.draft_editor, Kind::PACKAGE_REPAIRS);
        if let Some(mut recovered) = editing_work {
            for repair in &mut self.repairs {
                if let Some((before, words)) = recovered.remove(&repair.path)
                    && repair.baseline.as_str() != words
                {
                    // Save compares against what the DM edited, even if another editor
                    // changed the file while Splat was closed.
                    repair.baseline = crate::design::memo::Revised::new(before);
                    repair.draft.replace(words);
                    repair.check(active);
                }
            }
            // An external repair or a move can take a file out of the list of broken notes.
            // Keep the old draft available for copying. A successful Save just before a
            // crash needs no recovery, even if the checkpoint still has it.
            for (path, (before, words)) in recovered {
                if note_path(&active.path, &path)
                    .ok()
                    .and_then(|file| std::fs::read_to_string(file).ok())
                    .is_some_and(|text| text.replace("\r\n", "\n") == words)
                {
                    continue;
                }
                let mut repair = Repair::new(path, before, active);
                repair.draft.replace(words);
                repair.check(active);
                self.repairs.push(repair);
            }
        }
        let repairs: BTreeMap<_, _> = self
            .repairs
            .iter()
            .filter(|r| r.dirty())
            .map(|r| (&r.path, (r.baseline.as_str(), r.draft.as_str())))
            .collect();
        editing.changes(drafts, !repairs.is_empty(), || repairs);
    }
}
