//! What Add to fight offers: the campaign's groups, and what the fight becomes with each.
use super::ad_hoc::ArrivalFocus;
use super::{Command, FocusTarget, GroupingWords, PlannedGroups, Run, RunGroup, grouped_number};
use crate::design::{self, memo::Revision, reader::human_label};
use crate::difficulty::{Unknown, creature_xp};
use splat::content::overrides::Base;
use splat::content::sides::Role;
use splat_content::matching::choices::ChoiceList;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Default)]
pub struct ArrivalOffer {
    /// The groups' read, the encounter and the plan that the rows were made from.
    made: Option<(Revision, Uuid, Revision)>,
    /// The groups that the DM found by search, newest first.
    pub picks: Vec<Uuid>,
    /// Every offered group, for Find a group.
    pub choices: Arc<ChoiceList<Uuid>>,
    by_id: HashMap<Uuid, Arc<RunGroup>>,
    sections: Vec<(&'static str, Vec<Arc<RunGroup>>)>,
    pub serial: u64,
    /// A plan row's group, asked for before the groups had loaded.
    pub requested: Option<Uuid>,
}

impl ArrivalOffer {
    /// A group's name, with its folder when another group has the same name.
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

    /// The groups that show as rows, each once, under their headings.
    pub fn sections(&self) -> &[(&'static str, Vec<Arc<RunGroup>>)] {
        &self.sections
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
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
            ("From group search", picks),
        ];
        self.sections.retain(|(_, groups)| !groups.is_empty());
        self.serial += 1;
    }
}

/// What happens when an initiative field is empty.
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

    /// The typed total, `None` to roll, or why there is neither.
    pub(super) fn total(self, text: &str) -> Result<Option<i64>, &'static str> {
        if text.trim().is_empty() {
            return match self {
                Self::Required => Err("It has no initiative bonus. Type a total."),
                _ => Ok(None),
            };
        }
        let total = design::parse_signed(text.trim()).map(Some);
        total.ok_or(match self {
            Self::Roll => "Enter a whole number, or clear the field to roll.",
            Self::Side => "Enter a whole number, or clear the field to use the side’s initiative.",
            Self::Required => "Enter a whole number.",
        })
    }
}

impl Run {
    /// Make the offer again when the groups, the encounter or the plan changed.
    pub fn refresh_arrivals(&mut self) {
        let inputs = (
            self.groups_read.revision(),
            self.source,
            self.planned.revision(),
        );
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

    /// Show this group's row, with the keyboard in its total.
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
        if self.fight.joins_side(side) {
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
        let typed = self.group_totals.get(&group.id).map_or("", String::as_str);
        let total = self.group_blank_initiative(group).total(typed);
        total.map_err(str::to_owned)
    }

    /// Why this group cannot join now.
    pub fn group_waits(&self, group: &RunGroup) -> Option<String> {
        self.group_total(group).err()
    }

    /// Add, a drop on the list, and Enter in the total.
    pub fn add_group_from_panel(&mut self, id: Uuid) {
        let mut groups = self.groups.iter().flat_map(|groups| groups.iter());
        let Some(group) = groups.find(|group| group.id == id).cloned() else {
            return;
        };
        match self.group_total(&group) {
            Err(reason) => self.error = Some(reason),
            Ok(total) => {
                if self.try_command(Command::AddGroup(group, total)) {
                    self.group_totals.remove(&id);
                }
            }
        }
    }

    /// When the group last joined, and its members.
    pub fn group_summary(&self, group: &RunGroup) -> String {
        let mut words = match self.fight.group_joined(group) {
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

    /// What the fight becomes when the group joins, and the whole of it for the hover.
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
        let rule = self.fight.initiative().grouping.arrival_rule();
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

    /// Weigh the present characters against the present creatures and the group's.
    fn weigh_with(&self, group: &RunGroup) -> Option<(crate::difficulty::Difficulty, u64)> {
        let scale = self.scale.as_ref()?;
        let sides = &self.fight.state().sides;
        let (mut party, mut foes) = (Vec::new(), Vec::new());
        let mut characters = false;
        for p in self.fight.rows() {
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
        // The campaign's party stands in only for a fight that has no character at all.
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
