//! One creature added to a fight with no group prepared: found in the campaign, or made up at
//! the table. It joins as a group of one kind does, so its initiative, numbered names, undo and
//! saved state follow the same rules. A creature made up here lives only in this run.
use super::view::BlankInitiative;
use super::{Command, FocusTarget, GroupMember, Phase, Run, RunGroup};
use crate::design;
use crate::design::memo::{Revised, Revision};
use crate::matching::{LiteralIndex, creature_tier};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    Entry,
    encounter_group::MAX_COUNT,
    overrides::{Base, Change, MAX_NAME, Overrides},
};
use std::sync::Arc;

const DEFAULT_SIDE: &str = "enemies";
const MATCHES_SHOWN: usize = 5;
const BUTTON_NAME: usize = 24;
const MAX_HP: i64 = 1_000_000;
const MAX_AC: i64 = 1000;

/// A creature of this campaign that a run can add. Linked characters are not among these.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RunCreature {
    pub entry: Arc<Entry>,
    /// For an NPC, the selected stat block. The picker keeps the NPC's file.
    pub npc_stat: Option<Entry>,
    /// The source of the stat block that joins the fight.
    pub source: Option<crate::content_workspace::RunSource>,
    pub lower: String,
    pub detail: String,
    /// The stat block has no hit points, so `detail` shows the `HP not set` fault.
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

/// The field to focus when the virtual list builds the form or a group row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalFocus {
    Group(uuid::Uuid),
    Search,
    Hp,
}

/// Only the DM's inputs and the chosen creature go in the local draft.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct AdHoc {
    /// Reserve the arrival's id at the first checkpoint. If the run saved
    /// before the draft was cleared, the arriving rows identify that Add.
    pub(crate) arrival: Option<uuid::Uuid>,
    pub query: String,
    pub picked: Option<Arc<RunCreature>>,
    pub count: String,
    pub hp: String,
    pub ac: String,
    pub total: String,
    pub side: Option<String>,
    /// The words for which the DM chose Show all.
    #[serde(skip)]
    pub show_all: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static MATCHES_REQUESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static MATCHES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static CANDIDATES_EXAMINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One read of the creatures Arrivals can offer. The index names positions, so two packages
/// with the same name keep separate rows in catalogue order.
#[derive(Default)]
pub(crate) struct RunCreatures {
    rows: Revised<Vec<Arc<RunCreature>>>,
    names: LiteralIndex,
}

impl RunCreatures {
    pub(crate) fn new(mut rows: Vec<Arc<RunCreature>>) -> Self {
        // Already in this order from Creature::order. Keep the catalogue order for ties.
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

/// The last search in this run. A new catalogue drops its matches even with the panel closed.
#[derive(Default)]
pub(super) struct CreatureSearch {
    catalogue: Arc<RunCreatures>,
    kept: std::cell::RefCell<Option<Arc<CreatureMatches>>>,
}

impl CreatureSearch {
    fn matches(&self, query: &str) -> Arc<CreatureMatches> {
        #[cfg(any(test, feature = "test-support"))]
        MATCHES_REQUESTED.with(|seen| seen.set(seen.get() + 1));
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

/// The ranked positions in one catalogue. A broad search keeps only row numbers, and
/// a scroll or a press reads a creature directly from that same catalogue.
pub struct CreatureMatches {
    typed: String,
    catalogue: Arc<RunCreatures>,
    positions: Revised<Vec<usize>>,
    /// How many leading rows are whole names. Only a unique match supplies the form.
    pub exact: usize,
}

impl CreatureMatches {
    fn find(catalogue: &Arc<RunCreatures>, typed: String) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        MATCHES_MADE.with(|made| made.set(made.get() + 1));
        let mut positions = if typed.is_empty() {
            Vec::new()
        } else {
            catalogue.names.holding_phrase(&typed)
        };
        let name = |&at: &usize| {
            #[cfg(any(test, feature = "test-support"))]
            CANDIDATES_EXAMINED.with(|seen| seen.set(seen.get() + 1));
            catalogue.rows[at].lower.as_str()
        };
        // In name order the exact and prefix tiers form one consecutive range, exact first.
        // Move that range to the front, preserving the order on both sides. Even a single
        // letter matching every row takes only binary searches over the names.
        let start = positions.partition_point(|at| name(at) < typed.as_str());
        let tier = |at: &usize| creature_tier(name(at), &typed);
        let prefix = positions[start..].partition_point(|at| matches!(tier(at), Some(0 | 1)));
        let exact = positions[start..start + prefix].partition_point(|at| tier(at) == Some(0));
        positions[..start + prefix].rotate_left(start);
        Self {
            typed,
            catalogue: Arc::clone(catalogue),
            positions: Revised::new(positions),
            exact,
        }
    }

    pub fn revision(&self) -> Revision {
        self.positions.revision()
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Arc<RunCreature>> {
        self.positions.iter().map(|&at| &self.catalogue.rows[at])
    }

    pub fn get(&self, row: usize) -> Option<&Arc<RunCreature>> {
        self.positions.get(row).map(|&at| &self.catalogue.rows[at])
    }

    fn unique_exact(&self) -> Option<&Arc<RunCreature>> {
        (self.exact == 1).then(|| &self[0])
    }
}

impl std::ops::Index<usize> for CreatureMatches {
    type Output = Arc<RunCreature>;

    fn index(&self, row: usize) -> &Self::Output {
        &self.catalogue.rows[self.positions[row]]
    }
}

/// What the form says now, when it can be added.
pub struct Checked {
    definition: Definition,
    name: String,
    count: u64,
    hp: Option<i64>,
    ac: Option<i64>,
    overrides: Overrides,
}

enum Definition {
    Chosen(Arc<RunCreature>),
    Entry(Arc<Entry>),
    MadeUp,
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

/// Hit points as typed: a whole number from 1 to `MAX_HP`, or `None` for an empty field. The one
/// check for them: the run's Arrivals and the encounter's creature form both ask it.
pub fn hit_points(text: &str) -> Result<Option<i64>, String> {
    number_in(text, "HP", 1..=MAX_HP)
}

/// Armor class as typed: a whole number from 0 to `MAX_AC`, or `None` for an empty field. The one
/// check for it, as `hit_points` is.
pub fn armor_class(text: &str) -> Result<Option<i64>, String> {
    number_in(text, "AC", 0..=MAX_AC)
}

/// An entry for a creature with no note. It holds only what the DM typed.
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
        self.check_match(&search).1
    }

    /// A name alone chooses a stat block only when it identifies one source.
    fn check_match(
        &self,
        search: &CreatureSearch,
    ) -> (Option<Base>, Result<Checked, String>, bool) {
        let matches = self.picked.is_none().then(|| search.matches(&self.query));
        if matches.as_ref().is_some_and(|matches| matches.exact > 1) {
            return (
                None,
                Err("Several creatures have this name. Choose one from the list.".to_owned()),
                false,
            );
        }
        let creature = self
            .picked
            .as_ref()
            .or_else(|| matches.as_ref()?.unique_exact());
        let base = creature.map(|c| c.base(self.side()));
        let checked = self.check_source(creature.zip(base.as_ref()));
        (base, checked, creature.is_none())
    }

    fn check_source(&self, chosen: Option<(&Arc<RunCreature>, &Base)>) -> Result<Checked, String> {
        let count = number_in(&self.count, "Count", 1..=MAX_COUNT as i64)?.unwrap_or(1) as u64;
        let hp = hit_points(&self.hp)?;
        let ac = armor_class(&self.ac)?;
        if let Some((creature, base)) = chosen {
            if hp.is_none() && base.max_hp.is_none() {
                return Err(format!(
                    "{} has no maximum HP. Type its HP here.",
                    creature.entry.name
                ));
            }
            let change = |typed: Option<i64>, was: Option<i64>| {
                typed.filter(|_| typed != was).map(Change::Set)
            };
            let overrides = Overrides {
                name: creature
                    .npc_stat
                    .as_ref()
                    .map(|_| creature.entry.name.clone()),
                max_hp: change(hp, base.max_hp),
                armor_class: change(ac, base.armor_class),
                ..Overrides::default()
            };
            return Ok(Checked {
                definition: Definition::Chosen(Arc::clone(creature)),
                name: creature.entry.name.clone(),
                count,
                hp,
                ac,
                overrides,
            });
        }
        let name = self.query.trim();
        if name.chars().count() > MAX_NAME {
            return Err(format!("Use at most {MAX_NAME} characters for the name."));
        }
        if name.is_empty() {
            return Err("Find or name a creature first.".into());
        }
        if hp.is_none() {
            return Err(NEEDS_HP.into());
        }
        Ok(Checked {
            definition: Definition::MadeUp,
            name: name.to_owned(),
            count,
            hp,
            ac,
            overrides: Overrides::default(),
        })
    }

    /// The form as a group of one line, ready to add.
    pub fn group(&self, checked: Checked) -> Arc<RunGroup> {
        let entry = match checked.definition {
            Definition::Chosen(creature) => creature.definition(),
            Definition::Entry(entry) => entry,
            Definition::MadeUp => Arc::new(made_up_entry(
                &checked.name,
                checked.hp.unwrap_or(1),
                checked.ac,
            )),
        };
        let group = RunGroup::empty(
            self.arrival.unwrap_or_else(crate::hermetic::new_uuid),
            String::new(),
            checked.name,
        );
        Arc::new(RunGroup {
            side: self.side().to_owned(),
            members: vec![GroupMember {
                entry,
                count: checked.count,
                overrides: checked.overrides,
            }],
            ..group
        })
    }
}

/// The made-up form's own reason. Its line stays when the DM types the HP.
const NEEDS_HP: &str = "Type its HP. A creature made up here has no stat block.";

impl Run {
    /// An ended fight shows its summary, with no panel to add from.
    pub fn takes_arrivals(&self) -> bool {
        !matches!(self.fight.state().phase, Phase::Ended { .. })
    }

    /// The panel for what joins the fight, in place of whatever was open beside the list.
    pub fn show_arrivals(&mut self) {
        self.open_arrivals(if self.ad_hoc.picked.is_some() {
            ArrivalFocus::Hp
        } else {
            ArrivalFocus::Search
        });
    }

    fn open_arrivals(&mut self, focus: ArrivalFocus) {
        self.page.show(super::Panel::Groups);
        self.page.request_close_lookup();
        self.page.focus = Some(FocusTarget::Arrival(focus));
    }

    /// Change and Clear both replace just the source. Leave the DM's overrides in view.
    pub fn change_creature(&mut self) {
        self.ad_hoc.picked = None;
        self.ad_hoc.query.clear();
        self.ad_hoc.show_all = None;
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Search));
    }

    /// Leave the unfinished form with its fight. The next opening restores it.
    pub fn close_arrivals(&mut self) {
        self.page.show(super::Panel::Reference);
        self.page.focus =
            (self.fight.state().phase == Phase::Running).then_some(FocusTarget::Amount);
    }

    /// An NPC with no stat block joins as a creature made up at the table: the form, with its
    /// name filled in and the keyboard in HP.
    pub fn made_up(&mut self, name: &str) {
        self.ad_hoc = AdHoc {
            query: name.to_owned(),
            ..AdHoc::default()
        };
        self.open_arrivals(ArrivalFocus::Hp);
    }

    /// FJ5 (iter-27-R), for Lookup's `Add to fight`: why `stat_block` cannot join this fight now,
    /// or None. The same reasons as Arrivals' Add, for a creature that has no typed values.
    pub fn add_to_fight_reason(&self, stat_block: &Entry) -> Option<String> {
        if !self.takes_arrivals() {
            return Some("This encounter has ended. Undo the ending to continue.".to_owned());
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

    /// FJ5 (iter-27-R), Lookup's `Add to fight` while a run is open: one of `stat_block` joins
    /// on the enemies' side with its initiative rolled, by the run's own add steps: a creature
    /// as Arrivals adds it (`Command::AddCreature`), an NPC (`npc`) under its own name with this
    /// stat block, as World's form adds it (`Command::AddGroup`). Each is one step, and the
    /// header's Undo (`Undo: add Guard`) takes it away. The run's page is not opened. Returns why
    /// it did not join (`add_to_fight_reason`, or the step's refusal).
    pub fn add_entry_to_fight(
        &mut self,
        stat_block: Arc<Entry>,
        npc: Option<&Entry>,
    ) -> Result<(), String> {
        if let Some(reason) = self.add_to_fight_reason(&stat_block) {
            return Err(reason);
        }
        let command = match npc {
            Some(npc) => Command::AddGroup(
                crate::world::npc_group(npc, &stat_block, DEFAULT_SIDE),
                None,
            ),
            None => {
                let base = Base::of(&stat_block, DEFAULT_SIDE);
                let checked = Checked {
                    definition: Definition::Entry(stat_block),
                    name: base.name,
                    count: 1,
                    hp: None,
                    ac: None,
                    overrides: Overrides::default(),
                };
                Command::AddCreature(AdHoc::default().group(checked), None)
            }
        };
        self.apply(command)
    }

    /// The name in the made-up form, while Arrivals shows it.
    #[cfg(test)]
    pub fn made_up_name(&self) -> Option<&str> {
        (self.page.panel() == super::Panel::Groups
            && self.page.focus == Some(FocusTarget::Arrival(ArrivalFocus::Hp)))
        .then_some(self.ad_hoc.query.as_str())
    }

    /// The sides this run already has, so that a new creature joins one and not a misspelling.
    pub fn sides_to_join(&self) -> Vec<String> {
        self.fight.side_names(vec![DEFAULT_SIDE.to_owned()])
    }
}

/// What the Arrivals form's Add says and does now, for any toolkit's form.
pub struct CreatureAdd {
    /// `Add 2 × Goblin at 14`, `Add Goblin and roll`.
    pub label: String,
    /// The whole name, for the accessible name.
    pub name: String,
    pub blank: BlankInitiative,
    ready: Result<(Checked, Option<i64>), String>,
    /// The HP and AC fields' placeholders: the chosen stat block's values, or what is needed.
    pub hp_hint: String,
    pub ac_hint: String,
    /// The words name no known creature: it is made up here.
    pub made_up: bool,
}

impl CreatureAdd {
    pub fn blocked(&self) -> Option<String> {
        self.ready.as_ref().err().cloned()
    }
}

impl Run {
    /// The Arrivals form's Add, as the form stands (`add_creature_form`).
    pub fn creature_add(&self) -> CreatureAdd {
        let (base, checked, made_up) = self.ad_hoc.check_match(&self.creatures);
        let shown = |value: Option<Option<i64>>, none: &str| {
            value
                .flatten()
                .map_or_else(|| none.to_owned(), |value| value.to_string())
        };
        let hp_hint = shown(base.as_ref().map(|base| base.max_hp), "Needed");
        let ac_hint = shown(base.as_ref().map(|base| base.armor_class), "None");
        // A creature made up here rolls with a +0 bonus.
        let blank = self.blank_initiative(
            self.ad_hoc.side(),
            base.as_ref().map_or(Some(0), |b| b.initiative_bonus),
        );
        let total = blank.total(&self.ad_hoc.total);
        let name = checked
            .as_ref()
            .map_or_else(|_| "this creature".to_owned(), |it| it.name.clone());
        // Says what it adds. A long name stays in the accessible name, whole.
        let short: String = name.chars().take(BUTTON_NAME).collect();
        let short = checked.as_ref().ok().filter(|it| it.count > 1).map_or_else(
            || short.clone(),
            |it| {
                format!(
                    "{} × {short}",
                    design::count(it.count as usize, "", "").trim()
                )
            },
        );
        let label = match total {
            Ok(Some(total)) => format!("Add {short} at {total}"),
            Ok(None) if blank == BlankInitiative::Roll => format!("Add {short} and roll"),
            _ => format!("Add {short}"),
        };
        let ready = match (checked, total) {
            _ if !self.takes_arrivals() => {
                Err("This encounter has ended. Undo the ending to continue.".into())
            }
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

    /// Add what the Arrivals form says, when it can; the form empties after a join.
    pub fn add_creature_from_form(&mut self) {
        let Ok((checked, total)) = self.creature_add().ready else {
            return;
        };
        let group = self.ad_hoc.group(checked);
        if self.try_command(Command::AddCreature(group, total)) {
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

    /// Show all changes only how many of the matches the list offers.
    pub fn creature_matches(&self) -> (Arc<CreatureMatches>, usize) {
        let matches = self.creatures.matches(&self.ad_hoc.query);
        let count = matches.len();
        let all = self.ad_hoc.show_all.as_deref() == Some(matches.typed.as_str());
        let shown = if all || count == MATCHES_SHOWN + 1 {
            count
        } else {
            count.min(MATCHES_SHOWN)
        };
        (matches, shown)
    }
}

/// A party member who is not in the fight now (`members_to_join`): not in the run at all, or
/// in it and absent, at this row.
pub struct MemberToJoin {
    pub member: Arc<RunCreature>,
    pub absent: Option<usize>,
}

impl Run {
    /// The campaign's party members who are not present in this fight, in the party's order:
    /// each one Arrivals offers. One pass over the rows, then one over the party.
    pub fn members_to_join(&self) -> Vec<MemberToJoin> {
        let Some(party) = &self.party else {
            return Vec::new();
        };
        self.fight.members_to_join(party)
    }

    /// A party member joins the fight late, as a group does, from Arrivals: a member who is in
    /// the run as absent is marked present; one who is not in it joins on the total typed
    /// beside them, or by rolling, with the HP `carry` gives them (the session's last fight or
    /// rest, by the one carry-over rule). Either way it is one step, Undo takes it back, and
    /// the fight's one rule (`unfit_for_combat`) refuses an arrival with no valid HP.
    pub fn member_joins(&mut self, id: uuid::Uuid, carry: Option<&super::Carry>) {
        if !self.takes_arrivals() {
            self.error = Some("This encounter has ended. Undo the ending to continue.".into());
            return;
        }
        let Some(join) = self
            .members_to_join()
            .into_iter()
            .find(|join| join.member.entry.id == id)
        else {
            return;
        };
        if let Some(index) = join.absent
            && self.state().participants[index].initiative.is_some()
        {
            self.run_command(Command::Presence(index, true));
            return;
        }
        let typed = self.member_totals.get(&id).map_or("", String::as_str);
        let total = match super::view::arrival_total(typed) {
            Ok(total) => total,
            Err(reason) => {
                self.error = Some(reason.into());
                return;
            }
        };
        if let Some(index) = join.absent {
            let present = Command::Presence(index, true);
            let command = match total {
                Some(value) => {
                    Command::Several(vec![Command::Initiative(index, Some(value)), present])
                }
                None => present,
            };
            if self.try_command(command) {
                self.member_totals.remove(&id);
                if total.is_some() {
                    self.setup_inputs.remove(&index);
                }
            }
            return;
        }
        let entry = join.member.entry.clone();
        let group = RunGroup::empty(
            crate::hermetic::new_uuid(),
            String::new(),
            entry.name.clone(),
        );
        let group = Arc::new(RunGroup {
            side: PARTY_SIDE.to_owned(),
            members: vec![GroupMember {
                entry,
                count: 1,
                overrides: Overrides::default(),
            }],
            ..group
        });
        if self.try_command(Command::MemberJoins(group, total, carry.cloned())) {
            self.member_totals.remove(&id);
        }
    }
}

/// The side a party member joins on.
const PARTY_SIDE: &str = "party";
