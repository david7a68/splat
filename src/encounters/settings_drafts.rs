//! The run settings drafts (issue #1130): the folders on Link and folder, and the rules on
//! Rules and runs. A draft is only the fields the DM edited, each with the value the file held
//! when the edit began, over the file's values. So a read of the campaign brings in what the DM
//! did not touch, and a field that changed both in the file and in the draft is a conflict that
//! Save waits on. All drafts and their commit answers live in one campaign-owned place
//! (`SettingsDrafts`) for their whole life: a read of the campaign hands nothing over.
use crate::encounter_settings::{CombatFolder, FolderValue, Grouping, Rules};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// One field the DM edited: what the file held when the edit began, and the DM's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Edit<T> {
    original: T,
    value: T,
}

/// One field's draft: the DM's edit, if any, over the file's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Field<T>(Option<Edit<T>>);

impl<T> Default for Field<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Clone + PartialEq> Field<T> {
    /// The DM's value, over the file's value `file`. A value the file holds is no edit.
    pub(super) fn set(&mut self, file: &T, value: T) {
        if value == *file {
            self.0 = None;
        } else {
            self.edit(file, value);
        }
    }

    fn edit(&mut self, file: &T, value: T) {
        match &mut self.0 {
            Some(edit) => edit.value = value,
            None => {
                self.0 = Some(Edit {
                    original: file.clone(),
                    value,
                });
            }
        }
    }
    pub(super) fn shown<'a>(&'a self, file: &'a T) -> &'a T {
        self.0.as_ref().map_or(file, |edit| &edit.value)
    }
    /// The file changed the field since the edit began, to another value than the DM's.
    pub(super) fn conflict(&self, file: &T) -> bool {
        self.0
            .as_ref()
            .is_some_and(|edit| edit.original != *file && edit.value != *file)
    }
    /// A read landed: an edit the file now holds is done. A conflict stays for the DM.
    pub(super) fn read(&mut self, file: &T) {
        if self.0.as_ref().is_some_and(|edit| edit.value == *file) {
            self.0 = None;
        }
    }
    /// The DM keeps their value over the file's: the edit begins again from it.
    pub(super) fn keep_mine(&mut self, file: &T) {
        if let Some(edit) = &mut self.0 {
            edit.original = file.clone();
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// The rules draft: each rule the DM edited, and each house rule note switched, over the
/// file's rules. The lists of rules and notes are the file's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct RulesDraft {
    grouping: Field<Grouping>,
    roster_ties: Field<bool>,
    inspiration: Field<Option<Uuid>>,
    in_play: BTreeMap<Uuid, Field<bool>>,
    weigh_for: Field<Option<crate::difficulty::Stated>>,
    #[serde(default)]
    pub(super) rejected: super::RejectedNumbers,
    /// The pair hidden by the checkbox, until Save or Discard replaces this draft.
    #[serde(default)]
    pub(super) previous_party: Option<crate::difficulty::Stated>,
}

impl RulesDraft {
    /// The rules as the form shows them and its Save writes them: the file's, with the edits.
    pub(super) fn over(&self, file: &Rules) -> Rules {
        let mut rules = file.clone();
        rules.initiative.grouping = *self.grouping.shown(&file.initiative.grouping);
        rules.initiative.roster_ties = *self.roster_ties.shown(&file.initiative.roster_ties);
        rules.inspiration_choice = *self.inspiration.shown(&file.inspiration_choice);
        rules.weigh_for = *self.weigh_for.shown(&file.weigh_for);
        for (id, field) in &self.in_play {
            let on = *field.shown(&file.in_play.contains(id));
            if on && !rules.in_play.contains(id) {
                rules.in_play.push(*id);
            } else if !on {
                rules.in_play.retain(|other| other != id);
            }
        }
        rules
    }
    pub(super) fn set_grouping(&mut self, file: &Rules, grouping: Grouping) {
        self.grouping.set(&file.initiative.grouping, grouping);
    }
    pub(super) fn set_roster_ties(&mut self, file: &Rules, on: bool) {
        self.roster_ties.set(&file.initiative.roster_ties, on);
    }
    pub(super) fn set_inspiration(&mut self, file: &Rules, choice: Option<Uuid>) {
        self.inspiration.set(&file.inspiration_choice, choice);
    }
    pub(super) fn set_weigh_for(
        &mut self,
        file: &Rules,
        stated: Option<crate::difficulty::Stated>,
    ) {
        self.previous_party = if stated.is_none() {
            *self.weigh_for.shown(&file.weigh_for)
        } else {
            None
        };
        // An unfinished edit can start at the saved value. Remember that original
        // pair too, so an outside change cannot silently replace it on a read.
        if stated.is_some() && !self.rejected.is_empty() {
            self.weigh_for.edit(&file.weigh_for, stated);
        } else {
            self.weigh_for.set(&file.weigh_for, stated);
        }
    }
    pub(super) fn review_party(
        &mut self,
        file: &Rules,
        field: super::PartyNumber,
        input: &Result<i64, String>,
    ) {
        let Some(mut party) = *self.weigh_for.shown(&file.weigh_for) else {
            return;
        };
        if let Some(number) = self.rejected.edit(field.label(), input) {
            let value = u64::try_from(number).unwrap_or(1);
            match field {
                super::PartyNumber::Characters => party.count = value,
                super::PartyNumber::Level => party.level = value,
            }
        }
        self.set_weigh_for(file, Some(party));
    }

    pub(super) fn party_incomplete(&self, file: &Rules) -> bool {
        self.weigh_for.shown(&file.weigh_for).is_some() && !self.rejected.is_empty()
    }

    pub(super) fn set_in_play(&mut self, file: &Rules, id: Uuid, on: bool) {
        let field = self.in_play.entry(id).or_default();
        field.set(&file.in_play.contains(&id), on);
        if field.is_empty() {
            self.in_play.remove(&id);
        }
    }
    /// A rule changed both in the file and in the draft.
    pub(super) fn conflict(&self, file: &Rules) -> bool {
        self.grouping.conflict(&file.initiative.grouping)
            || self.roster_ties.conflict(&file.initiative.roster_ties)
            || self.inspiration.conflict(&file.inspiration_choice)
            || self.weigh_for.conflict(&file.weigh_for)
            || self
                .in_play
                .iter()
                .any(|(id, field)| field.conflict(&file.in_play.contains(id)))
    }
    fn read(&mut self, file: &Rules) {
        self.grouping.read(&file.initiative.grouping);
        self.roster_ties.read(&file.initiative.roster_ties);
        self.inspiration.read(&file.inspiration_choice);
        if !self.party_incomplete(file) {
            self.weigh_for.read(&file.weigh_for);
        }
        self.in_play.retain(|id, field| {
            field.read(&file.in_play.contains(id));
            !field.is_empty()
        });
    }
    pub(super) fn keep_mine(&mut self, file: &Rules) {
        self.grouping.keep_mine(&file.initiative.grouping);
        self.roster_ties.keep_mine(&file.initiative.roster_ties);
        self.inspiration.keep_mine(&file.inspiration_choice);
        self.weigh_for.keep_mine(&file.weigh_for);
        for (id, field) in &mut self.in_play {
            field.keep_mine(&file.in_play.contains(id));
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.grouping.is_empty()
            && self.roster_ties.is_empty()
            && self.inspiration.is_empty()
            && self.weigh_for.is_empty()
            && self.in_play.is_empty()
    }
}

/// A folder's edit and its results belong to this field through every reload.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct FolderState {
    pub(super) draft: Field<FolderValue>,
    #[serde(skip)]
    pub(super) result: FolderResult,
}

/// Only the last action on this folder can have a result. Both Saved and
/// Discarded expire when the file no longer holds the value we saw.
#[derive(Clone, Debug, Default)]
pub(super) enum FolderResult {
    #[default]
    None,
    Saved(FolderValue, Option<String>),
    Discarded(FolderValue, Field<FolderValue>),
    Failed(String),
}

impl FolderState {
    pub(super) fn discarded(&self) -> bool {
        matches!(self.result, FolderResult::Discarded(..))
    }

    pub(super) fn undo_discard(&mut self) -> bool {
        let FolderResult::Discarded(_, draft) = &mut self.result else {
            return false;
        };
        self.draft = std::mem::take(draft);
        self.result = FolderResult::None;
        true
    }

    pub(super) fn message(&self) -> Option<&str> {
        match &self.result {
            FolderResult::Saved(_, warning) => warning.as_deref(),
            FolderResult::Failed(error) => Some(error),
            _ => None,
        }
    }

    fn read(&mut self, value: &FolderValue) {
        self.draft.read(value);
        let expired = match &self.result {
            FolderResult::Saved(seen, _) | FolderResult::Discarded(seen, _) => seen != value,
            FolderResult::Failed(_) => self.draft.is_empty(),
            FolderResult::None => false,
        };
        if expired {
            self.result = FolderResult::None;
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct SettingsDrafts {
    folders: [FolderState; CombatFolder::ALL.len()],
    pub(super) rules: RulesDraft,
    #[serde(skip)]
    pub(super) rules_error: Option<String>,
}

impl super::Encounters {
    /// Each draft already carries the values the DM edited over. Use the same reconciliation
    /// after a restart as after a fresh read in this window.
    pub fn recover_settings(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(active) = &self.active else { return };
        if Some(active.id) != drafts.campaign() {
            return;
        }
        let (draft, draft_work) = drafts.claim::<SettingsDrafts>(
            &self.draft_editor,
            splat_content::recovery::Kind::RUN_SETTINGS,
        );
        if let Some(mut restored) = draft_work {
            if let Some(snapshot) = &self.snapshot {
                restored.read(&snapshot.saved_options);
            }
            self.settings = restored;
        }
        // Unchecking the fallback hides the pair. It can be the only work
        // to recover even when the rules once again match the campaign.
        let keep = self.settings_unsaved()
            || self.settings.rules.previous_party.is_some()
            || self.edited_folder().is_some();
        draft.changes(drafts, keep, || &self.settings);
    }
}

impl SettingsDrafts {
    pub(super) fn folder(&self, kind: CombatFolder) -> &FolderState {
        &self.folders[kind as usize]
    }

    pub(super) fn folder_mut(&mut self, kind: CombatFolder) -> &mut FolderState {
        &mut self.folders[kind as usize]
    }

    /// Drop edits that are now in the file. Keep edits to other fields.
    pub(super) fn read(&mut self, file: &crate::encounter_settings::Options) {
        for kind in CombatFolder::ALL {
            self.folder_mut(kind).read(kind.value(file));
        }
        self.rules.read(&file.rules);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field changed on one side follows that side; on both sides to other values, it is a
    /// conflict until the DM keeps their value or takes the file's.
    #[test]
    fn a_draft_is_the_edited_fields_over_the_file() {
        let file = Rules::default();
        let mut draft = RulesDraft::default();
        draft.set_roster_ties(&file, !file.initiative.roster_ties);
        let note = Uuid::from_u128(7);
        // Outside Splat, the note goes in play: the draft keeps it, with the DM's edit.
        let mut changed = file.clone();
        changed.in_play.push(note);
        draft.read(&changed);
        let shown = draft.over(&changed);
        assert_eq!(shown.in_play, vec![note], "the file's change stays");
        assert_eq!(shown.initiative.roster_ties, !file.initiative.roster_ties);
        assert!(!draft.conflict(&changed));
        // The same rule changed outside to another value: a conflict.
        draft.set_grouping(&changed, Grouping::BySide);
        // A restart between the edit and the next read preserves its original value,
        // including independent incomplete folder edits.
        let campaign = crate::persistence::Campaign::local(note, "Table", "Table");
        let mut work = splat_content::recovery::Drafts::new(Some(campaign.id));
        let mut page = super::super::Encounters {
            active: Some(campaign.clone()),
            ..Default::default()
        };
        page.settings.rules = draft;
        let folder = CombatFolder::Runs;
        let file_folder = FolderValue::from("Runs");
        page.settings
            .folder_mut(folder)
            .draft
            .set(&file_folder, "".into());
        page.recover_settings(&mut work);
        work.restart();
        let mut reopened = super::super::Encounters {
            active: Some(campaign),
            ..Default::default()
        };
        reopened.recover_settings(&mut work);
        assert_eq!(
            reopened
                .settings
                .folder(folder)
                .draft
                .shown(&file_folder)
                .as_str(),
            ""
        );
        let mut draft = std::mem::take(&mut reopened.settings.rules);
        assert!(reopened.folder_unsaved(folder));
        reopened
            .settings
            .folder_mut(folder)
            .draft
            .set(&file_folder, file_folder.clone());
        reopened.recover_settings(&mut work);
        assert!(work.is_empty());
        // No folder or other rule keeps this draft alive.
        let fallback = crate::difficulty::Stated { count: 6, level: 8 };
        reopened.settings.rules.set_weigh_for(&file, Some(fallback));
        reopened.settings.rules.set_weigh_for(&file, None);
        assert!(!reopened.settings_unsaved());
        reopened.recover_settings(&mut work);
        work.restart();
        reopened.settings = SettingsDrafts::default();
        reopened.recover_settings(&mut work);
        assert_eq!(reopened.settings.rules.previous_party, Some(fallback));
        assert!(reopened.settings.rules.over(&file).weigh_for.is_none());
        assert!(reopened.settings_draft_waits().is_none());
        let mut both = changed.clone();
        both.initiative.grouping = Grouping::Individual;
        assert!(draft.conflict(&both), "changed on both sides");
        draft.keep_mine(&both);
        assert!(!draft.conflict(&both), "the DM kept their value");
        assert_eq!(draft.over(&both).initiative.grouping, Grouping::BySide);
        // The file comes to hold the DM's values: the draft is empty.
        draft.read(&draft.over(&both));
        assert!(draft.is_empty());
    }
}
