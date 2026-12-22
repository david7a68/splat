//! A creature or a party member that joins the fight by hand.
use super::arrivals::BlankInitiative;
use super::command::Joins;
use super::{Command, FocusTarget, GroupMember, Phase, Run, RunGroup, grouped_number};
use crate::design::memo::Revised;
use crate::matching::{LiteralIndex, creature_tier};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    Entry,
    encounter_group::MAX_COUNT,
    overrides::{Base, Change, MAX_NAME, Overrides},
};
use std::collections::BTreeMap;
use std::sync::Arc;

const ENDED: &str = "This encounter has ended. Undo the ending to continue.";
const DEFAULT_SIDE: &str = "enemies";
const MATCHES_SHOWN: usize = 5;
const MAX_HP: i64 = 1_000_000;
const MAX_AC: i64 = 1000;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RunCreature {
    pub entry: Arc<Entry>,
    pub npc_stat: Option<Entry>,
    pub source: Option<crate::content_workspace::RunSource>,
    pub lower: String,
    pub detail: String,
    pub hp_missing: bool,
}

impl RunCreature {
    fn base(&self, side: &str) -> Base {
        Base::of(self.npc_stat.as_ref().unwrap_or(&self.entry), side)
    }

    fn definition(&self) -> Arc<Entry> {
        let mut entry = match &self.npc_stat {
            Some(stat) => crate::world::npc_definition(stat.clone(), &self.entry.name),
            None if self.source.is_none() => return Arc::clone(&self.entry),
            None => self.entry.as_ref().clone(),
        };
        if let Some(source) = &self.source {
            entry = source.snapshot(entry);
        }
        Arc::new(entry)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalFocus {
    Group(uuid::Uuid),
    Search,
    Hp,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct AdHoc {
    pub(crate) arrival: Option<uuid::Uuid>,
    pub query: String,
    pub picked: Option<Arc<RunCreature>>,
    pub count: String,
    pub hp: String,
    pub ac: String,
    pub total: String,
    pub side: Option<String>,
    #[serde(skip)]
    pub show_all: bool,
}

#[derive(Default)]
pub(crate) struct RunCreatures {
    rows: Revised<Vec<Arc<RunCreature>>>,
    names: LiteralIndex,
}

impl RunCreatures {
    pub(crate) fn new(mut rows: Vec<Arc<RunCreature>>) -> Self {
        rows.sort_by(|a, b| a.lower.cmp(&b.lower));
        let names = LiteralIndex::new(rows.len(), |at, add| add(&rows[at].lower));
        Self {
            rows: Revised::new(rows),
            names,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn rows(&self) -> &[Arc<RunCreature>] {
        &self.rows
    }
}

#[derive(Default)]
pub(super) struct CreatureSearch {
    catalogue: Arc<RunCreatures>,
    kept: std::cell::RefCell<Option<Arc<CreatureMatches>>>,
}

impl CreatureSearch {
    fn matches(&self, query: &str) -> Arc<CreatureMatches> {
        let typed = query.trim().to_lowercase();
        let mut kept = self.kept.borrow_mut();
        if let Some(matches) = kept.as_ref()
            && matches.typed == typed
        {
            return Arc::clone(matches);
        }
        let matches = Arc::new(CreatureMatches::find(&self.catalogue, typed));
        *kept = Some(Arc::clone(&matches));
        matches
    }
}

pub struct CreatureMatches {
    typed: String,
    rows: Revised<Vec<Arc<RunCreature>>>,
    pub exact: usize,
}

impl std::ops::Deref for CreatureMatches {
    type Target = Revised<Vec<Arc<RunCreature>>>;

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl CreatureMatches {
    fn find(catalogue: &RunCreatures, typed: String) -> Self {
        let mut found = match typed.as_str() {
            "" => Vec::new(),
            typed => catalogue.names.holding_phrase(typed),
        };
        let name = |&at: &usize| catalogue.rows[at].lower.as_str();
        let start = found.partition_point(|at| name(at) < typed.as_str());
        let tier = |at: &usize| creature_tier(name(at), &typed);
        let prefix = found[start..].partition_point(|at| matches!(tier(at), Some(0 | 1)));
        let exact = found[start..start + prefix].partition_point(|at| tier(at) == Some(0));
        found[..start + prefix].rotate_left(start);
        let rows = found.into_iter().map(|at| catalogue.rows[at].clone());
        Self {
            rows: Revised::new(rows.collect()),
            typed,
            exact,
        }
    }
}

pub struct Checked {
    creature: Option<Arc<RunCreature>>,
    name: String,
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
) -> Arc<RunGroup> {
    let member = GroupMember {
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
        path: "Made up in this fight".into(),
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
    })
}

impl AdHoc {
    pub(super) fn has_input(&self) -> bool {
        self.picked.is_some() || !self.query.is_empty() || self.has_overrides()
    }

    pub(super) fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        editor: &splat_content::recovery::Editor,
        key: splat_content::recovery::Kind,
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
        self.count.clear();
        self.hp.clear();
        self.ac.clear();
        self.total.clear();
        self.side = None;
    }

    pub fn has_overrides(&self) -> bool {
        self.side.is_some()
            || [&self.count, &self.hp, &self.ac, &self.total]
                .iter()
                .any(|s| !s.is_empty())
    }

    #[cfg(test)]
    pub(crate) fn check(&self, known: &[Arc<RunCreature>]) -> Result<Checked, String> {
        let search = CreatureSearch {
            catalogue: Arc::new(RunCreatures::new(known.to_vec())),
            kept: Default::default(),
        };
        self.read(&search).1
    }

    fn read(&self, search: &CreatureSearch) -> (Option<Base>, Result<Checked, String>, bool) {
        let mut creature = self.picked.clone();
        if creature.is_none() {
            let matches = search.matches(&self.query);
            if matches.exact > 1 {
                let why = "Several creatures have this name. Choose one from the list.";
                return (None, Err(why.to_owned()), false);
            }
            creature = matches.first().filter(|_| matches.exact == 1).cloned();
        }
        let base = creature.as_ref().map(|c| c.base(self.side()));
        let made_up = creature.is_none();
        let checked = self.checked(creature, base.as_ref());
        (base, checked, made_up)
    }

    fn checked(
        &self,
        creature: Option<Arc<RunCreature>>,
        base: Option<&Base>,
    ) -> Result<Checked, String> {
        let count = number_in(&self.count, "Count", 1..=MAX_COUNT as i64)?.unwrap_or(1) as u64;
        let (hp, ac) = (hit_points(&self.hp)?, armor_class(&self.ac)?);
        let own = creature.as_ref().map(|c| c.entry.name.as_str());
        let name = own.unwrap_or(self.query.trim()).to_owned();
        let mut overrides = Overrides::default();
        if let (Some(creature), Some(base)) = (&creature, base) {
            if hp.or(base.max_hp).is_none() {
                return Err(format!("{name} has no maximum HP. Type its HP here."));
            }
            let change = |typed: Option<i64>, was: Option<i64>| {
                typed.filter(|_| typed != was).map(Change::Set)
            };
            overrides.name = creature.npc_stat.as_ref().map(|_| name.clone());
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
            creature,
            name,
            count,
            hp,
            ac,
            overrides,
        })
    }

    pub fn group(&self, checked: Checked) -> Arc<RunGroup> {
        let entry = match &checked.creature {
            Some(creature) => creature.definition(),
            None => {
                let hp = checked.hp.unwrap_or(1);
                Arc::new(made_up_entry(&checked.name, hp, checked.ac))
            }
        };
        let id = self.arrival.unwrap_or_else(crate::hermetic::new_uuid);
        let member = (entry, checked.count, checked.overrides);
        one_group(id, self.side(), checked.name, member)
    }
}

impl Run {
    pub fn takes_arrivals(&self) -> bool {
        !matches!(self.state.phase, Phase::Ended { .. })
    }

    pub fn show_arrivals(&mut self) {
        self.open_arrivals(if self.ad_hoc.picked.is_some() {
            ArrivalFocus::Hp
        } else {
            ArrivalFocus::Search
        });
    }

    fn open_arrivals(&mut self, focus: ArrivalFocus) {
        self.page.show(super::Panel::Groups);
        self.page.wants_side_closed = true;
        self.page.focus = Some(FocusTarget::Arrival(focus));
    }

    pub fn change_creature(&mut self) {
        self.ad_hoc.picked = None;
        self.ad_hoc.query.clear();
        self.ad_hoc.show_all = false;
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Search));
    }

    pub fn close_arrivals(&mut self) {
        self.page.show(super::Panel::Reference);
        self.page.focus = (self.state.phase == Phase::Running).then_some(FocusTarget::Amount);
    }

    pub fn made_up(&mut self, name: &str) {
        self.ad_hoc = AdHoc {
            query: name.to_owned(),
            ..AdHoc::default()
        };
        self.open_arrivals(ArrivalFocus::Hp);
    }

    pub fn add_to_fight_reason(&self, stat_block: &Entry) -> Option<String> {
        if !self.takes_arrivals() {
            return Some(ENDED.to_owned());
        }
        let base = Base::of(stat_block, DEFAULT_SIDE);
        if base.max_hp.is_none() {
            return Some(format!(
                "{} has no maximum HP. Add it in Arrivals with its HP.",
                base.name
            ));
        }
        base.initiative_bonus.is_none().then(|| {
            format!(
                "{} has no initiative bonus. Add it in Arrivals with a total.",
                base.name
            )
        })
    }

    pub fn add_entry_to_fight(
        &mut self,
        stat_block: Arc<Entry>,
        npc: Option<&Entry>,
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
                (one_group(id, DEFAULT_SIDE, name, member), Joins::Creature)
            }
        };
        self.apply(Command::Join(group, None, joins))
    }

    #[cfg(test)]
    pub fn made_up_name(&self) -> Option<&str> {
        (self.page.panel == super::Panel::Groups
            && self.page.focus == Some(FocusTarget::Arrival(ArrivalFocus::Hp)))
        .then_some(self.ad_hoc.query.as_str())
    }

    pub fn sides_to_join(&self) -> Vec<String> {
        let mut sides = self.side_names();
        sides.retain(|side| side != DEFAULT_SIDE);
        sides.insert(0, DEFAULT_SIDE.to_owned());
        sides
    }
}

pub struct CreatureAdd {
    pub label: String,
    pub name: String,
    pub blank: BlankInitiative,
    ready: Result<(Checked, Option<i64>), String>,
    pub hp_hint: String,
    pub ac_hint: String,
    pub made_up: bool,
}

impl CreatureAdd {
    pub fn blocked(&self) -> Option<String> {
        self.ready.as_ref().err().cloned()
    }
}

impl Run {
    pub fn creature_add(&self) -> CreatureAdd {
        let (base, checked, made_up) = self.ad_hoc.read(&self.creatures);
        let shown = |value: Option<Option<i64>>, none: &str| {
            value
                .flatten()
                .map_or_else(|| none.to_owned(), |value| value.to_string())
        };
        let hp_hint = shown(base.as_ref().map(|base| base.max_hp), "Needed");
        let ac_hint = shown(base.as_ref().map(|base| base.armor_class), "None");
        let blank = self.blank_initiative(
            self.ad_hoc.side(),
            base.as_ref().map_or(Some(0), |b| b.initiative_bonus),
        );
        let total = blank.total(&self.ad_hoc.total);
        let name = checked
            .as_ref()
            .map_or_else(|_| "this creature".to_owned(), |it| it.name.clone());
        let mut short = name.clone();
        if let Some(it) = checked.as_ref().ok().filter(|it| it.count > 1) {
            short.insert_str(0, &format!("{} × ", grouped_number(it.count)));
        }
        let label = match total {
            Ok(Some(total)) => format!("Add {short} at {total}"),
            Ok(None) if blank == BlankInitiative::Roll => format!("Add {short} and roll"),
            _ => format!("Add {short}"),
        };
        let ready = match (checked, total) {
            _ if !self.takes_arrivals() => Err(ENDED.into()),
            (Err(why), _) => Err(why),
            (_, Err(why)) => Err(why.into()),
            (_, Ok(None)) if blank == BlankInitiative::Required => {
                Err("It has no initiative bonus. Type a total.".into())
            }
            (Ok(checked), Ok(total)) => Ok((checked, total)),
        };
        CreatureAdd {
            label,
            name,
            blank,
            ready,
            hp_hint,
            ac_hint,
            made_up,
        }
    }

    pub fn add_creature_from_form(&mut self) {
        let Ok((checked, total)) = self.creature_add().ready else {
            return;
        };
        let group = self.ad_hoc.group(checked);
        if self.try_command(Command::Join(group, total, Joins::Creature)) {
            self.ad_hoc = AdHoc::default();
        }
    }

    pub(crate) fn set_creatures(&mut self, catalogue: &Arc<RunCreatures>) {
        if self.creatures.catalogue.rows.revision() != catalogue.rows.revision() {
            self.creatures = CreatureSearch {
                catalogue: Arc::clone(catalogue),
                kept: Default::default(),
            };
        }
    }

    pub fn creature_matches(&self) -> (Arc<CreatureMatches>, usize) {
        let matches = self.creatures.matches(&self.ad_hoc.query);
        let count = matches.len();
        let most = if self.ad_hoc.show_all {
            count
        } else {
            MATCHES_SHOWN
        };
        let shown = count.min(most);
        (matches, shown)
    }
}

pub struct MemberToJoin {
    pub member: Arc<RunCreature>,
    pub absent: Option<usize>,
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

    pub fn member_joins(&mut self, id: uuid::Uuid, carry: Option<&super::Carry>) {
        let mut joins = self.members_to_join().into_iter();
        let Some(join) = joins.find(|join| join.member.entry.id == id) else {
            return;
        };
        let typed = self.member_totals.get(&id).map_or("", String::as_str);
        let total = match BlankInitiative::Roll.total(typed) {
            Ok(total) => total,
            Err(reason) => {
                self.error = Some(reason.into());
                return;
            }
        };
        let command = match (join.absent, total) {
            (Some(index), None) => Command::Presence(index, true),
            (Some(index), total) => Command::Several(vec![
                Command::Initiative(index, total),
                Command::Presence(index, true),
            ]),
            (None, total) => {
                let entry = join.member.entry.clone();
                let name = entry.name.clone();
                let member = (entry, 1, Overrides::default());
                let group = one_group(crate::hermetic::new_uuid(), PARTY_SIDE, name, member);
                Command::Join(group, total, Joins::Member(carry.cloned()))
            }
        };
        if self.try_command(command) {
            self.member_totals.remove(&id);
            if let Some(index) = join.absent.filter(|_| total.is_some()) {
                self.setup_inputs.remove(&index);
            }
        }
    }
}

const PARTY_SIDE: &str = "party";
