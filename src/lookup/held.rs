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

/// The held NPC, if any. Its field is private to this file, so no other code clears it.
#[derive(Default)]
pub struct HeldNpc(Option<Generated>);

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
        }
    }

    /// One part rolled again; the others stay. A failed roll keeps the part it had.
    pub fn reroll(
        &mut self,
        part: crate::npc_generator::Part,
        tables: &crate::npc_generator::Tables,
    ) -> Result<(), String> {
        match self.0.as_mut() {
            Some(npc) => npc.apply_fresh(crate::npc_generator::Move::Reroll(part), tables),
            None => Ok(()),
        }
    }

    /// A new roll, or one the World page hands back: this NPC is held, in place of any other.
    pub fn hold(&mut self, npc: Generated) {
        self.0 = Some(npc);
    }

    /// The held NPC ends, for one of the reasons in `HeldEnd`.
    pub fn end(&mut self, _why: HeldEnd) -> Option<Generated> {
        self.0.take()
    }
}
