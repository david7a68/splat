//! The combat sync of each linked sheet. Selection decides which editor shows, never which
//! sheet gets a reply.
use super::Party;
use crate::auth::Session;
use crate::combat_sync::{CombatSync, SheetEdits, StopSync, SyncState};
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

/// The unsent edits of one sheet, as the local draft keeps them.
#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    campaign: u64,
    character: u64,
    name: String,
    /// The party's switch, the same on every sheet.
    stopped: bool,
    edits: SheetEdits,
}

/// A sheet with values that D&D Beyond has not confirmed.
pub struct PendingSheet {
    pub owner: SheetOwner,
    pub name: String,
    pub values: Vec<String>,
    pub advice: &'static str,
    pub step: SheetStep,
}

/// What the DM does next about a pending sheet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SheetStep {
    Link,
    Start,
    Other,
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

    /// False when the sheet has other unsent changes.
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
        SheetOwner::of(&self.reader, self.reader.selected.as_deref()?)
    }

    pub fn combat(&self) -> Option<&CombatSync> {
        self.combat_for(self.reader.selected.as_deref()?)
    }

    pub fn combat_for(&self, id: &str) -> Option<&CombatSync> {
        let owner = SheetOwner::of(&self.reader, id)?;
        Some(&self.linked.get(&owner)?.sync)
    }

    /// The sync of the sheet that the control was drawn for, while that sheet shows.
    pub fn editor_mut(&mut self, owner: SheetOwner) -> Option<&mut CombatSync> {
        if self.selected_owner() != Some(owner) || self.by_hand.form.is_some() {
            return None;
        }
        Some(&mut self.linked.get_mut(&owner)?.sync)
    }

    pub fn combat_sync(&self) -> bool {
        self.campaign.is_some_and(|id| !self.sync_off.contains(&id))
    }

    /// Two sheets can have one name: theirs then have the ids too.
    fn label(&self, owner: &SheetOwner, sheet: &Linked) -> String {
        let same = |other: &&Linked| other.name == sheet.name;
        if self.linked.values().filter(same).count() < 2 {
            return sheet.name.clone();
        }
        let (campaign, character) = (owner.campaign, owner.character);
        let name = &sheet.name;
        format!("{name} · D&D Beyond campaign {campaign} · Character {character}")
    }

    /// The party's one switch. Off waits for the DM to review outstanding work.
    pub fn request_combat_sync(&mut self, enabled: bool) {
        if !enabled {
            let sheets = self.linked.iter();
            let sheets = sheets.map(|(owner, sheet)| (self.label(owner, sheet), &sheet.sync));
            self.stopping = StopSync::review(sheets);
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

    /// True after D&D Beyond confirms a long rest.
    pub(super) fn tick_combat(
        &mut self,
        ctx: &StateContext,
        session: Option<Session>,
        visible: bool,
    ) -> bool {
        let selected = self.selected_owner();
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

    /// Why a rest from the DM screen cannot go to this sheet now.
    pub fn sync_holds(&self, id: &str) -> Option<&'static str> {
        let sync = self.combat_for(id)?;
        if !sync.enabled {
            let words = "Turn on Combat sync in Party to review the unsent changes.";
            sync.pending_changes().then_some(words)
        } else if sync.state() == SyncState::Conflict {
            Some("Settle the conflicts first.")
        } else if sync.busy() || sync.awaiting_action() {
            Some("Wait for the current sheet read.")
        } else if sync.pending_changes() {
            Some("Wait until your changes reach D&D Beyond.")
        } else {
            None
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

    /// The sheets whose rest or revival has no answer yet.
    pub fn sheet_actions(&self) -> impl Iterator<Item = &str> {
        let sheets = self.linked.values().filter(|s| s.sync.awaiting_action());
        sheets.map(|sheet| sheet.name.as_str())
    }

    /// The Sync tab already shows a normal write of the selected sheet.
    pub fn needs_sheet_review(&self) -> bool {
        let selected = self
            .selected_owner()
            .filter(|_| self.by_hand.form.is_none());
        self.linked.iter().any(|(owner, sheet)| {
            let shown = Some(*owner) == selected && sheet.sync.state() == SyncState::Pending;
            sheet.sync.pending_changes() && !shown
        })
    }

    pub fn pending_sheets(&self) -> impl Iterator<Item = PendingSheet> {
        let campaign = self.reader.remote_campaign().and_then(|id| id.parse().ok());
        self.linked.iter().filter_map(move |(&owner, sheet)| {
            let sync = &sheet.sync;
            let (step, advice) = if campaign != Some(owner.campaign) {
                (
                    SheetStep::Link,
                    "Link the original D&D Beyond campaign to compare these values.",
                )
            } else if !self.connected {
                (
                    SheetStep::Other,
                    "Connect in Settings to compare these values with the sheet.",
                )
            } else if !owner.available(&self.reader) {
                (
                    SheetStep::Other,
                    "This sheet is unavailable. Refresh the party to read it again.",
                )
            } else if !sync.enabled {
                (
                    SheetStep::Start,
                    "Turn on Combat sync for the party to compare the values.",
                )
            } else if sync.read_only() {
                (
                    SheetStep::Other,
                    "This sign-in cannot edit the sheet. Check your permissions on D&D Beyond.",
                )
            } else if sync.state() == SyncState::Conflict {
                (
                    SheetStep::Other,
                    "Choose which values to keep on the Sync tab.",
                )
            } else {
                (
                    SheetStep::Other,
                    "Wait for D&D Beyond to confirm these changes.",
                )
            };
            Some(PendingSheet {
                owner,
                values: sync.sheet_edits()?.descriptions(),
                name: self.label(&owner, sheet),
                advice,
                step,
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
        let Some(sheet) = self.linked.get_mut(&owner) else {
            return;
        };
        let Some(edits) = sheet.sync.sheet_edits() else {
            return;
        };
        sheet.sync.discard_edits();
        let name = sheet.name.clone();
        let words = format!("Discarded unsent sheet changes for “{name}”.");
        let undo = format!("Undo discard {name}");
        let object = format!("{}-{}", owner.campaign, owner.character);
        self.acts.done(object, words, undo, move |party| {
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
