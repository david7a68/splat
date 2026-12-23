//! The combat sync of each linked sheet. Selection decides which editor shows, never which
//! sheet gets a reply.
use super::Party;
use crate::auth::Session;
use crate::combat_sync::{CombatSync, SheetEdits, SyncState, unfinished};
use crate::state_context::StateContext;
use splat_content::recovery::{Drafts, Kind};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct SheetOwner {
    local: Uuid,
    pub campaign: u64,
    pub character: u64,
}

impl SheetOwner {
    fn of(reader: &crate::party_sync::Reader, id: &str) -> Option<Self> {
        Some(Self {
            local: reader.local_scope()?,
            campaign: reader.remote_campaign()?.parse().ok()?,
            character: id.parse().ok()?,
        })
    }

    fn object(self) -> String {
        format!("{}-{}", self.campaign, self.character)
    }

    fn available(self, reader: &crate::party_sync::Reader) -> bool {
        let id = self.character.to_string();
        Self::of(reader, &id) == Some(self) && reader.sheets.contains_key(&id)
    }
}

pub(super) struct Linked {
    name: String,
    sync: CombatSync,
}

impl Linked {
    fn new(name: String) -> Self {
        let sync = CombatSync::for_party();
        Self { name, sync }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    campaign: u64,
    character: u64,
    name: String,
    /// The party's switch, the same on every sheet.
    stopped: bool,
    edits: SheetEdits,
}

pub struct PendingSheet {
    pub owner: SheetOwner,
    pub name: String,
    pub values: Vec<String>,
    pub advice: &'static str,
}

impl Party {
    pub fn recover(&mut self, drafts: &mut Drafts) {
        self.by_hand.recover(drafts);
        let Some(local) = self.campaign.filter(|&id| Some(id) == drafts.campaign()) else {
            return;
        };
        let (checkpoint, saved) =
            drafts.claim::<Vec<Draft>>(&self.draft_editor, Kind::PARTY_SHEET_EDITS);
        let saved = saved.unwrap_or_default();
        if saved.first().is_some_and(|draft| draft.stopped) {
            self.set_combat_sync(false);
        }
        for draft in saved {
            let owner = SheetOwner {
                local,
                campaign: draft.campaign,
                character: draft.character,
            };
            self.restore_edits(owner, draft.name, draft.edits);
        }
        let stopped = !self.combat_sync();
        let mut edits = Vec::new();
        for (owner, sheet) in &mut self.linked {
            let (campaign, character) = (owner.campaign, owner.character);
            sheet.sync.recover_party_rest(drafts, campaign, character);
            edits.extend(sheet.sync.sheet_edits().map(|edits| Draft {
                campaign,
                character,
                name: sheet.name.clone(),
                stopped,
                edits,
            }));
        }
        checkpoint.changes(drafts, !edits.is_empty(), || edits);
    }

    fn restore_edits(&mut self, owner: SheetOwner, name: String, edits: SheetEdits) -> bool {
        let sheet = self.linked.entry(owner);
        let sheet = sheet.or_insert_with(|| Linked::new(name));
        let free = !sheet.sync.pending_changes();
        if free {
            sheet.sync.restore_edits(edits);
        }
        free
    }

    pub fn selected_owner(&self) -> Option<SheetOwner> {
        SheetOwner::of(&self.reader, self.selected_sheet()?)
    }

    pub fn combat(&self) -> Option<&CombatSync> {
        self.combat_for(self.selected_sheet()?)
    }

    pub fn combat_for(&self, id: &str) -> Option<&CombatSync> {
        let owner = SheetOwner::of(&self.reader, id)?;
        Some(&self.linked.get(&owner)?.sync)
    }

    /// For the DM's next act on this sheet, which ends the result of the last.
    pub fn editor_mut(&mut self, owner: SheetOwner) -> Option<&mut CombatSync> {
        if self.selected_owner() != Some(owner) {
            return None;
        }
        self.acts.changed(owner.object());
        Some(&mut self.linked.get_mut(&owner)?.sync)
    }

    /// A read that the DM asked for reads the current member's combat values too. It is no edit, so
    /// the last result keeps its Undo.
    pub fn check_current(&mut self) {
        let owner = self.selected_owner();
        if let Some(sheet) = owner.and_then(|owner| self.linked.get_mut(&owner)) {
            sheet.sync.check_now();
        }
    }

    pub fn combat_sync(&self) -> bool {
        self.campaign.is_some_and(|id| !self.sync_off.contains(&id))
    }

    pub fn request_combat_sync(&mut self, enabled: bool) {
        if !enabled {
            let sheets = self.linked.iter();
            let sheets = sheets.map(|(owner, sheet)| (self.sheet_name(*owner), &sheet.sync));
            self.stopping = unfinished(sheets);
        }
        if self.stopping.is_none() {
            self.set_combat_sync(enabled);
        }
    }

    pub fn answer_stop(&mut self, stop: bool) {
        if self.stopping.take().is_some() && stop {
            self.set_combat_sync(false);
        }
    }

    fn set_combat_sync(&mut self, enabled: bool) {
        let Some(local) = self.campaign else { return };
        if enabled {
            self.sync_off.remove(&local);
        } else {
            self.sync_off.insert(local);
            self.sync_stopped = false;
        }
        for (owner, sheet) in &mut self.linked {
            let live = enabled && self.connected && owner.available(&self.reader);
            sheet.sync.set_enabled(live);
        }
    }

    pub(super) fn tick_combat(
        &mut self,
        ctx: &StateContext,
        session: Option<Session>,
        visible: bool,
    ) -> bool {
        let fresh = self.reader.fresh();
        let selected = fresh.and_then(|id| SheetOwner::of(&self.reader, id));
        let selected = selected.filter(|owner| owner.available(&self.reader));
        if let Some(owner) = selected {
            let id = owner.character.to_string();
            let name = self.reader.member_name(&id).to_owned();
            let sheet = self.linked.entry(owner);
            sheet.or_insert_with(|| Linked::new(name));
        }
        let live = self.connected && self.combat_sync();
        let mut confirmed = Vec::new();
        self.linked.retain(|&owner, sheet| {
            let sync = &mut sheet.sync;
            let chosen = Some(owner) == selected;
            if !self.connected && sync.enabled {
                self.sync_stopped = true;
            }
            let enabled = live && owner.available(&self.reader);
            sync.set_enabled(enabled);
            if enabled {
                self.sync_stopped = false;
                if self.stopping.is_none() && ((visible && chosen) || sync.has_work()) {
                    let id = owner.character.to_string();
                    let campaign = owner.campaign.to_string();
                    confirmed.push((sync.tick(ctx, session.clone(), &campaign, &id), id));
                }
            }
            chosen || sync.retain_for_party()
        });
        let mut rested = false;
        for (confirmed, id) in confirmed {
            if let Some(record) = confirmed.sheet {
                self.take_read(record);
            }
            if confirmed.long_rest {
                self.long_rest_taken(&id);
                rested = true;
            }
        }
        rested
    }

    pub fn sync_holds(&self, id: &str) -> Option<&'static str> {
        let sync = self.combat_for(id)?;
        if !sync.enabled {
            let words = "Turn on Combat sync in Party to review the unsent changes.";
            sync.pending_changes().then_some(words)
        } else if sync.ready() {
            sync.action_blocker()
        } else {
            sync.has_work()
                .then_some("Wait for the current sheet read.")
        }
    }

    pub fn conflicted_sheet(&self) -> Option<SheetOwner> {
        let conflict = |sync: &CombatSync| sync.enabled && sync.state() == SyncState::Conflict;
        let sheet = self
            .linked
            .iter()
            .find(|(_, sheet)| conflict(&sheet.sync))?;
        Some(*sheet.0)
    }

    pub fn unconfirmed(&self) -> bool {
        self.linked.values().any(|s| s.sync.pending_changes())
    }

    pub fn sheet_actions(&self) -> impl Iterator<Item = String> {
        let sheets = self.linked.iter();
        let sheets = sheets.filter(|(_, sheet)| sheet.sync.awaiting_action());
        sheets.map(|(owner, _)| self.sheet_name(*owner))
    }

    /// The name of a sheet, with its numbers when another one has the same name.
    fn sheet_name(&self, owner: SheetOwner) -> String {
        let name = |at: &SheetOwner| self.linked.get(at).map_or("", |sheet| &sheet.name);
        let (own, mut others) = (name(&owner), self.linked.keys().filter(|at| **at != owner));
        if others.any(|other| name(other) == own) {
            let (campaign, character) = (owner.campaign, owner.character);
            format!("{own} · D&D Beyond campaign {campaign} · Character {character}")
        } else {
            own.to_owned()
        }
    }

    pub fn needs_sheet_review(&self) -> bool {
        let selected = self.selected_owner();
        self.linked.iter().any(|(owner, sheet)| {
            let shown = Some(*owner) == selected && sheet.sync.state() == SyncState::Pending;
            sheet.sync.pending_changes() && !shown
        })
    }

    pub fn pending_sheets(&self) -> impl Iterator<Item = PendingSheet> {
        let campaign = self.reader.remote_campaign().and_then(|id| id.parse().ok());
        self.linked.iter().filter_map(move |(&owner, sheet)| {
            let sync = &sheet.sync;
            let advice = if campaign != Some(owner.campaign) {
                "Link the original D&D Beyond campaign to compare these values."
            } else if !sync.enabled {
                "Connect, refresh the party and turn on Combat sync to compare these values."
            } else if sync.read_only() {
                "This sign-in cannot edit the sheet. Check your permissions on D&D Beyond."
            } else if sync.state() == SyncState::Conflict {
                "Choose which values to keep on the Sync tab."
            } else {
                "Wait for D&D Beyond to confirm these changes."
            };
            Some(PendingSheet {
                owner,
                values: sync.unsent_lines()?,
                name: self.sheet_name(owner),
                advice,
            })
        })
    }

    pub(super) fn refresh_sheet_names(&mut self) {
        for member in &self.reader.members {
            let owner = SheetOwner::of(&self.reader, &member.id);
            if let Some(sheet) = owner.and_then(|owner| self.linked.get_mut(&owner)) {
                sheet.name.clone_from(&member.name);
            }
        }
    }

    pub fn can_open(&self, owner: SheetOwner) -> bool {
        self.connected && owner.available(&self.reader)
    }

    pub fn can_discard(&self, owner: SheetOwner) -> bool {
        self.linked.get(&owner).is_some_and(|sheet| {
            let sync = &sheet.sync;
            sync.pending_changes() && !sync.busy() && (!sync.enabled || sync.read_only())
        })
    }

    /// Undo puts the values back as unsent changes, which the next read compares.
    pub fn discard_edits(&mut self, owner: SheetOwner) {
        if !self.can_discard(owner) {
            return;
        }
        let name = self.sheet_name(owner);
        let Some(sheet) = self.linked.get_mut(&owner) else {
            return;
        };
        let Some(edits) = sheet.sync.sheet_edits() else {
            return;
        };
        sheet.sync.discard_edits();
        let words = format!("Discarded unsent sheet changes for “{name}”.");
        let undo = format!("Undo discard {name}");
        self.acts.done(owner.object(), words, undo, move |party| {
            let restored = party.restore_edits(owner, name.clone(), edits.clone());
            let other = || format!("{name} has other unsent changes.");
            restored.then_some(()).ok_or_else(other)
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sheet_read(&mut self, max_hp: i64, sheet: &serde_json::Value) {
        let owner = self.selected_owner().expect("a selected character");
        self.editor_mut(owner)
            .unwrap()
            .simulate_sheet(owner.character, max_hp, sheet);
    }
}
