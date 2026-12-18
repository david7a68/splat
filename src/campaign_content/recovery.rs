//! Local drafts for the three independent parts of Campaign → Packages. A background review
//! can belong to the open campaign before the page has loaded that campaign, or vice versa.
use super::{CampaignContent, CampaignDocument, PackageSelection, Repair, Selection, note_path};
use crate::content_workspace::{Catalogue, WorkingChoices};
use splat_content::recovery::Drafts;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

use splat_content::recovery::Kind;

pub(super) const CHANGED: &str = "Package selections changed on disk. Review your selections, then discard them to see the file.";

type Choices = (
    Vec<PackageSelection>,
    Vec<PackageSelection>,
    BTreeMap<Uuid, Selection>,
);
type Repairs = BTreeMap<String, (String, String)>;

/// The file holds the saved baseline. Bulk operations replace the working
/// list. An entry tick only changes the sparse overlay.
pub(super) struct Document {
    file: CampaignDocument,
    pub(super) choices: WorkingChoices,
    checkpointed: bool,
    bulk_changed: bool,
    pub(super) recount: bool,
}

impl Document {
    pub(super) fn new(file: CampaignDocument, catalogue: &Catalogue) -> Self {
        let choices = WorkingChoices::new(file.selections.clone(), catalogue);
        Self {
            file,
            choices,
            checkpointed: false,
            bulk_changed: false,
            recount: true,
        }
    }

    pub(super) fn changed(&self) -> bool {
        self.bulk_changed || self.choices.edited()
    }

    pub(super) fn ordered(&self) -> Vec<PackageSelection> {
        self.choices.ordered()
    }

    pub(super) fn replace(&mut self, catalogue: &Catalogue, choices: Vec<PackageSelection>) {
        self.bulk_changed = choices != self.file.selections;
        self.choices = WorkingChoices::new(choices, catalogue);
        self.checkpointed = false;
        self.recount = true;
    }

    pub(super) fn tick(&mut self, module: Uuid, name: &str, id: Uuid, checked: bool) {
        self.choices.tick(module, name, id, checked);
        self.checkpointed = false;
    }

    pub(super) fn save(
        &mut self,
        catalogue: &Catalogue,
        choices: Vec<PackageSelection>,
    ) -> Result<(), String> {
        let before = std::mem::replace(&mut self.file.selections, choices);
        if let Err(error) = self.file.save() {
            self.file.selections = before;
            return Err(error);
        }
        self.replace(catalogue, self.file.selections.clone());
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn into_inner(mut self) -> CampaignDocument {
        self.file.selections = self.ordered();
        self.file
    }
}

impl std::ops::Deref for Document {
    type Target = CampaignDocument;
    fn deref(&self) -> &CampaignDocument {
        &self.file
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
            if review.can_write(drafts) {
                if review.is_open(drafts) && self.review_checkpoint == *declined {
                    review.unchanged(drafts);
                } else {
                    review.changes(drafts, !declined.is_empty(), || declined);
                    self.review_checkpoint.clone_from(declined);
                }
            }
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
                snapshot.conflicting_choices = (before != *self.saved_selections
                    && choices != *self.saved_selections)
                    .then(|| Arc::new(before));
                snapshot.document.replace(&snapshot.catalogue, choices);
                self.disabled_selections = Arc::new(disabled);
            }
            if selection.can_write(drafts) {
                if snapshot.document.checkpointed && selection.is_open(drafts) {
                    selection.unchanged(drafts);
                } else if snapshot.document.changed() {
                    let choices = snapshot.document.choices.clone();
                    let before = snapshot
                        .conflicting_choices
                        .as_ref()
                        .unwrap_or(&self.saved_selections)
                        .clone();
                    let disabled = self.disabled_selections.clone();
                    selection.defer(drafts, move || {
                        (before.clone(), choices.ordered(), disabled.clone())
                    });
                } else {
                    selection.resolved(drafts);
                }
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
                    .is_some_and(|text| splat_content::normalise_line_endings(&text) == words)
                {
                    continue;
                }
                let mut repair = Repair::new(path, before, active);
                repair.draft.replace(words);
                repair.check(active);
                self.repairs.push(repair);
            }
        }
        if !editing.can_write(drafts) {
            return;
        }
        let dirty = || self.repairs.iter().filter(|repair| repair.dirty());
        let keys = || dirty().map(|repair| repair.draft.key());
        if editing.is_open(drafts) && keys().eq(self.repair_checkpoint.iter().copied()) {
            editing.unchanged(drafts);
        } else {
            self.repair_checkpoint = keys().collect();
            editing.changes(drafts, !self.repair_checkpoint.is_empty(), || {
                dirty()
                    .map(|r| (&r.path, (r.baseline.as_str(), r.draft.as_str())))
                    .collect::<BTreeMap<_, _>>()
            });
        }
    }
}
