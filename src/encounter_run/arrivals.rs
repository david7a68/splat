//! The groups that can join the fight, and what each does to its difficulty.
use super::ad_hoc::ArrivalFocus;
use super::command::{arrival_key, side_holder};
use super::{
    Command, Field, FocusTarget, GroupingWords, PlannedGroups, Run, RunGroup, grouped_number,
};
use crate::design::{self, memo::Revision};
use crate::difficulty::{Unknown, creature_xp};
use splat::content::overrides::Base;
use splat::content::sides::Role;
use splat_content::matching::choices::{ChoiceDetail, ChoiceGroup, ChoiceList, Found};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

const SEARCHED: &str = "From the search";

/// One choice of the search in Add to fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Group(Uuid),
    /// By its id, as the list can change under the open search.
    Creature(Uuid),
}

/// What the search found: the groups near this fight, the creatures, then the other groups. With no
/// words, the creatures are those that fight now.
pub struct FoundArrivals {
    near: usize,
    groups: Option<Found>,
    /// With words, only participants without a matching catalogue result.
    fighting: Vec<Uuid>,
    creatures: Found,
}

impl FoundArrivals {
    pub fn again(&self) -> bool {
        self.groups.is_none()
    }

    fn creature_count(&self) -> usize {
        self.fighting.len() + self.creatures.len()
    }

    pub fn count(&self) -> usize {
        self.groups.as_ref().map_or(self.near, Found::len) + self.creature_count()
    }

    /// The groups before the first creature. No heading without both kinds.
    pub fn divider(&self) -> Option<usize> {
        (self.near > 0 && self.creature_count() > 0).then_some(self.near)
    }

    pub fn key(&self, run: &Run, row: usize) -> Option<Arrival> {
        let offer = &run.arrival_offer;
        let group_row = match row.checked_sub(self.near) {
            None => row,
            Some(at) if at < self.fighting.len() => {
                return Some(Arrival::Creature(self.fighting[at]));
            }
            Some(at) if at < self.creature_count() => {
                let place = self.creatures.place(at - self.fighting.len())?;
                return Some(Arrival::Creature(run.creatures.rows().get(place)?.entry.id));
            }
            Some(_) => row - self.creature_count(),
        };
        let id = match &self.groups {
            None => offer.near_at(group_row)?,
            Some(groups) => *offer.choices.key_at(groups.place(group_row)?)?,
        };
        Some(Arrival::Group(id))
    }

    pub fn position(&self, run: &Run, key: Arrival) -> Option<usize> {
        let offer = &run.arrival_offer;
        match key {
            Arrival::Creature(id) => {
                let place = self
                    .fighting
                    .iter()
                    .position(|&here| here == id)
                    .or_else(|| {
                        Some(self.fighting.len() + run.creatures.position(&self.creatures, id)?)
                    })?;
                Some(self.near + place)
            }
            Arrival::Group(id) => {
                let Some(groups) = &self.groups else {
                    return Some(offer.near.get(&id)?.0);
                };
                let row = offer.choices.position(groups, &id)?;
                Some(if row < self.near {
                    row
                } else {
                    row + self.creature_count()
                })
            }
        }
    }
}

#[derive(Default)]
pub struct ArrivalOffer {
    made: Option<(Option<Revision>, Uuid, Revision)>,
    pub picks: Vec<Uuid>,
    choices: ChoiceList<Uuid>,
    near: HashMap<Uuid, (usize, &'static str)>,
    by_id: HashMap<Uuid, Arc<RunGroup>>,
    sections: Vec<(&'static str, Vec<Arc<RunGroup>>)>,
    pub serial: u64,
    pub requested: Option<Uuid>,
}

impl ArrivalOffer {
    pub(super) fn file_clue(&self, group: &RunGroup) -> Option<String> {
        match self.choices.get(&group.id)?.detail? {
            ChoiceDetail::File(file) => Some(file),
            ChoiceDetail::Place(_) => None,
        }
    }

    pub fn label(&self, group: &RunGroup) -> String {
        if self.file_clue(group).is_some() {
            design::layout::label_with_file(&group.name, &group.path)
        } else {
            group.name.clone()
        }
    }

    pub fn sections(&self) -> &[(&'static str, Vec<Arc<RunGroup>>)] {
        &self.sections
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn get(&self, id: &Uuid) -> Option<&Arc<RunGroup>> {
        self.by_id.get(id)
    }

    pub fn source(&self, id: Uuid) -> &'static str {
        self.near.get(&id).map_or("Group", |(_, source)| source)
    }

    fn near_at(&self, mut row: usize) -> Option<Uuid> {
        for (_, groups) in &self.sections {
            if let Some(group) = groups.get(row) {
                return Some(group.id);
            }
            row -= groups.len();
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Blank searches keep the two sections separate. A search with words
    /// keeps both before creatures, in name order across the two sections.
    fn read(&mut self, all: Vec<&Arc<RunGroup>>, planned: &PlannedGroups) {
        // Keep the shortest distinct file ending for a narrow Undo button. The last
        // folder alone need not distinguish two groups in different parts of the campaign.
        let mut names = HashMap::<_, Vec<_>>::new();
        for group in &all {
            names
                .entry(group.name.to_lowercase())
                .or_default()
                .push((group.id, group.path.as_str()));
        }
        let mut clues = HashMap::new();
        for group in names.into_values().filter(|group| group.len() > 1) {
            let (ids, paths): (Vec<_>, Vec<_>) = group.into_iter().unzip();
            clues.extend(ids.into_iter().zip(crate::library::path_ends(&paths)));
        }
        let row = |group: &&Arc<RunGroup>| (group.id, group.name.clone(), clues.remove(&group.id));
        self.choices = ChoiceList::new(all.iter().map(row));
        let (mut own, mut plan) = (Vec::new(), Vec::new());
        self.by_id.clear();
        for group in all {
            self.by_id.insert(group.id, group.clone());
            if group.encounter.is_some() {
                own.push(group.clone());
            } else if planned.contains(&group.id) {
                plan.push(group.clone());
            } else {
                self.choices.set_group(&group.id, ChoiceGroup::Other);
            }
        }
        self.sections = vec![("For this encounter", own), ("In tonight’s plan", plan)];
        self.sections.retain(|(_, groups)| !groups.is_empty());
        self.near.clear();
        for (source, groups) in &self.sections {
            for group in groups {
                self.near.insert(group.id, (self.near.len(), source));
            }
        }
        self.show_picks();
    }

    fn show_picks(&mut self) {
        self.picks
            .retain(|id| self.by_id.contains_key(id) && !self.near.contains_key(id));
        self.sections.retain(|(source, _)| *source != SEARCHED);
        if !self.picks.is_empty() {
            let picks = self.picks.iter().map(|id| self.by_id[id].clone()).collect();
            self.sections.push((SEARCHED, picks));
        }
        self.serial += 1;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlankInitiative {
    Roll,
    Side,
    Required,
}

impl BlankInitiative {
    pub fn placeholder(self) -> &'static str {
        match self {
            Self::Roll => "Roll",
            Self::Side => "Side",
            Self::Required => "Total",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Roll => "Blank rolls initiative",
            Self::Side => "Leave blank to use the side’s initiative.",
            Self::Required => "No initiative bonus. Type a total.",
        }
    }

    pub(super) fn total(self, text: &str) -> Result<Option<i64>, &'static str> {
        if text.trim().is_empty() {
            return match self {
                Self::Required => Err("It has no initiative bonus. Type a total."),
                _ => Ok(None),
            };
        }
        let total = design::parse_signed(text.trim()).map(Some);
        total.ok_or("Enter a whole number, or clear the field.")
    }
}

impl Run {
    /// The plan can add a group before the DM opens Add to fight.
    pub(super) fn refresh_group_choices(&mut self) {
        let inputs = (self.reads_from, self.source, self.planned.revision());
        let offer = &mut self.arrival_offer;
        if offer.made != Some(inputs) {
            offer.made = Some(inputs);
            let groups = self.groups.iter().flat_map(|groups| groups.iter());
            let offered =
                |group: &&Arc<RunGroup>| group.encounter.is_none_or(|owner| owner == self.source);
            offer.read(groups.filter(offered).collect(), &self.planned);
        }
    }

    pub fn refresh_arrivals(&mut self) {
        self.refresh_group_choices();
        if self.groups.is_some()
            && let Some(id) = self.arrival_offer.requested.take()
            && !self.pick_group(id)
        {
            self.error = Some("That group is no longer available for this encounter.".to_owned());
        }
    }

    pub fn find_arrivals(&self, words: &str) -> FoundArrivals {
        let offer = &self.arrival_offer;
        let words = words.trim().to_lowercase();
        let groups = (!words.is_empty()).then(|| offer.choices.find(&words, &[]));
        let creatures = if words.is_empty() {
            Found::default()
        } else {
            self.creatures.find(&words)
        };
        // A World NPC can have no stat block, or a different name in this
        // fight. Look only at this fight to supplement the campaign index.
        let mut seen = HashSet::new();
        let mut fighting = Vec::new();
        for (_, p) in self.state.here() {
            let person = crate::world::run_npc_id(&p.definition);
            let id = person.unwrap_or(p.definition.id);
            let show = if words.is_empty() {
                person.is_some() || p.npc && self.creatures.get(id).is_some()
            } else {
                person.is_some()
                    && p.name.to_lowercase().contains(&words)
                    && self.creatures.position(&creatures, id).is_none()
            };
            if show && seen.insert(id) {
                fighting.push(id);
            }
        }
        FoundArrivals {
            near: groups.as_ref().map_or(offer.near.len(), Found::first_len),
            groups,
            fighting,
            creatures,
        }
    }

    pub fn pick_group(&mut self, id: Uuid) -> bool {
        let offer = &mut self.arrival_offer;
        if !offer.by_id.contains_key(&id) {
            return false;
        }
        offer.picks.retain(|pick| *pick != id);
        offer.picks.insert(0, id);
        offer.show_picks();
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Group(id)));
        true
    }

    pub(super) fn blank_initiative(&self, side: &str, bonus: Option<i64>) -> BlankInitiative {
        if side_holder(&self.state, self.initiative.grouping, side).is_some() {
            BlankInitiative::Side
        } else if bonus.is_some() {
            BlankInitiative::Roll
        } else {
            BlankInitiative::Required
        }
    }

    pub fn group_blank_initiative(&self, group: &RunGroup) -> BlankInitiative {
        // A row's copies all have the same bonus. Check the leader of every
        // roll, including the first member of each side with no total yet.
        let mut seen = HashSet::new();
        let mut blank = BlankInitiative::Side;
        for (at, member) in group.members.iter().enumerate() {
            let Ok(p) = member.overrides.resolve_for(&member.entry, &group.side) else {
                continue;
            };
            let key =
                arrival_key(self.initiative.grouping, &p.side, "", &at.to_string()).to_owned();
            if !seen.insert(key) {
                continue;
            }
            match self.blank_initiative(&p.side, p.initiative_bonus) {
                BlankInitiative::Required => return BlankInitiative::Required,
                BlankInitiative::Roll => blank = BlankInitiative::Roll,
                BlankInitiative::Side => {}
            }
        }
        if seen.is_empty() {
            BlankInitiative::Roll
        } else {
            blank
        }
    }

    fn group_total(&self, group: &RunGroup) -> Result<Option<i64>, String> {
        if let Some(problem) = &group.problem {
            return Err(problem.clone());
        }
        self.check_people(group)?;
        let typed = self.typed(&group.id.to_string(), Field::Total);
        let total = self
            .group_blank_initiative(group)
            .total(typed.unwrap_or_default());
        total.map_err(str::to_owned)
    }

    pub fn group_waits(&self, group: &RunGroup) -> Option<String> {
        self.group_total(group).err()
    }

    pub fn add_group_from_panel(&mut self, id: Uuid) {
        let mut groups = self.groups.iter().flat_map(|groups| groups.iter());
        let Some(group) = groups.find(|group| group.id == id).cloned() else {
            return;
        };
        match self.group_total(&group) {
            Err(reason) => self.error = Some(reason),
            Ok(total) => {
                let join = Command::Join(group, total, super::command::Joins::Group);
                if self.arrives(super::ON_RUN, join) {
                    self.keep_arrival_total(id);
                }
            }
        }
    }

    pub fn group_summary(&self, group: &RunGroup) -> String {
        let origins = self.rows().iter().filter_map(|p| p.added_from.as_ref());
        let own = origins.filter(|from| from.group_id == group.id);
        let mut words = match own.map(|from| from.round).max() {
            Some(0) => "Added in setup · ".to_owned(),
            Some(round) => format!("Added in round {round} · "),
            None => String::new(),
        };
        words.push_str(&group.member_summary());
        if group.changed() {
            words.push_str(&format!(" · {} Changed", design::icons::CHANGED));
        }
        words
    }

    pub fn fight_after(&self, group: &RunGroup) -> (String, String) {
        let rating = self.weigh_with(group);
        let adds = |xp| format!("Adds {} XP", grouped_number(xp));
        let mut line = match &rating {
            Some((fight, xp)) if fight.unknown == 0 => adds(*xp),
            _ => {
                let xp = group.xp_in(&self.state.sides);
                match xp.total() {
                    Some(total) => adds(total),
                    None if xp.minimum() == 0 => "Added XP not known".to_owned(),
                    None => format!("Adds at least {} XP", grouped_number(xp.minimum())),
                }
            }
        };
        let known = rating.as_ref().and_then(|(fight, _)| fight.rating.as_ref());
        if let Some(after) = rating.as_ref().and_then(|(fight, _)| fight.form()) {
            line.push_str(&format!(" · Fight after: {after}"));
        }
        let mut hover = format!("{}. {} · {line}.", group.name, group.facts());
        let rule = self.initiative.grouping.arrival_rule();
        for words in [group.notes.trim(), rule] {
            if !words.is_empty() {
                hover.push_str(&format!(" {words}"));
            }
        }
        if let Some(rating) = known {
            hover.push_str(&format!("\n{}", rating.budget_line()));
        }
        (line, hover)
    }

    pub(super) fn weigh_with(
        &self,
        group: &RunGroup,
    ) -> Option<(crate::difficulty::Difficulty, u64)> {
        let scale = self.scale.as_ref()?;
        let sides = &self.state.sides;
        let (mut party, mut foes) = (Vec::new(), Vec::new());
        let mut characters = false;
        for p in self.rows() {
            let role = sides.role(&p.side);
            if role == Role::Party
                && let Some(level) = scale.level(&p.definition)
            {
                characters = true;
                if p.present {
                    party.push((level, p.name.clone()));
                }
            } else if role == Role::Foe && p.present {
                foes.push((creature_xp(&p.definition), p.name.clone()));
            }
        }
        if characters && party.is_empty() {
            return None;
        }
        let mut adds = 0;
        for (member, role) in group.members_in(sides) {
            let base = Base::of(&member.entry, &group.side);
            let resolved = member.overrides.resolve(&base);
            let name = resolved.map_or(base.name, |resolved| resolved.name);
            let count = member.count as usize;
            match role {
                Role::Party => {
                    let level = scale.level(&member.entry);
                    party.extend(
                        level
                            .into_iter()
                            .flat_map(|level| std::iter::repeat_n((level, name.clone()), count)),
                    );
                }
                Role::Foe => {
                    let xp = creature_xp(&member.entry);
                    adds += xp.unwrap_or(0) * count as u64;
                    foes.extend(std::iter::repeat_n((xp, name), count));
                }
                _ => {}
            }
        }
        let levels: Vec<_> = party.iter().map(|(level, _)| *level).collect();
        let fight = scale.weigh(&levels, foes.iter().map(|(xp, _)| *xp));
        let fight = fight.named(|what, at| match what {
            Unknown::Xp => foes.get(at).map(|(_, name)| name.clone()),
            Unknown::Level => party.get(at).map(|(_, name)| name.clone()),
        });
        Some((fight, adds))
    }
}
