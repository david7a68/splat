//! The combat sync of each linked sheet. Selection decides which editor shows, never which
//! sheet gets a reply.
use super::{Health, Party, Stamp};
use crate::auth::Session;
use crate::combat_sync::editor::{Field, SheetValue, Step};
use crate::combat_sync::{
    CombatSync, KEPT_BY_THE_RUN, SheetEdits, SyncState, UNREAD, unfinished,
};
use crate::design::ResultOrder;
use crate::state_context::StateContext;
use serde_json::Value;
use splat::character::EntitySnapshot;
use splat_content::recovery::{Drafts, Kind};
use std::collections::BTreeMap;
use std::sync::Arc;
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

/// Who can change a value of a sheet now. What the page offers and what it writes both ask this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The open fight, on the run page.
    Fight,
    Sheet,
    Nobody(Wait),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Offline,
    SyncOff,
    Reading,
    Fixed(&'static str),
}

pub(super) struct Linked {
    name: String,
    sync: CombatSync,
    /// The DM changed a value here in this visit, so its Undo needs the sheet.
    edited: bool,
    shown: Option<Shown>,
}

/// The last read with the changes that D&D Beyond has not confirmed.
struct Shown {
    read: Arc<EntitySnapshot>,
    values: BTreeMap<String, Value>,
    sheet: EntitySnapshot,
}

/// The value that the DM changes in the open layer. All its steps are one act.
pub(super) struct Editing {
    act: ResultOrder,
    owner: SheetOwner,
    place: (String, String),
    from: (i64, Option<Stamp>),
}

fn health(field: &Field) -> Option<Health> {
    match (field.key(), field.part().as_str()) {
        ("hp", "removedHitPoints") => Some(Health::Hp),
        ("hp", _) => Some(Health::Temp),
        ("death", _) => Some(Health::Death),
        _ => None,
    }
}

/// What the DM did, and the name of its Undo.
fn said(field: &Field, name: &str, to: i64) -> (String, String) {
    let what = field.name();
    let words = match (field, to) {
        (Field::Number(_), _) => format!("Set {what} of {name} to {to}."),
        (Field::Condition(..), 0) => format!("Took {what} off {name}."),
        (Field::Condition(..), _) => format!("Put {what} on {name}."),
        (Field::Inspiration, 0) => format!("Took Inspiration from {name}."),
        (Field::Inspiration, _) => format!("Gave Inspiration to {name}."),
    };
    (words, format!("Undo {what} of {name}"))
}

impl Linked {
    fn new(name: String) -> Self {
        Self {
            name,
            sync: CombatSync::for_party(),
            edited: false,
            shown: None,
        }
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

    /// Who can change the values of this group.
    pub fn hold(&self, owner: SheetOwner, key: &str) -> Hold {
        let sheet = self.reader.sheet(&owner.character.to_string());
        let fights = sheet.is_some_and(|sheet| self.in_fight.contains(&sheet.definition.splat_id));
        if fights && KEPT_BY_THE_RUN.contains(&key) {
            return Hold::Fight;
        }
        let linked = self.linked.get(&owner);
        let ready = linked.filter(|linked| linked.sync.ready());
        Hold::Nobody(match ready {
            _ if !self.connected => Wait::Offline,
            _ if !self.combat_sync() => Wait::SyncOff,
            None => Wait::Reading,
            Some(linked) => match linked.sync.edit_blocker(key) {
                None => return Hold::Sheet,
                Some(why) => Wait::Fixed(why),
            },
        })
    }

    pub fn hold_of(&self, owner: SheetOwner, value: &SheetValue) -> Hold {
        let unread = CombatSync::default();
        let linked = self.linked.get(&owner);
        let sync = linked.map_or(&unread, |linked| &linked.sync);
        match sync.place(value) {
            Some((key, _)) => self.hold(owner, &key),
            // The whole sheet can say why, before the import's pool has a place on it.
            None => match self.hold(owner, "inspiration") {
                Hold::Nobody(wait) if !matches!(wait, Wait::Fixed(_)) => Hold::Nobody(wait),
                _ => Hold::Nobody(Wait::Fixed(UNREAD)),
            },
        }
    }

    /// The numbers of a value as the page shows them, also those of the last fight.
    pub fn steps(&self, owner: SheetOwner, value: &SheetValue) -> Vec<Step> {
        let Some(linked) = self.linked.get(&owner) else {
            return Vec::new();
        };
        let mut steps = linked.sync.steps(value);
        let record = self.sheet(&owner.character.to_string());
        let stamped = record.filter(|record| self.stamp(record.definition.splat_id).is_some());
        if let Some(now) = stamped.map(|record| self.sheet_hp(&BTreeMap::new(), record)) {
            for step in &mut steps {
                step.value = match health(&Field::Number(step.clone())) {
                    Some(Health::Hp) => now.hp.unwrap_or(step.value),
                    Some(Health::Temp) => now.temp,
                    _ => step.value,
                };
            }
        }
        steps
    }

    /// The DM sets a value of the sheet. A fight that ended keeps its other values on the page.
    pub fn set_value(&mut self, owner: SheetOwner, field: &Field, to: i64) {
        if self.hold(owner, field.key()) != Hold::Sheet {
            return;
        }
        let mark = self.mark(owner, field);
        let tonight = mark.and_then(|(member, _)| self.stamp(member));
        let Some(linked) = self.linked.get_mut(&owner) else {
            return;
        };
        let was = (linked.sync.value(field), mark.and_then(|mark| mark.1));
        linked.sync.set(field, to);
        let now = linked.sync.value(field);
        let (Some(from), Some(to)) = (was.0, now) else {
            return;
        };
        if (from, was.1) == (to, tonight) {
            return;
        }
        linked.edited = true;
        self.write_mark(mark.map(|mark| mark.0), field, tonight);
        let place = (field.key().to_owned(), field.part());
        let last = self.editing.take();
        let last = last.filter(|last| last.owner == owner && last.place == place);
        let same = last.filter(|last| self.acts.retract(last.act));
        let from = same.map_or((from, was.1), |last| last.from);
        let act = ResultOrder::step();
        self.editing = Some(Editing {
            act,
            owner,
            place,
            from,
        });
        let (words, undo) = said(field, &self.sheet_name(owner), to);
        let (field, mut seen, mut other) = (field.clone(), (to, tonight), from);
        self.acts
            .swap_at(act, owner.object(), words, undo, move |party| {
                party.swap_value(owner, &field, seen.0, other)?;
                std::mem::swap(&mut seen, &mut other);
                Ok(())
            });
        self.values_moved();
    }

    /// The layer that changed a value closed.
    pub fn end_edit(&mut self) {
        self.editing = None;
    }

    /// The member and the fight or rest after which the sheet has this value.
    fn mark(&self, owner: SheetOwner, field: &Field) -> Option<(Uuid, Option<Stamp>)> {
        let value = health(field)?;
        let sheet = self.reader.sheet(&owner.character.to_string())?;
        let member = sheet.definition.splat_id;
        let set = self.speaks.get(&(member, value)).copied();
        Some((member, set.filter(|_| self.speaks(member, value))))
    }

    fn write_mark(&mut self, member: Option<Uuid>, field: &Field, to: Option<Stamp>) {
        if let (Some(member), Some(value)) = (member, health(field)) {
            match to {
                Some(stamp) => self.speaks.insert((member, value), stamp),
                None => self.speaks.remove(&(member, value)),
            };
        }
    }

    /// An Undo or Redo of `set_value`: the sheet gets its other value, and the page its source.
    fn swap_value(
        &mut self,
        owner: SheetOwner,
        field: &Field,
        seen: i64,
        (to, stamp): (i64, Option<Stamp>),
    ) -> Result<(), String> {
        let name = self.sheet_name(owner);
        let what = field.name();
        let hold = self.hold(owner, field.key());
        let linked = self.linked.get_mut(&owner);
        let linked = linked.ok_or_else(|| format!("{name}’s sheet is not here."))?;
        if hold == Hold::Fight {
            return Err(format!("The open fight holds {name}’s {what} now."));
        }
        if linked.sync.value(field) != Some(seen) {
            return Err(format!("{name}’s {what} changed since then."));
        }
        // An unsent change goes back here. A sent one goes to D&D Beyond again.
        match hold {
            Hold::Nobody(Wait::Fixed(why)) => return Err(why.to_owned()),
            Hold::Nobody(_) if linked.sync.is_sent(field) => {
                let first = "Connect and turn on Combat sync first.";
                return Err(format!("{first} D&D Beyond has this value of {name}."));
            }
            _ => linked.sync.set(field, to),
        }
        let mark = self.mark(owner, field);
        self.write_mark(mark.map(|mark| mark.0), field, stamp);
        self.end_edit();
        self.values_moved();
        Ok(())
    }

    fn values_moved(&mut self) {
        self.show_edits();
        self.reader.glances_changed();
        self.carry_old = true;
    }

    /// The pages show each change of the DM at once, before D&D Beyond confirms it.
    pub(super) fn show_edits(&mut self) {
        let mut moved = false;
        for (owner, linked) in &mut self.linked {
            let id = owner.character.to_string();
            let here = SheetOwner::of(&self.reader, &id) == Some(*owner) && linked.sync.dirty();
            let Some(read) = self.reader.sheets.get(&id).filter(|_| here) else {
                moved |= linked.shown.take().is_some();
                continue;
            };
            let same = linked.shown.as_ref().is_some_and(|shown| {
                Arc::ptr_eq(&shown.read, read) && shown.values == *linked.sync.values()
            });
            if !same {
                moved = true;
                linked.shown = Some(Shown {
                    read: read.clone(),
                    values: linked.sync.values().clone(),
                    sheet: linked.sync.with_edits(read),
                });
            }
        }
        if moved {
            self.reader.glances_changed();
        }
    }

    pub(super) fn with_edits(&self, id: &str) -> Option<&EntitySnapshot> {
        let owner = SheetOwner::of(&self.reader, id)?;
        Some(&self.linked.get(&owner)?.shown.as_ref()?.sheet)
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
            chosen || sheet.edited || sync.retain_for_party()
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
                "Open the sheet to choose which values to keep."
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
