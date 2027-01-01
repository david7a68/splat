//! The combat sync of each linked sheet. Selection decides which editor shows, never which
//! sheet gets a reply.
use super::{Health, Own, Party};
use crate::auth::Session;
use crate::combat_sync::editor::{Field, SheetValue, Step};
use crate::combat_sync::{
    CombatSync, KEPT_BY_THE_RUN, READ_ONLY, SheetEdits, SyncState, UNREAD, unfinished,
};
use crate::design::{HasUndo, ResultOrder, acts::Redo};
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
    pub(super) fn of(reader: &crate::party_sync::Reader, id: &str) -> Option<Self> {
        Some(Self {
            local: reader.local_scope()?,
            campaign: reader.remote_campaign()?.parse().ok()?,
            character: id.parse().ok()?,
        })
    }

    pub(super) fn object(self) -> String {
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
    /// Splat keeps its own number until the sheet can have one.
    Splat(Wait),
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
    /// What the page named as the source before the values that D&D Beyond has not confirmed.
    before: Sources,
    shown: Option<Shown>,
}

/// The last read with the changes that D&D Beyond has not confirmed.
struct Shown {
    read: Arc<EntitySnapshot>,
    values: BTreeMap<String, Value>,
    sheet: EntitySnapshot,
}

/// What the DM changed in the open layer. All of it is one act.
pub(super) struct Editing {
    act: ResultOrder,
    layer: String,
    changes: Vec<Change>,
}

/// A value as the page has it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct At {
    /// The number of the sheet. Zero when Splat holds the value itself.
    value: i64,
    /// A count is what is left of its limit, else what is spent. Another limit is another meaning.
    limit: Option<i64>,
    /// What the DM set on this page for it.
    source: Option<Own>,
}

impl At {
    pub(super) fn own(source: Option<Own>) -> Self {
        Self {
            value: 0,
            limit: None,
            source,
        }
    }
}

type Sources = BTreeMap<Health, (Uuid, Option<Own>)>;

/// Where a value of the page is.
#[derive(Clone)]
pub(super) enum Place {
    Sheet(SheetOwner, Field),
    /// Splat has it, and no sheet.
    Own(Uuid, Health),
}

#[derive(Clone)]
struct Change {
    place: Place,
    was: At,
    now: At,
    /// What gave the member HP last, for a value that Splat has: a later event ends the act.
    after: Option<(Uuid, Own)>,
}

impl Place {
    fn id(&self) -> String {
        match self {
            Self::Sheet(owner, field) => {
                format!("{}/{}/{}", owner.object(), field.key(), field.part())
            }
            Self::Own(member, value) => format!("{member}/{value:?}"),
        }
    }

    /// The layer that changes this value.
    fn layer(&self) -> String {
        let (owner, field) = match self {
            Self::Sheet(owner, field) => (owner.object(), field),
            Self::Own(member, _) => return member.to_string(),
        };
        match field.key() {
            "hp" | "hp_bonus" | "death" => format!("{owner}/life"),
            key @ ("slots" | "pact") => format!("{owner}/{key}/{}", field.part()),
            key => format!("{owner}/{key}"),
        }
    }

    /// The part of the page that says where the number of the sheet is from.
    fn source(&self) -> Option<Health> {
        match self {
            Self::Sheet(_, field) => health(field),
            Self::Own(..) => None,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Sheet(_, field) => field.name(),
            Self::Own(_, value) => value.name(),
        }
    }
}

impl Health {
    fn unsent(self, sync: &CombatSync) -> bool {
        let (key, parts): (_, &[_]) = match self {
            Self::Hp => ("hp", &["removedHitPoints"]),
            Self::Temp => ("hp", &["temporaryHitPoints"]),
            Self::Death => ("death", &["successCount", "failCount"]),
        };
        parts.iter().any(|part| !sync.is_sent(key, part))
    }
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
fn said(changes: &[Change], name: &str) -> (String, String) {
    let [Change { place, now, .. }] = changes else {
        let names: Vec<_> = changes.iter().map(|change| change.place.name()).collect();
        let what = match names.as_slice() {
            [first, last] => format!("{first} and {last}"),
            _ => format!("{} values", names.len()),
        };
        return (
            format!("Changed {what} of {name}."),
            format!("Undo {what} of {name}"),
        );
    };
    let (what, to) = (place.name(), now.value);
    let undo = format!("Undo {what} of {name}");
    let field = match (place, now.source.and_then(|own| own.value)) {
        (Place::Sheet(_, field), _) => field,
        (Place::Own(..), Some(to)) => return (format!("Set {what} of {name} to {to}."), undo),
        (Place::Own(..), None) => return (format!("{name} has the sheet’s {what}."), undo),
    };
    let words = match (field, to) {
        (Field::Number(_), _) => format!("Set {what} of {name} to {to}."),
        (Field::Condition(..), 0) => format!("Took {what} off {name}."),
        (Field::Condition(4, _), _) => format!("Set {what} of {name} to level {to}."),
        (Field::Condition(..), _) => format!("Put {what} on {name}."),
        (Field::Inspiration, 0) => format!("Took Inspiration from {name}."),
        (Field::Inspiration, _) => format!("Gave Inspiration to {name}."),
    };
    (words, undo)
}

impl Linked {
    fn new(name: String) -> Self {
        Self {
            name,
            sync: CombatSync::for_party(),
            edited: false,
            before: Sources::new(),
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
    before: Sources,
}

const RESUME_SYNC: &str = "Turn on Combat sync in Party to review the unsent changes.";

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
            if self.restore_edits(owner, draft.name, draft.edits)
                && let Some(sheet) = self.linked.get_mut(&owner)
            {
                sheet.before = draft.before;
            }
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
                before: sheet.before.clone(),
            }));
        }
        checkpoint.changes(drafts, !edits.is_empty(), || edits);
    }

    fn restore_edits(&mut self, owner: SheetOwner, name: String, edits: SheetEdits) -> bool {
        let sheet = self.linked.entry(owner);
        let sheet = sheet.or_insert_with(|| Linked::new(name));
        let free = !sheet.sync.pending_changes();
        if free {
            self.resting = None;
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
        self.resting = None;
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
            Some((key, _)) => match (self.hold(owner, &key), value) {
                (Hold::Nobody(wait @ (Wait::Offline | Wait::SyncOff)), SheetValue::Life) => {
                    Hold::Splat(wait)
                }
                (hold, _) => hold,
            },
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
        let stamped = record.filter(|record| {
            let member = record.definition.splat_id;
            self.story().holds(member) || self.splat_only(member)
        });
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

    /// The slots and uses that the import has no pool for, so only the sheet's own counts have them.
    pub fn other_pools(&self, id: &str) -> Vec<Step> {
        let unread = CombatSync::default();
        let sync = self.combat_for(id).unwrap_or(&unread);
        let record = self.sheet(id);
        record.map_or_else(Vec::new, |record| sync.other_pools(record))
    }

    /// The DM sets a value of the sheet. A fight that ended keeps its other values on the page.
    pub fn set_value(&mut self, owner: SheetOwner, field: &Field, to: i64) {
        if self.hold(owner, field.key()) != Hold::Sheet {
            return;
        }
        let member = health(field).and_then(|_| self.member(owner));
        let to = At {
            value: to,
            ..At::own(member.and_then(|member| self.sheet_own(member)))
        };
        self.change(Place::Sheet(owner, field.clone()), to);
    }

    /// Splat's own HP goes to the sheet.
    pub fn send_own(&mut self, owner: SheetOwner) {
        for step in self.steps(owner, &SheetValue::Life) {
            let field = Field::Number(step.clone());
            let of = health(&field).zip(self.member(owner));
            let own = of.and_then(|(value, member)| self.own(member, value));
            if own.is_some_and(|own| own.value.is_some()) {
                self.set_value(owner, &field, step.value);
            }
        }
        self.end_edit();
    }

    /// The DM changes a value in the open layer.
    pub(super) fn change(&mut self, place: Place, to: At) {
        let Some(was) = self.at(&place) else {
            return;
        };
        let layer = place.layer();
        // A value that changed outside this layer is not the DM's to take back, so it ends the act.
        let same = self.editing.as_ref().is_some_and(|last| {
            last.layer == layer && last.changes.iter().all(|one| self.stands(one))
        });
        self.put(&place, to);
        let now = self.at(&place).unwrap_or(was);
        if was == now {
            return;
        }
        if let Place::Sheet(owner, _) = &place
            && let Some(linked) = self.linked.get_mut(owner)
        {
            linked.edited = true;
        }
        let last = self.editing.take().filter(|_| same);
        let last = last.filter(|last| self.acts.retract(&[last.act]));
        let mut changes = last.map_or_else(Vec::new, |last| last.changes);
        let (object, name) = self.object_of(&place);
        // The two death saves have one source, which goes back to the one from before the act.
        let shared = changes.iter().find(|one| {
            let source = place.source();
            source.is_some() && one.place.source() == source
        });
        let source = shared.map_or(was.source, |one| one.was.source);
        let was = At { source, ..was };
        match changes.iter_mut().find(|one| one.place.id() == place.id()) {
            Some(one) => one.now = now,
            None => changes.push(Change {
                after: self.event_of(&place),
                place,
                was,
                now,
            }),
        }
        changes.retain(|one| one.was != one.now);
        if !changes.is_empty() {
            let act = ResultOrder::step(HasUndo::Now);
            let (words, undo) = said(&changes, &name);
            self.editing = Some(Editing {
                act,
                layer,
                changes: changes.clone(),
            });
            self.acts
                .swap_at(act, object, words, undo, Redo::NoWords, move |party| {
                    party.swap_values(&changes)?;
                    for one in &mut changes {
                        std::mem::swap(&mut one.was, &mut one.now);
                    }
                    Ok(())
                });
        }
        self.values_moved();
    }

    /// The layer that changed a value closed.
    pub fn end_edit(&mut self) {
        self.editing = None;
    }

    fn member(&self, owner: SheetOwner) -> Option<Uuid> {
        let sheet = self.reader.sheet(&owner.character.to_string())?;
        Some(sheet.definition.splat_id)
    }

    /// The object of the acts and the name of the character.
    fn object_of(&self, place: &Place) -> (String, String) {
        match place {
            Place::Sheet(owner, _) => (owner.object(), self.sheet_name(*owner)),
            Place::Own(member, _) => (self.own_object(*member), self.name_of(*member)),
        }
    }

    fn event_of(&self, place: &Place) -> Option<(Uuid, Own)> {
        match place {
            Place::Sheet(..) => None,
            Place::Own(member, _) => Some((*member, self.story().own(*member, None))),
        }
    }

    /// Nothing changed the value since the DM did.
    fn stands(&self, one: &Change) -> bool {
        let last = |(member, own): &(Uuid, Own)| self.story().counts(*member, own);
        self.at(&one.place) == Some(one.now) && one.after.as_ref().is_none_or(last)
    }

    /// The source is what the DM set, also when it does not count now: an Undo puts it back.
    fn at(&self, place: &Place) -> Option<At> {
        let (owner, field) = match place {
            Place::Sheet(owner, field) => (*owner, field),
            Place::Own(member, value) => {
                return Some(At::own(self.own_record(*member, *value)));
            }
        };
        let value = self.linked.get(&owner)?.sync.value(field)?;
        let source = health(field).and_then(|health| self.own_record(self.member(owner)?, health));
        Some(At {
            value,
            limit: self.linked.get(&owner)?.sync.limit(field),
            source,
        })
    }

    /// The sheet gets the value, and the page its source.
    fn put(&mut self, place: &Place, At { value, source, .. }: At) {
        let from = self.at(place).and_then(|at| at.source);
        let (owner, field) = match place {
            Place::Sheet(owner, field) => (*owner, field),
            Place::Own(member, value) => {
                self.write_own(*member, *value, source);
                return;
            }
        };
        let member = self.member(owner);
        let Some(linked) = self.linked.get_mut(&owner) else {
            return;
        };
        let health = member.zip(health(field));
        if let Some((member, health)) = health
            && !health.unsent(&linked.sync)
        {
            linked.before.insert(health, (member, from));
        }
        linked.sync.set(field, value);
        let source = health.map(|(member, health)| (health, (member, source)));
        self.swap_sources(source.into_iter().collect());
    }

    /// Gives the values these sources, and returns the ones that they had.
    fn swap_sources(&mut self, sources: Sources) -> Sources {
        let swap = |(health, (member, source))| {
            let was = self.write_own(member, health, source);
            (health, (member, was))
        };
        sources.into_iter().map(swap).collect()
    }

    /// An Undo or Redo of `change`: each place gets its other value, and the page its source.
    fn swap_values(&mut self, changes: &[Change]) -> Result<(), String> {
        for one in changes {
            let Change { place, now, .. } = one;
            let ((_, name), what) = (self.object_of(place), place.name());
            let hold = match place {
                Place::Sheet(owner, field) => self.hold(*owner, field.key()),
                Place::Own(member, _) if self.in_fight(*member) => Hold::Fight,
                Place::Own(..) => Hold::Sheet,
            };
            if hold == Hold::Fight {
                return Err(format!("The open fight holds {name}’s {what} now."));
            }
            let same = |at: &At| match place {
                Place::Sheet(..) => at.value == now.value,
                Place::Own(..) => self.stands(one),
            };
            let Some(at) = self.at(place).filter(same) else {
                return Err(format!("{name}’s {what} changed since then."));
            };
            if at.limit != now.limit {
                let why = format!("{name}’s sheet has another limit for {what} now.");
                return Err(why);
            }
            // An unsent change goes back here. A sent one goes to D&D Beyond again.
            match hold {
                Hold::Nobody(Wait::Fixed(why)) => return Err(why.to_owned()),
                Hold::Nobody(_) if self.is_sent(place) => {
                    let first = "Connect and turn on Combat sync first.";
                    return Err(format!("{first} D&D Beyond has this value of {name}."));
                }
                _ => {}
            }
        }
        for one in changes {
            self.put(&one.place, one.was);
        }
        self.end_edit();
        self.values_moved();
        Ok(())
    }

    fn is_sent(&self, place: &Place) -> bool {
        let Place::Sheet(owner, field) = place else {
            return true;
        };
        let linked = self.linked.get(owner);
        linked.is_some_and(|linked| linked.sync.is_sent(field.key(), &field.part()))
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
        self.resting = None;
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
            let before = (sync.enabled, sync.busy());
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
            let keep = chosen || sheet.edited || sync.retain_for_party();
            // Starting or finishing a read can block or allow a rest without changing a value.
            // A reply followed by another request keeps the sheet busy throughout.
            if !keep || before != (sync.enabled, sync.busy()) {
                self.resting = None;
            }
            keep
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
        if sync.read_only() {
            Some(READ_ONLY)
        } else if !sync.enabled {
            sync.pending_changes().then_some(RESUME_SYNC)
        } else if sync.ready() {
            sync.action_blocker()
        } else {
            sync.has_work()
                .then_some("Wait for the current sheet read.")
        }
    }

    /// The D&D Beyond campaign to send this rest to, or why this sheet cannot take it.
    pub fn rest_destination(&self, id: &str) -> Result<&str, &'static str> {
        let sheet = self.sheet(id).ok_or("Splat has not read it yet.")?;
        if sheet.source.raw["canEdit"] == false {
            return Err(READ_ONLY);
        }
        match self.sync_holds(id) {
            Some(why) => Err(why),
            None => Ok(&sheet.source.campaign_id),
        }
    }

    /// For display, one ready sheet answers for the party. Sending checks each sheet again.
    pub fn can_rest(&mut self) -> bool {
        let key = (self.reader.revision.revision(), self.reader.sheets.len());
        let ready = |member: &crate::party_sync::Member| self.rest_destination(&member.id).is_ok();
        if let Some((seen, at)) = self.resting
            && seen == key
        {
            return at.is_some_and(|at| ready(&self.reader.members[at]));
        }
        let at = self.reader.members.iter().position(ready);
        self.resting = Some((key, at));
        at.is_some()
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
        // A missing cache entry says nothing about membership until a roster has arrived.
        let roster = std::cell::LazyCell::new(|| {
            self.reader
                .members
                .iter()
                .map(|m| m.id.as_str())
                .collect::<std::collections::BTreeSet<_>>()
        });
        self.linked.iter().filter_map(move |(&owner, sheet)| {
            let sync = &sheet.sync;
            let values = sync.unsent_lines()?;
            let advice = if campaign != Some(owner.campaign) {
                "Link the original D&D Beyond campaign to compare these values."
            } else if !self.connected {
                "Connect to D&D Beyond in Settings to review the unsent changes."
            } else if !owner.available(&self.reader) {
                let missing = self.reader.has_roster()
                    && !roster.contains(owner.character.to_string().as_str());
                if missing {
                    "This character is no longer in this party. Check the campaign on D&D Beyond."
                } else {
                    "Choose Refresh party to read this sheet."
                }
            } else if !self.combat_sync() {
                RESUME_SYNC
            } else if sync.read_only() {
                "This sign-in cannot edit the sheet. Check your permissions on D&D Beyond."
            } else if sync.state() == SyncState::Conflict {
                "Open the sheet to choose which values to keep."
            } else {
                "Wait for D&D Beyond to confirm these changes."
            };
            Some(PendingSheet {
                owner,
                values,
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

    /// The page says again what it said before the values. Undo puts them back as unsent changes,
    /// which the next read compares.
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
        let unsent = sheet.before.iter();
        let unsent = unsent.filter(|(health, _)| health.unsent(&sheet.sync));
        let before: Sources = unsent.map(|(health, source)| (*health, *source)).collect();
        sheet.sync.discard_edits();
        let sources = self.swap_sources(before.clone());
        self.end_edit();
        self.values_moved();
        let words = format!("Discarded unsent sheet changes for “{name}”.");
        let undo = format!("Undo discard {name}");
        self.acts.done(owner.object(), words, undo, move |party| {
            let restored = party.restore_edits(owner, name.clone(), edits.clone());
            if !restored {
                return Err(format!("{name} has other unsent changes."));
            }
            if let Some(sheet) = party.linked.get_mut(&owner) {
                sheet.before.extend(before.clone());
            }
            party.swap_sources(sources.clone());
            party.values_moved();
            Ok(())
        });
    }

    /// D&D Beyond refuses what the current sheet sends.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_send_error(&mut self, error: &str) {
        let owner = self.selected_owner().expect("a selected character");
        self.resting = None;
        let linked = self.linked.get_mut(&owner).expect("its sheet");
        linked.sync.simulate_failure(error);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sheet_read(&mut self, max_hp: i64, sheet: &serde_json::Value) {
        let owner = self.selected_owner().expect("a selected character");
        self.editor_mut(owner)
            .unwrap()
            .simulate_sheet(owner.character, max_hp, sheet);
    }
}
