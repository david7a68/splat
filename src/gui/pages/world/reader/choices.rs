//! The notes and stat blocks that a value can name.
use super::{SplatRoot, kit};
use crate::lookup::ContentIndex;
use crate::world::{SuggestedPlace, type_label, world_type};
use gpui::{AnyElement, Context};
use splat_content::matching::choices::{ChoiceList, Found};
use std::collections::BTreeSet;
use std::ops::Range;
use uuid::Uuid;

pub(crate) const NEEDS_TYPE: &str = "Give this note a type in World before linking it here.";

pub(super) struct ValueChoices {
    pub(super) key: &'static str,
    pub(super) leave_out: Vec<Uuid>,
}

pub(crate) fn place_choices(note: Uuid) -> impl kit::PickerSource<SplatRoot, Key = Uuid> {
    ValueChoices {
        key: "new_parent",
        leave_out: vec![note],
    }
}

pub(crate) fn creation_place(
    id: &'static str,
    current: Option<&SuggestedPlace>,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot, Option<SuggestedPlace>) + 'static,
) -> Option<AnyElement> {
    if current.is_none() && !SuggestedPlace::available(index) {
        return None;
    }
    let source = place_choices(Uuid::nil());
    let current = kit::world_type::Place::Suggested(current);
    Some(kit::world_type::place(
        id,
        current,
        index,
        source,
        cx,
        move |root, place| {
            let place = place
                .and_then(|id| SuggestedPlace::picked(root.app.lookup.index().as_deref()?, id));
            choose(root, place);
        },
    ))
}

impl ValueChoices {
    fn list<'a>(&self, index: &'a ContentIndex) -> &'a ChoiceList<Uuid> {
        let choices = &index.world_lists;
        match self.key {
            "in" | "home" | "connected_locations" | "territory" | "relevant_locations" => {
                &choices.places
            }
            "part_of" | "controlled_by" | "allies" | "rivals" | "involved_parties" => {
                &choices.groups
            }
            "new_parent" => &choices.parents,
            "creature" => &choices.creatures,
            "member" => &choices.members,
            _ => &choices.notes,
        }
    }

    /// The count of groups at the start of the list, when the groups come first.
    fn groups(&self, index: &ContentIndex) -> Option<usize> {
        let lists = &index.world_lists;
        std::ptr::eq(self.list(index), &*lists.groups).then_some(lists.group_count)
    }

    /// The campaign's notes that match the words, the groups first where they come first, then
    /// the best. The flag says that a note with exactly this name cannot be the value.
    fn notes(&self, index: &ContentIndex, words: &str) -> (Vec<usize>, usize, bool) {
        let groups = self.groups(index);
        let names = index.filter_options(crate::lookup::filters::Op::Mentions);
        let found = names.find(words, &[]);
        let list = self.list(index);
        let mut unavailable = false;
        let mut ranked = Vec::new();
        for row in 0..found.len() {
            let at = found.place(row).and_then(|place| names.key_at(place));
            let Some(&at) = at else { continue };
            let item = &index.items[at];
            let Some((tier, _)) = item.name_match(words) else {
                continue;
            };
            if !item.is_private() {
                continue;
            }
            let id = item.entry.id;
            let excluded = self.leave_out.contains(&id);
            let place = list.place(&id).filter(|_| !excluded);
            if place.is_none() {
                if self.key == "new_parent" || tier != 0 {
                    continue;
                }
                unavailable = true;
                if excluded {
                    continue;
                }
            }
            let place = place.unwrap_or(usize::MAX);
            let other = groups.is_some_and(|groups| place >= groups);
            ranked.push((other, tier, place, at));
        }
        ranked.sort_unstable();
        let first = ranked.partition_point(|(other, ..)| !other);
        let ranked = ranked.into_iter().map(|(.., at)| at);
        (ranked.collect(), first, unavailable)
    }
}

#[derive(Default)]
pub(super) struct Matches {
    /// Every choice, when there are no words.
    listed: Option<Found>,
    ranked: Vec<usize>,
    /// The matches before the other notes.
    groups: usize,
    words: String,
    unavailable: bool,
}

impl kit::PickerSource<SplatRoot> for ValueChoices {
    type Key = Uuid;
    type Matches = Option<Matches>;
    type Revision = Option<u64>;

    fn revision(&self, root: &SplatRoot) -> Option<u64> {
        root.app.lookup.index().map(|index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Option<Matches> {
        let index = root.app.lookup.index()?;
        let mut matches = Matches::default();
        if words.trim().is_empty() {
            let list = self.list(&index);
            matches.groups = self.groups(&index).unwrap_or_default();
            let out: BTreeSet<_> = self
                .leave_out
                .iter()
                .filter_map(|id| list.place(id))
                .collect();
            matches.groups -= out.range(..matches.groups).count();
            matches.listed = Some(list.find("", &self.leave_out));
        } else if self.key == "creature" {
            matches.ranked = index.creatures_matching(words, usize::MAX);
            let left_out = |&at: &usize| self.leave_out.contains(&index.items[at].entry.id);
            matches.ranked.retain(|at| !left_out(at));
        } else {
            (matches.ranked, matches.groups, matches.unavailable) = self.notes(&index, words);
            matches.words = words.to_owned();
        }
        Some(matches)
    }

    fn count(&self, found: &Option<Matches>) -> usize {
        let count = |found: &Matches| found.listed.as_ref().map(Found::len);
        found
            .as_ref()
            .map_or(0, |found| count(found).unwrap_or(found.ranked.len()))
    }

    fn ranked(&self, _: &Option<Matches>) -> bool {
        self.key != "creature"
    }

    fn preselect(
        &self,
        root: &SplatRoot,
        found: &Option<Matches>,
        words: &str,
        _: bool,
    ) -> Option<usize> {
        let Some(found) = found.as_ref().filter(|found| !found.words.is_empty()) else {
            return Some(0);
        };
        let index = root.app.lookup.index()?;
        let (groups, others) = found.ranked.split_at(found.groups);
        let tier = |notes: &[usize]| Some(index.items[*notes.first()?].name_match(words)?.0);
        let clear = match (tier(groups), tier(others)) {
            (None, None) => true,
            (None, _) => index.unique_first(others, words),
            // Another note with a better name is not passed over in silence.
            (Some(group), other) => {
                index.unique_first(groups, words) && other.is_none_or(|other| group <= other)
            }
        };
        (!found.unavailable && clear).then_some(0)
    }

    fn second_part(&self, found: &Option<Matches>) -> Option<(usize, &'static str)> {
        Some((found.as_ref()?.groups, "Other notes"))
    }

    fn allow_create(&self, _: &SplatRoot, found: &Option<Matches>, words: &str) -> bool {
        let available = found.as_ref().is_some_and(|found| !found.unavailable);
        available && !crate::lookup::filters::Query::parse(words).filtered()
    }

    fn create_detail(&self, root: &SplatRoot, words: &str) -> Option<kit::picker::Detail> {
        let kind = crate::world::field_creation(self.key)?.kind();
        let index = root.app.lookup.index()?;
        let path = crate::world::new_entry_path(Some(&index), words, &kind);
        Some(kit::picker::Detail::Path(path.into()))
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Option<Matches>,
        range: Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        use kit::picker::Detail;
        let (Some(index), Some(found)) = (root.app.lookup.index(), found) else {
            return Vec::new();
        };
        let list = self.list(&index);
        let choice = |row| {
            let file = match self.key {
                "creature" => Detail::Words,
                _ => Detail::Path,
            };
            kit::PickerRow::choice(row, Some("Note"), file)
        };
        if let Some(listed) = &found.listed {
            return list.rows(listed, range).into_iter().map(choice).collect();
        }
        let tier = |at: usize| Some(index.items[at].name_match(&found.words)?.0);
        let note = |row: usize| {
            let at = *found.ranked.get(row)?;
            let item = &index.items[at];
            let entry = &item.entry;
            if self.key == "creature" {
                return list.get(&entry.id).map(choice);
            }
            let alias = item.matched_alias(&found.words);
            let mut words = match alias {
                Some(alias) => format!("{alias} → {}", entry.name),
                None => entry.name.clone(),
            };
            let near = [row.wrapping_sub(1), row + 1];
            let mut near = near.iter().filter_map(|&row| found.ranked.get(row));
            let tied = near.any(|&other| tier(other) == tier(at));
            let blocked = list.place(&entry.id).is_none();
            let detail = (alias.is_some() || tied || blocked).then(|| {
                words.push_str(&format!(" · {}", type_label(&world_type(entry))));
                if blocked {
                    words.push_str(" · Unavailable");
                }
                Detail::Path(entry.path.clone().into())
            });
            Some(kit::PickerRow {
                key: entry.id,
                words: words.into(),
                detail,
            })
        };
        range.filter_map(note).collect()
    }

    fn position(&self, root: &SplatRoot, found: &Option<Matches>, key: &Uuid) -> Option<usize> {
        let (index, found) = (root.app.lookup.index()?, found.as_ref()?);
        match &found.listed {
            Some(listed) => self.list(&index).position(listed, key),
            None => {
                let mut ranked = found.ranked.iter();
                ranked.position(|&at| index.items[at].entry.id == *key)
            }
        }
    }
}
