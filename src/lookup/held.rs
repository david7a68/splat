//! The NPC that `Generate NPC` rolled and the DM has not saved. It is the DM's unsaved work,
//! so it is not the search's, a create's or a page's to drop: only `end`, with its reason,
//! lets it go, and a new roll takes its place.

use crate::npc_generator::Generated;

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

/// The held NPC, if any, its card's `Undo reroll all`, and the NPC that `Discard` let go in a
/// campaign, for its `Undo discard`. Its fields are private to this file, so no other code
/// clears them; Lookup's one transition (`Lookup::transition`) ends what a view or a campaign
/// held.
#[derive(Default)]
pub struct HeldNpc(
    Option<Generated>,
    crate::npc_generator::RerollUndo,
    Option<(Option<uuid::Uuid>, Generated)>,
);

impl HeldNpc {
    pub fn get(&self) -> Option<&Generated> {
        self.0.as_ref()
    }

    pub fn is_held(&self) -> bool {
        self.0.is_some()
    }

    /// The DM's own name for it, before Save.
    pub fn rename(&mut self, words: &str) {
        if let Some(npc) = self.0.as_mut() {
            npc.rename(words);
            self.1.end();
        }
    }

    /// A manual change supersedes a previous reroll of this NPC.
    pub fn edit_attribute(&mut self, at: usize, words: &str) {
        if let Some(npc) = self.0.as_mut() {
            npc.edit_attribute(at, words);
            self.1.end();
        }
    }

    /// One part rolled again; the others stay. A failed roll keeps the part it had.
    pub fn reroll(
        &mut self,
        part: crate::npc_generator::Part,
        tables: &crate::npc_generator::Tables,
    ) -> Result<(), String> {
        self.1.end();
        match self.0.as_mut() {
            Some(npc) => npc.apply_fresh(crate::npc_generator::Move::Reroll(part), tables),
            None => Ok(()),
        }
    }

    /// A new roll, or one the World page hands back: this NPC is held, in place of any other.
    pub fn hold(&mut self, npc: Generated) {
        self.0 = Some(npc);
        self.1.end();
        self.2 = None;
    }

    /// `Reroll all`: a new roll in place of the held NPC, which its Undo brings back.
    pub fn reroll_all(&mut self, npc: Generated) {
        match self.0.replace(npc) {
            Some(before) => self.1.rerolled(before),
            None => self.1.end(),
        }
    }

    /// The card offers `Undo reroll all`.
    pub fn can_undo_reroll(&self) -> bool {
        self.1.can_undo()
    }

    /// `Undo reroll all`: the NPC from before the last `Reroll all`.
    pub fn undo_reroll(&mut self) {
        if let Some(before) = self.1.take() {
            self.0 = Some(before);
        }
    }

    /// The card closed, or another view opened in its place: its `Undo reroll all` and a
    /// Discard's Undo end; the NPC stays held.
    pub fn card_closed(&mut self) {
        self.1.end();
        self.2 = None;
    }

    /// The campaign changed to `campaign`: a Discard's Undo of another campaign ends, so the
    /// NPC never comes back into a campaign it was not let go in. The held NPC stays (the
    /// campaign change asks about it first).
    pub fn campaign_changed(&mut self, campaign: Option<uuid::Uuid>) {
        if self.2.as_ref().is_some_and(|(owner, _)| *owner != campaign) {
            self.2 = None;
        }
    }

    /// The held NPC ends, for one of the reasons in `HeldEnd`.
    pub fn end(&mut self, _why: HeldEnd) -> Option<Generated> {
        self.1.end();
        self.2 = None;
        self.0.take()
    }

    /// `Discard` in `campaign`: the NPC ends and is kept, whole, for its Undo (`undo_discard`),
    /// until the next roll, another view or another campaign.
    pub fn discard(&mut self, campaign: Option<uuid::Uuid>) {
        let gone = self.end(HeldEnd::Discarded);
        self.2 = gone.map(|npc| (campaign, npc));
    }

    /// The NPC that `Discard` let go, while its Undo stands.
    pub fn discarded(&self) -> Option<&Generated> {
        self.2.as_ref().map(|(_, npc)| npc)
    }

    /// `Undo discard`: the NPC that Discard let go is held again, whole. True when it came back.
    pub fn undo_discard(&mut self) -> bool {
        if self.0.is_some() {
            return false;
        }
        self.0 = self.2.take().map(|(_, npc)| npc);
        self.0.is_some()
    }
}
