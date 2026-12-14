//! The reader's kept results, by owner (`Slot`): one store per owner, so a draw looks up the
//! shown note's results and scans no other note's. Results that show on every note of their
//! campaign (a text or an edit draft let go) have their own index by campaign, so the footer
//! reads those and no others. A disk check reads the owners of the one campaign it read.

use super::{ReaderResult, Slot};
use crate::design::results::{ByTicket, Results, Shown, Ticket};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Kept {
    stores: HashMap<Slot, Results<Slot, ReaderResult>>,
    /// The owners whose result may show on any note of their campaign, by campaign, oldest
    /// result first.
    anywhere: HashMap<Uuid, Vec<Slot>>,
    /// Each owner's place in the order its last result came (newest highest), for the checks.
    #[cfg(test)]
    seq: HashMap<Slot, u64>,
}

impl Kept {
    /// A new result: it replaces its owner's last one.
    pub(super) fn record(&mut self, value: ReaderResult) {
        let slot = design_owner(&value);
        if let Some(campaign) = slot.shows_anywhere_in() {
            let slots = self.anywhere.entry(campaign).or_default();
            slots.retain(|kept| *kept != slot);
            slots.push(slot.clone());
        }
        #[cfg(test)]
        {
            let next = self.seq.values().max().map_or(0, |last| last + 1);
            self.seq.insert(slot.clone(), next);
        }
        self.stores.entry(slot).or_default().record(value);
    }

    /// The owner's result.
    pub(super) fn get(&self, slot: &Slot) -> Option<Shown<'_, ReaderResult>> {
        self.stores.get(slot)?.get(slot)
    }

    /// The results that may show on any note of `campaign`, newest first.
    pub(super) fn anywhere_in(&self, campaign: Uuid) -> Vec<Shown<'_, ReaderResult>> {
        self.anywhere
            .get(&campaign)
            .into_iter()
            .flatten()
            .rev()
            .filter_map(|slot| self.get(slot))
            .collect()
    }

    /// The owner's result ends (its owner changed).
    pub(super) fn end(&mut self, slot: &Slot) {
        if let Some(store) = self.stores.get_mut(slot) {
            store.owner_changed(slot);
        }
        self.prune(slot);
    }

    /// Locate a ticket at a press, including a result shown on another note.
    pub(super) fn get_by(&self, ticket: &Ticket) -> Option<Shown<'_, ReaderResult>> {
        self.stores.values().find_map(|store| store.get_by(ticket))
    }

    /// The results of `campaign` that `ends` names end (a rare event: a repair).
    pub(super) fn end_where(
        &mut self,
        campaign: Uuid,
        mut ends: impl FnMut(&ReaderResult) -> bool,
    ) {
        let gone: Vec<Slot> = self
            .stores
            .iter()
            .filter(|(slot, store)| {
                slot.campaign() == Some(campaign)
                    && store.get(slot).is_some_and(|shown| ends(shown.value()))
            })
            .map(|(slot, _)| slot.clone())
            .collect();
        for slot in gone {
            self.end(&slot);
        }
    }

    /// The Undo of the result its line showed, by its ticket. A press is rare: it finds the
    /// ticket's owner among the stores.
    pub(super) fn undo_by<R, E>(
        &mut self,
        ticket: Ticket,
        run: impl FnOnce(&ReaderResult) -> Result<R, E>,
    ) -> Result<(ReaderResult, R), ByTicket<E>> {
        let Some(slot) = self
            .stores
            .iter()
            .find(|(_, store)| store.get_by(&ticket).is_some())
            .map(|(slot, _)| slot.clone())
        else {
            return Err(ByTicket::Gone);
        };
        let done = self
            .stores
            .get_mut(&slot)
            .map_or(Err(ByTicket::Gone), |store| store.undo_by(ticket, run));
        self.prune(&slot);
        done
    }

    /// The files of `campaign` were read again: each of its owners' results stays while
    /// `holds` says its files still hold what its action wrote. Another campaign's stay as
    /// they are: their files were not read.
    pub(super) fn disk_changed_in(
        &mut self,
        campaign: Uuid,
        mut holds: impl FnMut(&mut ReaderResult) -> bool,
    ) {
        let read: Vec<Slot> = self
            .stores
            .keys()
            .filter(|slot| slot.campaign() == Some(campaign))
            .cloned()
            .collect();
        for slot in read {
            if let Some(store) = self.stores.get_mut(&slot) {
                store.disk_changed(&mut holds);
            }
            self.prune(&slot);
        }
    }

    /// Every result, newest first (the checks).
    #[cfg(test)]
    pub(super) fn newest_first(&self) -> Vec<Shown<'_, ReaderResult>> {
        let mut slots: Vec<_> = self.stores.keys().collect();
        slots.sort_by_key(|slot| std::cmp::Reverse(self.seq.get(*slot).copied()));
        slots
            .into_iter()
            .filter_map(|slot| self.get(slot))
            .collect()
    }

    /// An owner with no result left has no store and no place in the index.
    fn prune(&mut self, slot: &Slot) {
        if self.stores.get(slot).is_some_and(Results::is_empty) {
            self.stores.remove(slot);
            if let Some(campaign) = slot.shows_anywhere_in()
                && let Some(slots) = self.anywhere.get_mut(&campaign)
            {
                slots.retain(|kept| kept != slot);
                if slots.is_empty() {
                    self.anywhere.remove(&campaign);
                }
            }
        }
    }
}

/// The owner of a result, by its kind's one rule (`Kept::owner`).
fn design_owner(value: &ReaderResult) -> Slot {
    crate::design::results::Kept::owner(value)
}
