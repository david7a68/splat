//! A Party sync belongs to one sheet. Selection decides which editor to draw, never
//! which sheet gets a reply. Only a selected sheet or one with work needs a sync.
use super::Party;
use crate::auth::Session;
use crate::combat_sync::{CombatSync, SheetEdits, StopSync, SyncState};
use crate::state_context::StateContext;
use splat_content::recovery::Drafts;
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
        let mut sync = CombatSync::default();
        sync.keep_all_unsent();
        Self { name, sync }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    campaign: u64,
    character: u64,
    name: String,
    stopped: bool,
    edits: SheetEdits,
}

pub struct PendingSheet {
    pub owner: SheetOwner,
    pub name: String,
    pub values: Vec<String>,
    pub advice: &'static str,
    pub step: SheetStep,
}

#[derive(Clone, Copy)]
pub enum SheetStep {
    Link,
    Connect,
    Refresh,
    Start,
    Open,
}

pub struct DiscardedSheet {
    owner: SheetOwner,
    pub name: String,
}

crate::design::results::result_scope!(SheetOwner, ());

impl crate::design::results::Kept for DiscardedSheet {
    type Owner = SheetOwner;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        owner_changed: crate::design::results::OwnerChanged::Ends,
        disk_changed: crate::design::results::DiskChanged::Stays,
        press: crate::design::results::Press::Use,
    };
    fn owner(&self) -> SheetOwner {
        self.owner
    }
}

impl Party {
    pub fn recover(&mut self, drafts: &mut Drafts) {
        self.by_hand.recover(drafts);
        let Some(local) = self.campaign.filter(|&id| Some(id) == drafts.campaign()) else {
            return;
        };
        let (draft, draft_work) = drafts.claim::<Vec<Draft>>(
            &self.draft_editor,
            splat_content::recovery::Kind::PARTY_SHEET_EDITS,
        );
        if let Some(saved) = draft_work {
            // A single stop in older drafts is enough to keep the entire party off.
            // Do this before restoring even the first edit, independent of file order.
            if saved.iter().any(|draft| draft.stopped) {
                self.set_combat_sync(false);
            }
            for draft in saved {
                let owner = SheetOwner {
                    local,
                    campaign: draft.campaign,
                    character: draft.character,
                };
                let sheet = self
                    .linked
                    .entry(owner)
                    .or_insert_with(|| Linked::new(draft.name));
                if !sheet.sync.pending_changes() {
                    sheet.sync.restore_edits(draft.edits);
                }
            }
            self.refresh_sheet_names();
        }
        let mut edits = Vec::new();
        let stopped = !self.combat_sync();
        for (&owner, sheet) in &mut self.linked {
            sheet
                .sync
                .recover_party_rest(drafts, owner.campaign, owner.character);
            if let Some(values) = sheet.sync.sheet_edits() {
                edits.push(Draft {
                    campaign: owner.campaign,
                    character: owner.character,
                    name: sheet.name.clone(),
                    stopped,
                    edits: values,
                });
            }
        }
        draft.changes(drafts, !edits.is_empty(), || edits);
    }

    pub fn selected_owner(&self) -> Option<SheetOwner> {
        SheetOwner::of(&self.reader, self.reader.selected.as_deref()?)
    }

    pub fn combat(&self) -> Option<&CombatSync> {
        self.combat_for(self.reader.selected.as_deref()?)
    }

    pub fn combat_for(&self, id: &str) -> Option<&CombatSync> {
        Some(&self.linked.get(&SheetOwner::of(&self.reader, id)?)?.sync)
    }

    /// A press still belongs to the sheet the control was drawn for.
    pub fn editor_mut(&mut self, owner: SheetOwner) -> Option<&mut CombatSync> {
        if self.selected_owner() != Some(owner) || self.by_hand.form.is_some() {
            return None;
        }
        Some(&mut self.linked.get_mut(&owner)?.sync)
    }

    pub fn combat_sync(&self) -> bool {
        self.campaign.is_some_and(|id| !self.sync_off.contains(&id))
    }

    /// Stop every active sheet together, or wait for the DM to review outstanding work.
    pub fn request_combat_sync(&mut self, enabled: bool) {
        if !enabled {
            let mut counts = std::collections::HashMap::new();
            for sheet in self.linked.values() {
                *counts.entry(&sheet.name).or_insert(0) += 1;
            }
            self.stopping = StopSync::review(self.linked.iter().map(|(owner, sheet)| {
                let name = if counts[&sheet.name] > 1 {
                    format!("{} · Character {}", sheet.name, owner.character)
                } else {
                    sheet.name.clone()
                };
                (name, &sheet.sync)
            }));
            if self.stopping.is_some() {
                return;
            }
        }
        self.set_combat_sync(enabled);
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
        for (&owner, sheet) in &mut self.linked {
            sheet
                .sync
                .set_enabled(enabled && self.connected && owner.available(&self.reader));
        }
    }

    pub(super) fn tick_combat(
        &mut self,
        ctx: &StateContext,
        session: Option<Session>,
        visible: bool,
    ) -> bool {
        let selected = self
            .selected_owner()
            .filter(|owner| owner.available(&self.reader));
        if let Some(owner) = selected {
            self.linked.entry(owner).or_insert_with(|| {
                Linked::new(
                    self.reader
                        .member_name(&owner.character.to_string())
                        .to_owned(),
                )
            });
        }
        let mut reads = Vec::new();
        let mut rested = Vec::new();
        let live = self.connected && self.combat_sync();
        self.linked.retain(|&owner, sheet| {
            let sync = &mut sheet.sync;
            let chosen = Some(owner) == selected;
            if sync.pending_changes() {
                self.discarded.owner_changed(&owner);
            }
            if !self.connected && sync.enabled {
                self.sync_stopped = true;
            }
            let enabled = live && owner.available(&self.reader);
            sync.set_enabled(enabled);
            if enabled {
                self.sync_stopped = false;
                if self.stopping.is_none() && ((visible && chosen) || sync.has_work()) {
                    let id = owner.character.to_string();
                    if sync.tick(
                        ctx,
                        session.clone(),
                        self.epoch,
                        &owner.campaign.to_string(),
                        &id,
                    ) {
                        rested.push(id.clone());
                    }
                    if std::mem::take(&mut sync.updated)
                        && let Some(record) = sync.record()
                    {
                        reads.push((id, record.clone()));
                    }
                }
            }
            chosen || sync.retain_for_party()
        });
        for (id, record) in reads {
            self.take_read(id, record);
        }
        for id in &rested {
            self.long_rest_taken(id);
        }
        !rested.is_empty()
    }

    /// A rest consults each participant's own sync, including off-screen sheets.
    pub fn sync_holds(&self, id: &str) -> Option<&'static str> {
        let sync = self.combat_for(id)?;
        if !sync.enabled {
            return sync
                .pending_changes()
                .then_some("Turn on Combat sync in Party to review the unsent changes.");
        }
        if sync.state() == SyncState::Conflict {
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
        self.linked
            .iter()
            .find(|(_, sheet)| sheet.sync.enabled && sheet.sync.state() == SyncState::Conflict)
            .map(|(owner, _)| *owner)
    }

    pub fn unconfirmed(&self) -> bool {
        self.linked
            .values()
            .any(|sheet| sheet.sync.pending_changes())
    }

    /// A rest or restore is sent once. Its reply cannot follow a campaign switch.
    pub fn sheet_actions(&self) -> impl Iterator<Item = &str> {
        self.linked
            .values()
            .filter(|sheet| sheet.sync.awaiting_action())
            .map(|sheet| sheet.name.as_str())
    }

    /// A normal write on the selected sheet already has a status in Combat sync.
    /// Keep the editor still while its reply is on the way.
    pub fn needs_sheet_review(&self) -> bool {
        let selected = self
            .selected_owner()
            .filter(|_| self.by_hand.form.is_none());
        self.linked.iter().any(|(&owner, sheet)| {
            sheet.sync.pending_changes()
                && (Some(owner) != selected || sheet.sync.state() != SyncState::Pending)
        })
    }

    pub fn pending_sheets(&self) -> impl Iterator<Item = PendingSheet> {
        let mut names = std::collections::HashMap::new();
        for sheet in self
            .linked
            .values()
            .filter(|sheet| sheet.sync.pending_changes())
        {
            *names.entry(&sheet.name).or_insert(0) += 1;
        }
        self.linked.iter().filter_map(move |(&owner, sheet)| {
            let sync = &sheet.sync;
            let edits = sync.sheet_edits()?;
            let (step, advice) = if self.reader.remote_campaign().and_then(|id| id.parse().ok())
                != Some(owner.campaign)
            {
                (
                    SheetStep::Link,
                    "Link the original D&D Beyond campaign to compare these values.",
                )
            } else if !self.connected {
                (
                    SheetStep::Connect,
                    "Connect in Settings to compare these values with the sheet.",
                )
            } else if !owner.available(&self.reader) {
                (
                    SheetStep::Refresh,
                    "This sheet is unavailable. Refresh the party to read it again.",
                )
            } else if !sync.enabled {
                (
                    SheetStep::Start,
                    "Turn on Combat sync for the party to compare the values.",
                )
            } else if sync.read_only() {
                (
                    SheetStep::Open,
                    "This sign-in cannot edit the sheet. Check your permissions on D&D Beyond.",
                )
            } else if sync.state() == SyncState::Conflict {
                (
                    SheetStep::Open,
                    "Choose which values to keep on the Sync tab.",
                )
            } else {
                (
                    SheetStep::Open,
                    "Wait for D&D Beyond to confirm these changes.",
                )
            };
            // Disambiguate the close prompt and accessible actions as well as the row.
            let source = || {
                format!(
                    "D&D Beyond campaign {} · Character {}",
                    owner.campaign, owner.character
                )
            };
            let duplicate = names.get(&sheet.name).is_some_and(|&count| count > 1);
            Some(PendingSheet {
                owner,
                name: if duplicate {
                    format!("{} · {}", sheet.name, source())
                } else {
                    sheet.name.clone()
                },
                values: edits.descriptions(),
                advice,
                step,
            })
        })
    }

    pub(super) fn refresh_sheet_names(&mut self) {
        for member in &self.reader.members {
            if let Some(owner) = SheetOwner::of(&self.reader, &member.id)
                && let Some(sheet) = self.linked.get_mut(&owner)
            {
                sheet.name.clone_from(&member.name);
            }
        }
    }

    pub fn can_open(&self, owner: SheetOwner) -> bool {
        self.connected && owner.available(&self.reader)
    }

    pub fn can_discard(&self, owner: SheetOwner) -> bool {
        self.linked.get(&owner).is_some_and(|sheet| {
            !sheet.sync.busy()
                && (!sheet.sync.enabled || sheet.sync.read_only())
                && sheet.sync.pending_changes()
        })
    }

    pub fn discard_edits(&mut self, owner: SheetOwner) {
        if self.can_discard(owner)
            && let Some(sheet) = self.linked.get_mut(&owner)
        {
            sheet.sync.discard_edits();
            self.discarded.record(DiscardedSheet {
                owner,
                name: sheet.name.clone(),
            });
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sheet_read(&mut self, max_hp: i64, sheet: &serde_json::Value) {
        let owner = self.selected_owner().expect("a selected character");
        self.editor_mut(owner)
            .unwrap()
            .simulate_sheet(owner.character, max_hp, sheet);
    }
}
