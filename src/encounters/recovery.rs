//! The editors as the DM left them, kept through a close.

use super::*;
use splat_content::recovery::{Drafts, Kind};

#[derive(Serialize, Deserialize)]
struct Editor<E, G, C> {
    encounter: E,
    group: G,
    creature: C,
    from_session: Option<Uuid>,
    plan_on_save: bool,
    group_in_plan: bool,
    expanded: Option<String>,
}

type Kept = Editor<Option<Encounter>, Option<Doc<Team>>, Option<CreatureDraft>>;

impl Encounters {
    /// Take back the drafts of the last session once, then keep the open ones.
    pub fn recover(&mut self, drafts: &mut Drafts) {
        let (Some(active), Some(snapshot)) = (&self.active, &self.snapshot) else {
            return;
        };
        if Some(active.id) != drafts.campaign() {
            return;
        }
        let (handle, kept) = drafts.claim::<Kept>(&self.draft_editor, Kind::ENCOUNTERS);
        if let Some(mut kept) = kept {
            if self.draft_dirty() {
                return;
            }
            if let Some(draft) = &mut kept.encounter {
                draft.resume(snapshot);
                draft
                    .groups
                    .iter_mut()
                    .for_each(|group| group.resume(snapshot));
            }
            if let Some(group) = &mut kept.group {
                group.resume(snapshot);
            }
            let creature = kept.creature.and_then(|form| form.resume(snapshot, active));
            self.show(kept.encounter, kept.group);
            self.from_session = kept.from_session;
            self.plan_on_save = kept.plan_on_save;
            self.group_in_plan = kept.group_in_plan;
            self.expanded = kept.expanded;
            if creature.is_some() {
                self.creature = creature;
                self.pane = NarrowPane::Add;
            }
        }
        handle.changes(drafts, self.draft_dirty(), || Editor {
            encounter: &self.draft,
            group: &self.group,
            creature: self.creature.as_ref().filter(|form| form.dirty()),
            from_session: self.from_session,
            plan_on_save: self.plan_on_save,
            group_in_plan: self.group_in_plan,
            expanded: self.expanded.clone(),
        });
    }
}
