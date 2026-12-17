//! The NPC that `Generate NPC` rolled and the DM has not saved. It is the DM's unsaved work,
//! so it is not the search's, a create's or a page's to drop: only `end`, with its reason,
//! lets it go, and a new roll takes its place.

use super::GeneratedCard;
use crate::npc_generator::{Card, Generated, OpenCard, Reroll, Tables};

impl Card for GeneratedCard {
    fn npc_mut(&mut self) -> &mut Generated {
        &mut self.npc
    }

    fn set_tables(&mut self, tables: Tables) {
        self.sources = tables.sources;
        self.problems = tables.problems;
    }
}

/// Why the held NPC ends. These are the only ways it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldEnd {
    /// `Save` wrote it to the campaign.
    Saved,
    /// `Discard` let it go.
    Discarded,
    /// `Use your own names` handed it to the World page, which hands it back if it does not
    /// take it.
    ToWorld,
}

/// The held NPC, if any, its card's `Undo reroll`, and the NPC that `Discard` let go in a
/// campaign, for its `Undo discard`. Its fields are private to this file, so no other code
/// clears them; Lookup's one transition (`Lookup::transition`) ends what a view or a campaign
/// held.
#[derive(Default)]
pub struct HeldNpc(State);

#[derive(Default)]
enum State {
    #[default]
    Empty,
    Held(OpenCard<GeneratedCard>),
    Discarded(GeneratedCard),
}

impl HeldNpc {
    pub fn card(&self) -> Option<&GeneratedCard> {
        match &self.0 {
            State::Held(card) => Some(card.current()),
            _ => None,
        }
    }

    pub fn get(&self) -> Option<&Generated> {
        self.card().map(|card| &card.npc)
    }

    pub fn is_held(&self) -> bool {
        self.card().is_some()
    }

    /// The DM's own name for it, before Save.
    pub fn rename(&mut self, words: &str) {
        if let State::Held(card) = &mut self.0 {
            card.edit().npc.rename(words);
        }
    }

    pub fn set_place(&mut self, place: Option<crate::world::SuggestedPlace>) {
        if let State::Held(card) = &mut self.0 {
            card.edit().place = place.map(std::sync::Arc::new);
        }
    }

    /// A manual change supersedes a previous reroll of this NPC.
    pub fn edit_attribute(&mut self, at: usize, words: &str) {
        if let State::Held(card) = &mut self.0 {
            card.edit().npc.edit_attribute(at, words);
        }
    }

    /// A failed roll keeps the previous card and its Undo.
    pub fn reroll(&mut self, action: Reroll, tables: Tables) -> Result<(), String> {
        match &mut self.0 {
            State::Held(card) => card.reroll(action, tables),
            _ => Ok(()),
        }
    }

    /// A new roll, or one the World page hands back.
    pub fn hold(&mut self, card: GeneratedCard) {
        self.0 = State::Held(OpenCard::new(card));
    }

    pub fn can_undo_reroll(&self) -> bool {
        matches!(&self.0, State::Held(card) if card.can_undo())
    }

    pub fn undo_reroll(&mut self) {
        if let State::Held(card) = &mut self.0 {
            card.undo();
        }
    }

    /// Closing the card keeps the NPC and any Undo of a discard.
    pub fn card_closed(&mut self) {
        if let State::Held(card) = &mut self.0 {
            card.close();
        }
    }

    pub fn campaign_changed(&mut self, campaign: Option<uuid::Uuid>) {
        if matches!(&self.0, State::Discarded(card) if Some(card.campaign) != campaign) {
            self.0 = State::Empty;
        }
    }

    /// Only a discard leaves the card here for Undo.
    pub fn end(&mut self, why: HeldEnd) -> Option<GeneratedCard> {
        let state = std::mem::take(&mut self.0);
        let State::Held(card) = state else {
            self.0 = state;
            return None;
        };
        let card = card.into_current();
        match why {
            HeldEnd::Discarded => {
                self.0 = State::Discarded(card);
                None
            }
            HeldEnd::Saved | HeldEnd::ToWorld => Some(card),
        }
    }

    pub fn discarded(&self) -> Option<&Generated> {
        match &self.0 {
            State::Discarded(card) => Some(&card.npc),
            _ => None,
        }
    }

    pub fn undo_discard(&mut self) -> bool {
        let state = std::mem::take(&mut self.0);
        let State::Discarded(card) = state else {
            self.0 = state;
            return false;
        };
        self.hold(card);
        true
    }
}
