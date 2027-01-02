//! A creature or a party member that joins the fight by hand.
use super::arrivals::BlankInitiative;
use super::command::{ENDED, Joins};
use super::{Command, Field, FocusTarget, GroupMember, Phase, Run, RunGroup, grouped_number};
use crate::design::memo::Revised;
use crate::matching::{NameList, choices::Found};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    Entry,
    encounter_group::MAX_COUNT,
    overrides::{Base, Change, MAX_NAME, Overrides},
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

const DEFAULT_SIDE: &str = "enemies";
const MAX_HP: i64 = 1_000_000;
const MAX_AC: i64 = 1000;

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunCreature {
    pub entry: Arc<Entry>,
    pub npc_stat: Option<Entry>,
    pub file: Option<crate::library::FileClue>,
    pub lower: String,
    pub detail: String,
}

impl RunCreature {
    pub fn choice_name(&self) -> String {
        crate::library::presentation::list_subtitle(&self.entry.name, self.file.as_deref())
    }

    fn member_file(&self) -> Option<String> {
        self.file.as_deref().map(str::to_owned)
    }

    fn base(&self, side: &str) -> Base {
        Base::of(self.npc_stat.as_ref().unwrap_or(&self.entry), side)
    }

    pub fn definition(&self) -> Arc<Entry> {
        match &self.npc_stat {
            Some(stat) => Arc::new(crate::world::npc_definition(
                stat.clone(),
                &self.entry.name,
                self.entry.id,
            )),
            None => Arc::clone(&self.entry),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalFocus {
    Group(uuid::Uuid),
    Hp,
}

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdHoc {
    pub(crate) arrival: Option<uuid::Uuid>,
    pub(crate) npc: Option<Uuid>,
    pub query: String,
    pub picked: Option<Arc<RunCreature>>,
    pub count: String,
    pub hp: String,
    pub ac: String,
    pub total: String,
    pub side: Option<String>,
}

#[derive(Clone, Default)]
pub(super) enum ArrivalInput {
    #[default]
    None,
    Totals(Vec<(Uuid, String)>),
    Creature(Box<AdHoc>),
}

#[derive(Default)]
pub struct RunCreatures {
    rows: Revised<Vec<Arc<RunCreature>>>,
    names: NameList,
    places: HashMap<uuid::Uuid, usize>,
}

impl RunCreatures {
    pub(crate) fn new(mut rows: Vec<Arc<RunCreature>>) -> Self {
        rows.sort_by(|a, b| a.lower.cmp(&b.lower));
        let names = NameList::new(rows.iter().map(|row| row.lower.as_str()));
        let places = rows.iter().enumerate();
        let places = places.map(|(at, row)| (row.entry.id, at)).collect();
        Self {
            rows: Revised::new(rows),
            names,
            places,
        }
    }

    pub fn rows(&self) -> &Revised<Vec<Arc<RunCreature>>> {
        &self.rows
    }

    pub fn get(&self, id: uuid::Uuid) -> Option<&Arc<RunCreature>> {
        self.rows.get(*self.places.get(&id)?)
    }

    /// The exact name first, then names that start with the words.
    pub(super) fn find(&self, words: &str) -> Found {
        Found::prefixes_first(&self.names, words)
    }

    pub(super) fn position(&self, found: &Found, id: uuid::Uuid) -> Option<usize> {
        found.row_of(*self.places.get(&id)?)
    }
}

struct Checked {
    count: u64,
    hp: Option<i64>,
    ac: Option<i64>,
    overrides: Overrides,
}

fn one_group(
    id: uuid::Uuid,
    side: &str,
    name: String,
    (entry, count, overrides): (Arc<Entry>, u64, Overrides),
    file: Option<String>,
) -> Arc<RunGroup> {
    let member = GroupMember {
        file,
        entry,
        count,
        overrides,
    };
    Arc::new(RunGroup {
        side: side.to_owned(),
        members: vec![member],
        ..RunGroup::empty(id, String::new(), name)
    })
}

fn number_in(
    text: &str,
    what: &str,
    range: std::ops::RangeInclusive<i64>,
) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse()
        .ok()
        .filter(|number| range.contains(number))
        .map(Some)
        .ok_or_else(|| format!("{what} must be from {} to {}.", range.start(), range.end()))
}

pub fn hit_points(text: &str) -> Result<Option<i64>, String> {
    number_in(text, "HP", 1..=MAX_HP)
}

pub fn armor_class(text: &str) -> Result<Option<i64>, String> {
    number_in(text, "AC", 0..=MAX_AC)
}

fn made_up_entry(name: &str, hp: i64, ac: Option<i64>) -> Entry {
    let stat = |value: i64| {
        let mut block = Mapping::new();
        block.insert("value".into(), value.into());
        Value::Mapping(block)
    };
    let mut stats = Mapping::new();
    stats.insert("max_hp".into(), stat(hp));
    stats.insert("initiative".into(), stat(0));
    if let Some(ac) = ac {
        stats.insert("armor_class".into(), stat(ac));
    }
    let mut fields = Mapping::new();
    fields.insert("splat_schema".into(), 2.into());
    fields.insert("splat_creature".into(), Value::Mapping(Mapping::new()));
    fields.insert("splat_stats".into(), Value::Mapping(stats));
    Entry::from(splat::content::EntryData {
        path: splat_combat::encounter_run::MADE_UP.into(),
        id: crate::hermetic::new_uuid(),
        key: None,
        name: name.to_owned(),
        kind: "creature".into(),
        fields: fields.into(),
        body: Default::default(),
        body_line: 1,
        inventory: Vec::new(),
        inventory_containers: Vec::new(),
        flags: Vec::new(),
        copy: false,
    })
}

impl AdHoc {
    pub fn has_input(&self) -> bool {
        self.picked.is_some() || !self.query.is_empty() || self.has_overrides()
    }

    // An unchanged draft must still match the arriving row after Redo, even
    // across a crash before the next checkpoint. Only a new edit gets a new ID.
    fn detach_edit(&mut self, original: &Self) {
        if self.arrival == original.arrival && *self != *original {
            self.arrival = None;
        }
    }

    pub(super) fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        editor: &splat_content::recovery::Editor,
        key: String,
        run: &super::State,
        saved: bool,
    ) {
        let (claim, pending) = drafts.claim::<Self>(editor, key);
        if !self.has_input()
            && let Some(form) = pending
            && !run.participants.iter().any(|p| {
                p.added_from
                    .as_ref()
                    .is_some_and(|from| Some(from.group_id) == form.arrival)
            })
        {
            *self = form;
        }
        if self.has_input() {
            self.arrival.get_or_insert_with(crate::hermetic::new_uuid);
            claim.update(drafts, self);
        } else if saved {
            claim.resolved(drafts);
        }
    }

    pub fn side(&self) -> &str {
        self.side.as_deref().unwrap_or(DEFAULT_SIDE)
    }

    pub fn reset_overrides(&mut self) {
        *self = Self {
            arrival: self.arrival,
            npc: self.npc,
            query: std::mem::take(&mut self.query),
            picked: self.picked.take(),
            ..Self::default()
        };
    }

    pub fn has_overrides(&self) -> bool {
        self.side.is_some()
            || [&self.count, &self.hp, &self.ac, &self.total]
                .iter()
                .any(|s| !s.is_empty())
    }

    fn name(&self) -> &str {
        let picked = self.picked.as_ref();
        picked.map_or(self.query.trim(), |creature| &creature.entry.name)
    }

    fn checked(&self, base: Option<&Base>) -> Result<Checked, String> {
        let count = number_in(&self.count, "Count", 1..=MAX_COUNT as i64)?.unwrap_or(1) as u64;
        let (hp, ac) = (hit_points(&self.hp)?, armor_class(&self.ac)?);
        let name = self.name();
        let mut overrides = Overrides::default();
        if let (Some(creature), Some(base)) = (&self.picked, base) {
            if hp.or(base.max_hp).is_none() {
                return Err(format!("{name} has no maximum HP. Type its HP here."));
            }
            let change = |typed: Option<i64>, was: Option<i64>| {
                typed.filter(|_| typed != was).map(Change::Set)
            };
            overrides.name = creature.npc_stat.as_ref().map(|_| name.to_owned());
            overrides.max_hp = change(hp, base.max_hp);
            overrides.armor_class = change(ac, base.armor_class);
        } else if name.is_empty() {
            return Err("Find or name a creature first.".into());
        } else if name.chars().count() > MAX_NAME {
            return Err(format!("Use at most {MAX_NAME} characters for the name."));
        } else if hp.is_none() {
            return Err("Type its HP. A creature made up here has no stat block.".into());
        }
        Ok(Checked {
            count,
            hp,
            ac,
            overrides,
        })
    }

    fn group(&self, checked: Checked) -> Arc<RunGroup> {
        let name = self.name().to_owned();
        let entry = match &self.picked {
            Some(creature) => creature.definition(),
            None => {
                let entry = made_up_entry(&name, checked.hp.unwrap_or(1), checked.ac);
                Arc::new(match self.npc {
                    Some(id) => crate::world::npc_definition(entry, &name, id),
                    None => entry,
                })
            }
        };
        let id = self.arrival.unwrap_or_else(crate::hermetic::new_uuid);
        let member = (entry, checked.count, checked.overrides);
        let file = self.picked.as_ref().and_then(|row| row.member_file());
        one_group(id, self.side(), name, member, file)
    }
}

/// The World notes already in one roster, group or fight. Check an entire
/// addition before changing any rows, including other members of the group.
pub(crate) struct Npcs {
    ids: HashSet<Uuid>,
    place: &'static str,
}

impl Npcs {
    pub(crate) fn group() -> Self {
        Self {
            ids: HashSet::new(),
            place: "group",
        }
    }

    pub(crate) fn roster(ids: impl IntoIterator<Item = Uuid>) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            place: "roster",
        }
    }

    pub(super) fn fight(ids: impl IntoIterator<Item = Uuid>) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            place: "fight",
        }
    }

    pub(crate) fn add(&mut self, id: Uuid, name: &str, count: u64) -> Result<(), String> {
        if count != 1 {
            return Err(format!(
                "Set the count for {name} to 1. An NPC can join only once."
            ));
        }
        if !self.ids.insert(id) {
            return Err(format!("{name} is already in this {}.", self.place));
        }
        Ok(())
    }

    pub(crate) fn add_group(&mut self, group: &RunGroup) -> Result<(), String> {
        for member in &group.members {
            if let Some(id) = crate::world::run_npc_id(&member.entry) {
                let name = member.overrides.name.as_ref().unwrap_or(&member.entry.name);
                self.add(id, name, member.count)?;
            }
        }
        Ok(())
    }
}

impl Run {
    pub fn takes_arrivals(&self) -> bool {
        !matches!(self.state.phase, Phase::Ended { .. })
    }

    pub fn show_arrivals(&mut self) {
        self.page.show(super::Panel::Groups);
        self.page.wants_side_closed = true;
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Hp));
    }

    pub fn pick_creature(&mut self, id: uuid::Uuid) {
        if let Some((index, _)) = self.arrivals_in_run().get(&id) {
            self.select_arrival(*index);
            return;
        }
        self.ad_hoc.npc = None;
        self.ad_hoc.picked = self.creatures.get(id).cloned();
        self.ad_hoc.query.clear();
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Hp));
    }

    pub fn close_arrivals(&mut self) {
        self.page.show(super::Panel::Reference);
        self.page.focus = (self.state.phase == Phase::Running).then_some(FocusTarget::Amount);
    }

    pub fn made_up(&mut self, name: &str) {
        self.ad_hoc.npc = None;
        self.ad_hoc.picked = None;
        self.ad_hoc.query = name.to_owned();
        self.show_arrivals();
    }

    fn npcs(&self) -> Npcs {
        Npcs::fight(self.arrivals_in_run().into_keys())
    }

    pub(super) fn check_people(&self, group: &RunGroup) -> Result<(), String> {
        self.npcs().add_group(group)
    }

    pub fn add_to_fight_reason(&self, stat_block: &Entry) -> Option<String> {
        if !self.takes_arrivals() {
            return Some(ENDED.to_owned());
        }
        let base = Base::of(stat_block, DEFAULT_SIDE);
        values_missing(&base.name, base.max_hp, base.initiative_bonus)
    }

    pub fn add_entry_to_fight(
        &mut self,
        stat_block: Arc<Entry>,
        npc: Option<&Entry>,
        file: Option<String>,
    ) -> Result<(), String> {
        if let Some(reason) = self.add_to_fight_reason(&stat_block) {
            return Err(reason);
        }
        let (group, joins) = match npc {
            Some(npc) => {
                let group = crate::world::npc_group(npc, &stat_block, DEFAULT_SIDE);
                (group, Joins::Group)
            }
            None => {
                let name = Base::of(&stat_block, DEFAULT_SIDE).name;
                let member = (stat_block, 1, Overrides::default());
                let id = crate::hermetic::new_uuid();
                (
                    one_group(id, DEFAULT_SIDE, name, member, file),
                    Joins::Creature,
                )
            }
        };
        self.apply(Command::Join(group, None, joins))
    }

    /// The name and the changes of one more creature like this row. A maximum that the DM typed in
    /// the row is one of the changes. Rolled HP is not.
    pub fn one_more(&self, index: usize) -> Result<(String, Overrides), String> {
        if !self.takes_arrivals() {
            return Err(ENDED.to_owned());
        }
        let row = self.rows().get(index).ok_or("This creature is gone.")?;
        if let Some(id) = crate::world::run_npc_id(&row.definition) {
            self.npcs().add(id, &row.name, 1)?;
        }
        let changes = row.changes.as_ref();
        let mut changes = changes.map_or_else(Overrides::default, |it| it.overrides.clone());
        let base = Base::of(&row.definition, &row.side);
        let starts = changes.resolve(&base)?;
        let own = row.max_hp.filter(|_| row.max_hp != starts.max_hp);
        if let Some(own) = own.filter(|_| row.hp_by != super::start::HpBy::Rolled) {
            changes.max_hp = Some(Change::Set(own));
        }
        let max_hp = row.max_hp.or(starts.max_hp);
        match values_missing(&starts.name, max_hp, starts.initiative_bonus) {
            Some(reason) => Err(reason),
            None => Ok((starts.name, changes)),
        }
    }

    pub fn add_one_more(&mut self, index: usize) {
        let (name, changes) = match self.one_more(index) {
            Ok(more) => more,
            Err(reason) => return self.error = Some(reason),
        };
        let row = &self.rows()[index];
        let member = (Arc::clone(&row.definition), 1, changes);
        let file = self
            .creatures
            .get(row.definition.id)
            .and_then(|row| row.member_file());
        let group = one_group(crate::hermetic::new_uuid(), &row.side, name, member, file);
        self.run_command(Command::Join(group, None, Joins::Creature));
    }

    pub fn sides_to_join(&self) -> Vec<String> {
        let mut sides = self.side_names();
        sides.retain(|side| side != DEFAULT_SIDE);
        sides.insert(0, DEFAULT_SIDE.to_owned());
        sides
    }
}

/// What a creature needs before one press can add it.
fn values_missing(name: &str, max_hp: Option<i64>, bonus: Option<i64>) -> Option<String> {
    let (what, act) = match (max_hp, bonus) {
        (None, _) => ("maximum HP", "type its HP"),
        (_, None) => ("initiative bonus", "type a total"),
        _ => return None,
    };
    Some(format!(
        "{name} has no {what}. Find it in Add to fight, and {act}."
    ))
}

pub struct CreatureAdd {
    pub label: String,
    pub blank: BlankInitiative,
    ready: Result<(Checked, Option<i64>), String>,
    pub hp_hint: String,
    pub ac_hint: String,
}

impl CreatureAdd {
    pub fn blocked(&self) -> Option<String> {
        self.ready.as_ref().err().cloned()
    }
}

impl Run {
    pub fn creature_add(&self) -> CreatureAdd {
        let form = &self.ad_hoc;
        let base = form.picked.as_ref().map(|picked| picked.base(form.side()));
        let shown = |value: Option<i64>, none: &str| {
            value.map_or_else(|| none.to_owned(), |value| value.to_string())
        };
        let bonus = base.as_ref().map_or(Some(0), |base| base.initiative_bonus);
        let blank = self.blank_initiative(form.side(), bonus);
        let ready = if self.takes_arrivals() {
            form.checked(base.as_ref()).and_then(|checked| {
                let person = form.picked.as_ref().filter(|row| row.npc_stat.is_some());
                if let Some(id) = person.map(|row| row.entry.id).or(form.npc) {
                    self.npcs().add(id, form.name(), checked.count)?;
                }
                Ok((checked, blank.total(&form.total)?))
            })
        } else {
            Err(ENDED.into())
        };
        let mut label = "Add ".to_owned();
        if let Ok((checked, _)) = &ready
            && checked.count > 1
        {
            label.push_str(&format!("{} × ", grouped_number(checked.count)));
        }
        label.push_str(form.name());
        CreatureAdd {
            label,
            blank,
            ready,
            hp_hint: shown(base.as_ref().and_then(|base| base.max_hp), "Needed"),
            ac_hint: shown(base.as_ref().and_then(|base| base.armor_class), "None"),
        }
    }

    pub fn add_creature_from_form(&mut self) {
        let Ok((checked, total)) = self.creature_add().ready else {
            return;
        };
        let group = self.ad_hoc.group(checked);
        let id = group.id;
        if self.arrives(super::ON_RUN, Command::Join(group, total, Joins::Creature)) {
            let mut form = std::mem::take(&mut self.ad_hoc);
            form.arrival = Some(id);
            self.steps.last_mut().unwrap().arrival = ArrivalInput::Creature(Box::new(form));
        }
    }
}

pub struct MemberToJoin {
    pub member: Arc<RunCreature>,
    pub absent: Option<usize>,
}

impl MemberToJoin {
    /// A draft for the next Add cannot replace an absent row's existing total.
    pub fn needs_total(&self, run: &Run) -> bool {
        self.absent
            .is_none_or(|index| run.rows()[index].initiative.is_none())
    }
}

impl Run {
    pub fn members_to_join(&self) -> Vec<MemberToJoin> {
        let mut rows = BTreeMap::new();
        for (index, p) in self.rows().iter().enumerate() {
            let row = rows.entry(p.definition.id).or_insert(index);
            if p.present {
                *row = index;
            }
        }
        let party = self.party.iter().flat_map(|party| party.iter());
        party
            .filter_map(|member| {
                let absent = rows.get(&member.entry.id).copied();
                (!absent.is_some_and(|index| self.rows()[index].present)).then(|| MemberToJoin {
                    member: member.clone(),
                    absent,
                })
            })
            .collect()
    }

    fn member_total(&self, member: &RunCreature) -> Result<Option<i64>, String> {
        let typed = self
            .typed(&member.entry.id.to_string(), Field::Total)
            .unwrap_or_default();
        BlankInitiative::Roll
            .total(typed)
            .map_err(|reason| format!("Initiative for {}: {reason}", member.choice_name()))
    }

    /// Setup offers exactly the members without a row. Validate the whole offer
    /// before staging a single file write, Log entry and Undo step.
    pub fn add_missing_party(&mut self, ids: &[Uuid], carry: &super::Carry) {
        let joins = self.members_to_join();
        let missing = joins.iter().filter(|join| join.absent.is_none());
        if self.state.phase != Phase::Setup
            || !missing
                .clone()
                .map(|join| join.member.entry.id)
                .eq(ids.iter().copied())
        {
            self.error = Some("The party changed. Check who is missing before adding them.".into());
            return;
        }
        self.add_members(missing, carry);
    }

    fn add_members<'a>(
        &mut self,
        joins: impl Iterator<Item = &'a MemberToJoin>,
        carry: &super::Carry,
    ) {
        let mut members = Vec::new();
        for join in joins {
            let entry = join.member.entry.clone();
            let total = match self.member_total(&join.member) {
                Ok(total) => total,
                Err(reason) => return self.error = Some(reason),
            };
            let name = entry.name.clone();
            let member = (entry, 1, Overrides::default());
            let group = one_group(crate::hermetic::new_uuid(), PARTY_SIDE, name, member, None);
            members.push((group, total));
        }
        let carry = Box::new(carry.clone());
        let command = match members.as_slice() {
            [] => return,
            [(group, total)] => Command::Join(group.clone(), *total, Joins::Member(carry)),
            _ => Command::JoinParty(members, carry),
        };
        let first = self.rows().len();
        if self.arrives(super::ON_RUN, command) {
            for index in first..self.rows().len() {
                self.keep_arrival_total(self.rows()[index].definition.id);
                self.member_took_hp(index);
            }
        }
    }

    pub(super) fn keep_arrival_total(&mut self, id: Uuid) {
        if let Some(step) = self.steps.last_mut()
            && let Some(words) = self.typed.remove(&(id.to_string(), Field::Total))
        {
            match &mut step.arrival {
                ArrivalInput::Totals(totals) => totals.push((id, words)),
                ArrivalInput::None => step.arrival = ArrivalInput::Totals(vec![(id, words)]),
                ArrivalInput::Creature(_) => unreachable!("a creature has its own total"),
            }
        }
    }

    pub(super) fn detach_edited_arrival(&mut self) {
        if self.ad_hoc.arrival.is_some() {
            for step in &self.steps {
                if !step.applied()
                    && let ArrivalInput::Creature(form) = &step.arrival
                {
                    self.ad_hoc.detach_edit(form);
                }
            }
        }
    }

    pub(super) fn travel_arrival(&mut self, input: &mut ArrivalInput, forward: bool) {
        // Redo replays the saved rows. It can take back only the input Undo returned.
        // A later edit or an explicit clear ends the step's claim on that input.
        match input {
            ArrivalInput::None => {}
            ArrivalInput::Totals(totals) => totals.retain(|(id, words)| {
                let field = (id.to_string(), Field::Total);
                if forward {
                    if self.typed.get(&field) != Some(words) {
                        return false;
                    }
                    self.typed.remove(&field);
                } else if let std::collections::btree_map::Entry::Vacant(slot) =
                    self.typed.entry(field)
                {
                    slot.insert(words.clone());
                } else {
                    return false;
                }
                true
            }),
            ArrivalInput::Creature(form) => {
                if !forward && !self.ad_hoc.has_input() {
                    self.ad_hoc.clone_from(form);
                } else if forward && self.ad_hoc == **form {
                    self.ad_hoc = AdHoc::default();
                } else {
                    self.ad_hoc.detach_edit(form);
                    *input = ArrivalInput::None;
                }
            }
        }
    }

    pub fn member_joins(&mut self, id: Uuid, carry: &super::Carry) {
        let mut joins = self.members_to_join().into_iter();
        let Some(join) = joins.find(|join| join.member.entry.id == id) else {
            return;
        };
        let Some(index) = join.absent else {
            return self.add_members(std::iter::once(&join), carry);
        };
        self.mark_present(index, &join);
    }

    pub(super) fn mark_present(&mut self, index: usize, join: &MemberToJoin) {
        let has_field = join.needs_total(self);
        let total = if has_field {
            self.member_total(&join.member)
        } else {
            Ok(None)
        };
        let command = match total {
            Err(reason) => return self.error = Some(reason),
            Ok(None) => Command::Presence(index, true),
            Ok(total) => Command::Several(vec![
                Command::Initiative(index, total),
                Command::Presence(index, true),
            ]),
        };
        let left = !self.state.has(index);
        if self.arrives(super::ON_RUN, command) {
            if has_field {
                self.keep_arrival_total(join.member.entry.id);
            }
        } else if left {
            // Edit needs a row for what is missing. The creature comes back absent.
            let why = self.error.take();
            self.run_command(Command::Presence(index, false));
            self.error = self.error.take().or(why);
        }
    }
}

const PARTY_SIDE: &str = "party";
