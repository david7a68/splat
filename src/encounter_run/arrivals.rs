//! The groups that can join the fight, and what each does to its difficulty.
use super::ad_hoc::ArrivalFocus;
use super::{
    Command, Field, FocusTarget, Grouping, GroupingWords, PlannedGroups, Run, RunGroup,
    grouped_number,
};
use crate::design::{self, memo::Revision, reader::human_label};
use crate::difficulty::{Unknown, creature_xp};
use splat::content::overrides::Base;
use splat::content::sides::Role;
use splat_content::matching::choices::ChoiceList;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

const SEARCHED: &str = "From the search";

/// One choice of the search in Add to fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Group(Uuid),
    /// Its place in `Run::creatures`.
    Creature(usize),
}

/// What the search found: the groups near this fight, the creatures, then the other groups. With no
/// words, the creatures are those that fight now.
pub struct FoundArrivals {
    pub rows: Vec<Arrival>,
    /// How many groups stand before the creatures.
    pub near: usize,
    pub again: bool,
}

#[derive(Default)]
pub struct ArrivalOffer {
    made: Option<(Option<Revision>, Uuid, Revision)>,
    pub picks: Vec<Uuid>,
    pub choices: Arc<ChoiceList<Uuid>>,
    by_id: HashMap<Uuid, Arc<RunGroup>>,
    sections: Vec<(&'static str, Vec<Arc<RunGroup>>)>,
    pub serial: u64,
    pub requested: Option<Uuid>,
}

impl ArrivalOffer {
    pub fn label(&self, group: &RunGroup) -> String {
        let shared = self
            .choices
            .get(&group.id)
            .is_some_and(|row| row.detail.is_some());
        let folder = design::layout::picker_folder(&group.path, &group.name);
        match folder.filter(|_| shared) {
            Some(folder) => format!("{} · {folder}", group.name),
            None => group.name.clone(),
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

    /// The groups of this encounter and of tonight's plan, each with where it is from.
    pub fn first(&self) -> impl Iterator<Item = (&Arc<RunGroup>, &'static str)> {
        let near = self.sections.iter().filter(|(from, _)| *from != SEARCHED);
        near.flat_map(|(from, groups)| groups.iter().map(|group| (group, *from)))
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    fn sort(&mut self, source: Uuid, planned: &PlannedGroups) {
        let of = |wanted: &dyn Fn(&RunGroup) -> bool| {
            let shown = self.by_id.values().filter(|group| wanted(group));
            let mut groups: Vec<_> = shown.cloned().collect();
            groups.sort_by_key(|group| self.choices.place(&group.id));
            groups
        };
        let own = of(&|group| group.encounter == Some(source));
        let plan = of(&|group| group.encounter.is_none() && planned.contains(&group.id));
        let shown = |id: &Uuid| own.iter().chain(&plan).any(|group| group.id == *id);
        self.picks
            .retain(|id| self.by_id.contains_key(id) && !shown(id));
        let picks = self.picks.iter().map(|id| self.by_id[id].clone()).collect();
        self.sections = vec![
            ("For this encounter", own),
            ("In tonight’s plan", plan),
            (SEARCHED, picks),
        ];
        self.sections.retain(|(_, groups)| !groups.is_empty());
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
    pub fn refresh_arrivals(&mut self) {
        let inputs = (self.reads_from, self.source, self.planned.revision());
        let offer = &mut self.arrival_offer;
        if offer.made != Some(inputs) {
            offer.made = Some(inputs);
            let groups = self.groups.iter().flat_map(|groups| groups.iter());
            let offered =
                |group: &&Arc<RunGroup>| group.encounter.is_none_or(|owner| owner == self.source);
            let all: Vec<_> = groups.filter(offered).collect();
            let row =
                |group: &&Arc<RunGroup>| (group.id, group.name.clone(), Some(group.path.clone()));
            offer.choices = Arc::new(ChoiceList::new(all.iter().map(row)));
            offer.by_id = all
                .into_iter()
                .map(|group| (group.id, group.clone()))
                .collect();
            offer.sort(self.source, &self.planned);
        }
        if self.groups.is_some()
            && let Some(id) = self.arrival_offer.requested.take()
            && !self.pick_group(id)
        {
            self.error = Some("That group is no longer available for this encounter.".to_owned());
        }
    }

    pub fn find_arrivals(&self, words: &str) -> FoundArrivals {
        let offer = &self.arrival_offer;
        let again = words.trim().is_empty();
        let near = offer.first().map(|(group, _)| group.id);
        if again {
            let mut rows = Vec::from_iter(near.map(Arrival::Group));
            let near = rows.len();
            rows.extend(self.fighting().into_iter().map(Arrival::Creature));
            return FoundArrivals { rows, near, again };
        }
        let found = offer.choices.find(words, &[]);
        let places = (0..found.len()).filter_map(|row| found.place(row));
        let found: Vec<Uuid> = places
            .filter_map(|at| offer.choices.key_at(at).copied())
            .collect();
        let near: std::collections::HashSet<_> = near.collect();
        let (first, others): (Vec<_>, Vec<_>) = found.into_iter().partition(|id| near.contains(id));
        let near = first.len();
        let creatures = self.creatures.find(&words.trim().to_lowercase());
        let rows = first.into_iter().map(Arrival::Group);
        let rows = rows.chain(creatures.into_iter().map(Arrival::Creature));
        let rows = rows.chain(others.into_iter().map(Arrival::Group)).collect();
        FoundArrivals { rows, near, again }
    }

    /// The places in `creatures` of the creatures that fight here, in the order of the rows.
    fn fighting(&self) -> Vec<usize> {
        let mut rows: Vec<Uuid> = Vec::new();
        for p in self.rows().iter().filter(|p| p.npc) {
            if !rows.contains(&p.definition.id) {
                rows.push(p.definition.id);
            }
        }
        let creatures = self.creatures.rows().iter().enumerate();
        let mut places: Vec<_> = creatures
            .filter_map(|(place, it)| {
                let at = rows.iter().position(|id| *id == it.entry.id)?;
                Some((at, place))
            })
            .collect();
        places.sort_unstable();
        places.into_iter().map(|(_, place)| place).collect()
    }

    pub fn pick_group(&mut self, id: Uuid) -> bool {
        let offer = &mut self.arrival_offer;
        if !offer.by_id.contains_key(&id) {
            return false;
        }
        offer.picks.retain(|pick| *pick != id);
        offer.picks.insert(0, id);
        offer.sort(self.source, &self.planned);
        self.page.focus = Some(FocusTarget::Arrival(ArrivalFocus::Group(id)));
        true
    }

    pub(super) fn blank_initiative(&self, side: &str, bonus: Option<i64>) -> BlankInitiative {
        let joins = self.initiative.grouping == Grouping::BySide
            && self
                .state
                .here()
                .any(|(_, p)| p.npc && p.side == side && p.initiative.is_some());
        if joins {
            BlankInitiative::Side
        } else if bonus.is_some() {
            BlankInitiative::Roll
        } else {
            BlankInitiative::Required
        }
    }

    pub fn group_blank_initiative(&self, group: &RunGroup) -> BlankInitiative {
        group.leader().map_or(BlankInitiative::Roll, |leader| {
            self.blank_initiative(&leader.side, leader.initiative_bonus)
        })
    }

    fn group_total(&self, group: &RunGroup) -> Result<Option<i64>, String> {
        if let Some(problem) = &group.problem {
            return Err(problem.clone());
        }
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
                    self.take_typed(&id.to_string(), Field::Total);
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
        if group
            .members
            .iter()
            .any(|member| member.overrides.changes_creature())
        {
            words.push_str(&format!(" · {} Changed", design::icons::CHANGED));
        }
        words
    }

    pub fn fight_after(&self, group: &RunGroup) -> (String, String) {
        let rating = self.weigh_with(group);
        let facts = group.facts(true);
        let known = rating.as_ref().and_then(|(fight, _)| fight.rating.as_ref());
        let missing = rating
            .as_ref()
            .and_then(|(fight, _)| fight.missing.as_ref());
        let side = human_label(&group.side);
        let after = known
            .map(|rating| rating.form(false))
            .or_else(|| missing.map(|missing| missing.words().unwrap_or(missing.short().into())));
        let line = match &after {
            Some(after) => format!("{side} · {} · Fight after: {after}", group.count_label()),
            None => facts.clone(),
        };
        let name = &group.name;
        let mut hover = format!("{name}. {facts}.");
        if let (Some(after), Some((_, adds))) = (after, rating.as_ref()) {
            hover.push_str(&format!(
                " Adds {} XP. Fight after: {after}.",
                grouped_number(*adds)
            ));
        }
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
        for member in &group.members {
            let side = member.overrides.side.as_deref().unwrap_or(&group.side);
            let base = Base::of(&member.entry, side);
            let resolved = member.overrides.resolve(&base);
            let name = resolved.map_or(base.name, |resolved| resolved.name);
            let count = member.count as usize;
            match sides.joining(side, &group.sides) {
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
