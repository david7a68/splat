//! The NPC that `Generate NPC` rolled and the DM has not saved. It is the DM's unsaved work,
//! so it is not the search's, a create's or a page's to drop: only `end`, with its reason,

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldEnd {
    Saved,
    Discarded,
}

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

    pub fn edit_attribute(&mut self, at: usize, words: &str) {
        if let State::Held(card) = &mut self.0 {
            card.edit().npc.edit_attribute(at, words);
        }
    }

    pub fn reroll(&mut self, action: Reroll, tables: Tables) -> Result<(), String> {
        match &mut self.0 {
            State::Held(card) => card.reroll(action, tables),
            _ => Ok(()),
        }
    }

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

    pub fn campaign_changed(&mut self, campaign: Option<uuid::Uuid>) {
        if matches!(&self.0, State::Discarded(card) if Some(card.campaign) != campaign) {
            self.0 = State::Empty;
        }
    }

    pub fn take_card(&mut self) -> Option<OpenCard<GeneratedCard>> {
        let state = std::mem::take(&mut self.0);
        let State::Held(card) = state else {
            self.0 = state;
            return None;
        };
        Some(card)
    }

    pub fn end(&mut self, why: HeldEnd) -> Option<GeneratedCard> {
        let card = self.take_card()?.into_current();
        match why {
            HeldEnd::Discarded => {
                self.0 = State::Discarded(card);
                None
            }
            HeldEnd::Saved => Some(card),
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
