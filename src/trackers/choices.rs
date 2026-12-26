//! Unticked boxes belong to one proposal on one notice.
use super::view::{ChangeKey, Proposal, Tick};
use super::{NoticeRef, Trackers};
use serde::{Deserialize, Serialize};
use splat_content::recovery::{Drafts, Kind};
use std::collections::{HashMap, HashSet};

/// A proposal with no entry starts ticked. After a change in the number of
/// copies no occurrence can inherit a refusal. All copies wait for a choice.
#[derive(Serialize, Deserialize)]
pub(super) enum Choice {
    Unticked {
        copies: usize,
        positions: HashSet<usize>,
    },
    ChooseAgain,
}

impl Choice {
    fn ticked(&self, position: usize) -> bool {
        match self {
            Self::Unticked { positions, .. } => !positions.contains(&position),
            Self::ChooseAgain => false,
        }
    }

    fn set(old: Option<Self>, key: &ChangeKey, on: bool) -> Option<Self> {
        let copies = key.copies;
        let mut positions = match old {
            Some(Self::Unticked { positions, .. }) => positions,
            Some(Self::ChooseAgain) => (0..copies).collect(),
            None => HashSet::new(),
        };
        if on {
            positions.remove(&key.occurrence);
        } else {
            positions.insert(key.occurrence);
        }
        (!positions.is_empty()).then_some(Self::Unticked { copies, positions })
    }
}

type ByProposal = HashMap<Proposal, Choice>;
pub(super) type Choices = HashMap<NoticeRef, ByProposal>;

/// An earlier draft had one entry per unticked box, without a count.
#[derive(Deserialize)]
#[serde(untagged)]
enum Saved {
    Current(NoticeRef, Proposal, Choice),
    Earlier(NoticeRef, (String, Option<String>, String, usize)),
}

fn asks(choices: &ByProposal) -> bool {
    choices
        .values()
        .any(|choice| matches!(choice, Choice::ChooseAgain))
}

impl Trackers {
    /// Only an open notice can disprove a choice. A notice hidden by a read
    /// error or closed by Done can still come back with the same proposals.
    pub(super) fn keep_choices(&mut self) {
        for row in &mut self.due_rows {
            let id = &row.notice.id;
            let lost = !row.checks.is_empty() && self.lost.remove(id);
            if !lost && !self.choices.contains_key(id) {
                continue;
            }
            let choices = self.choices.entry(id.clone()).or_default();
            let mut current = HashMap::new();
            for (_, (_, key)) in &row.checks {
                current.insert(&key.proposal, key.copies);
            }
            choices.retain(|proposal, choice| {
                let Some(count) = current.get(proposal) else {
                    return false;
                };
                if let Choice::Unticked { copies, .. } = choice
                    && copies != count
                {
                    *choice = Choice::ChooseAgain;
                }
                true
            });
            if lost && choices.is_empty() {
                choices.extend(
                    current
                        .into_keys()
                        .map(|proposal| (proposal.clone(), Choice::ChooseAgain)),
                );
            }
            let pending = asks(choices);
            if choices.is_empty() {
                self.choices.remove(id);
            }
            row.ask_again(pending);
        }
    }

    pub fn ticked(&self, (id, key): &Tick) -> bool {
        self.choices
            .get(id)
            .and_then(|choices| choices.get(&key.proposal))
            .is_none_or(|choice| choice.ticked(key.occurrence))
    }

    pub fn set_ticked(&mut self, (id, key): &Tick, on: bool) {
        let choices = self.choices.entry(id.clone()).or_default();
        let old = choices.remove(&key.proposal);
        let pending = matches!(old, Some(Choice::ChooseAgain));
        if let Some(choice) = Choice::set(old, key, on) {
            choices.insert(key.proposal.clone(), choice);
        }
        let answered = pending && !asks(choices);
        if choices.is_empty() {
            self.choices.remove(id);
        }
        if answered && let Some(row) = self.due_rows.iter_mut().find(|row| row.notice.id == *id) {
            row.ask_again(false);
            self.revise();
        }
    }

    /// The first notice in the panel with an unticked change.
    pub fn first_unticked(&self) -> Option<NoticeRef> {
        self.due_rows
            .iter()
            .map(|row| &row.notice.id)
            .find(|id| self.choices.contains_key(*id))
            .cloned()
    }

    /// A pending choice stays a question across a close, even after the new
    /// count itself has been saved. Recovery never presses Done.
    pub fn recover(&mut self, drafts: &mut Drafts) {
        if self.campaign.as_ref().map(|campaign| campaign.id) != drafts.campaign() {
            return;
        }
        let (draft, saved) = drafts.claim::<Vec<Saved>>(&self.draft_editor, Kind::TRACKER_CHOICES);
        if let Some(saved) = saved {
            for item in saved {
                let (notice, proposal, choice) = match item {
                    Saved::Current(notice, proposal, choice) => (notice, proposal, choice),
                    Saved::Earlier(notice, (tracker, line, action, nth)) => {
                        let choice = if nth == 0 {
                            Choice::Unticked {
                                copies: 1,
                                positions: HashSet::from([0]),
                            }
                        } else {
                            Choice::ChooseAgain
                        };
                        (notice, (tracker, line, action), choice)
                    }
                };
                self.choices
                    .entry(notice)
                    .or_default()
                    .entry(proposal)
                    .and_modify(|old| *old = Choice::ChooseAgain)
                    .or_insert(choice);
            }
            self.keep_choices();
            self.revise();
        }
        let open = self
            .choices
            .iter()
            .filter(|(notice, _)| !self.ended.contains(*notice));
        let open: Vec<_> = open
            .flat_map(|(id, choices)| {
                choices
                    .iter()
                    .map(move |(proposal, choice)| (id, proposal, choice))
            })
            .collect();
        draft.changes(drafts, !open.is_empty(), || open);
    }
}
