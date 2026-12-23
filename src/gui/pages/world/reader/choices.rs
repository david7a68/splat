//! The notes and stat blocks that a value can name.
use super::{Host, SplatRoot, kit, relationships};
use crate::lookup::ContentIndex;
use crate::world::{Creation, SuggestedPlace, WorldType, type_label, world_type};
use gpui::{AnyElement, Context, SharedString};
use splat_content::matching::choices::{ChoiceList, Found};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use uuid::Uuid;

pub(super) struct ValueChoices {
    pub(super) key: &'static str,
    /// The note of the value, then the notes that the value has already.
    pub(super) leave_out: Vec<Uuid>,
    /// Where the value stands, when a new note can be made for it.
    creates: Option<Host>,
}

/// What the Place of a note can name.
pub(crate) fn place_choices(note: Uuid) -> impl kit::PickerSource<SplatRoot, Key = Uuid> {
    ValueChoices::new("in", [note])
}

/// The locations that can hold a new note.
pub(crate) fn new_place_choices(note: Uuid) -> impl kit::PickerSource<SplatRoot, Key = Uuid> {
    ValueChoices::new("new_parent", [note])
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
    let source = new_place_choices(Uuid::nil());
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
    pub(super) fn new(key: &'static str, leave_out: impl Into<Vec<Uuid>>) -> Self {
        Self {
            key,
            leave_out: leave_out.into(),
            creates: None,
        }
    }

    pub(super) fn creating(mut self, host: Host) -> Self {
        self.creates = Some(host);
        self
    }

    /// What Create does with the typed name.
    fn creation(&self, root: &SplatRoot, name: &str) -> Option<Creation> {
        let (host, note) = (self.creates?, *self.leave_out.first()?);
        let new = relationships::creation(root, host, note, self.key, name)?;
        let index = root.app.lookup.index()?;
        Some(Creation::of(&index, note, self.key, &new))
    }

    /// The notes that are no choice: the note of the value, then the notes that it has already.
    fn left_out(&self, index: &ContentIndex) -> Vec<Uuid> {
        let members = self.leave_out.first().filter(|_| self.key == "member");
        let members = members.into_iter().flat_map(|group| index.members(*group));
        let members = members.map(|&at| index.items[at].entry.id);
        self.leave_out.iter().copied().chain(members).collect()
    }

    fn list<'a>(&self, index: &'a ContentIndex) -> &'a ChoiceList<Uuid> {
        self.parts(index).0
    }

    /// The notes that the value can name. In a list of two parts, the notes of the type that the
    /// value asks for come first: their count, and the heading of the others.
    fn parts<'a>(
        &self,
        index: &'a ContentIndex,
    ) -> (&'a ChoiceList<Uuid>, Option<(usize, &'static str)>) {
        let lists = &index.world_lists;
        let (two, others) = match self.key {
            "in" | "home" | "connected_locations" | "territory" | "relevant_locations" => {
                (&lists.places, "Your own types")
            }
            "part_of" | "controlled_by" | "allies" | "rivals" | "involved_parties" => {
                (&lists.groups, "Other notes")
            }
            "new_parent" => return (&lists.parents, None),
            "creature" => return (&lists.creatures, None),
            "member" => return (&lists.members, None),
            _ => return (&lists.notes, None),
        };
        (&two.notes, Some((two.first, others)))
    }

    /// The campaign's notes that match the words: the first part of the list before the other,
    /// and the best before the rest.
    fn named(&self, index: &ContentIndex, words: &str) -> Matches {
        let names = index.filter_options(crate::lookup::filters::Op::Mentions);
        let hits = names.find(words, &[]);
        let (list, parts) = self.parts(index);
        let left_out: HashSet<_> = self.left_out(index).into_iter().collect();
        let mut found = Matches {
            words: words.to_owned(),
            ..Matches::default()
        };
        let mut ranked = Vec::new();
        for row in 0..hits.len() {
            let at = hits.place(row).and_then(|place| names.key_at(place));
            let Some(&at) = at else { continue };
            let item = &index.items[at];
            let Some((tier, _)) = item.name_match(words).filter(|_| item.is_private()) else {
                continue;
            };
            let id = item.entry.id;
            if let Some(place) = list.place(&id).filter(|_| !left_out.contains(&id)) {
                let other = parts.is_some_and(|(first, _)| place >= first);
                ranked.push((other, tier, place, at));
            }
        }
        ranked.sort_unstable();
        for at in index.notes_named(words) {
            if ranked.iter().any(|&(.., row)| row == at) {
                found.named = Named::Row;
                break;
            }
            found.named = Named::Note(at);
        }
        let first = ranked.partition_point(|(other, ..)| !other);
        found.second_part = parts.map(|(_, others)| (first, others));
        found.ranked = ranked.into_iter().map(|(.., at)| at).collect();
        found
    }

    /// Why the note `at` is no choice of the value.
    fn why_not(&self, index: &ContentIndex, at: usize) -> String {
        let entry = &index.items[at].entry;
        let (name, kind) = (&entry.name, world_type(entry));
        match self.left_out(index).iter().position(|id| *id == entry.id) {
            Some(0) => return format!("“{name}” is this note."),
            Some(_) => return format!("“{name}” is linked here already."),
            None => {}
        }
        if entry.kind != "world" || kind.is_none() {
            return format!("“{name}” has no type. Give it a type in World first.");
        }
        if self.key == "new_parent" && kind == WorldType::LOCATION {
            return format!("“{name}” cannot hold a new note. Open it in World to see why.");
        }
        let asked = match self.key {
            "member" => "an NPC",
            _ => "a location",
        };
        let kind = type_label(&kind);
        format!("“{name}” is not {asked}. Its type is {kind}.")
    }
}

/// What has exactly the typed name, as its name or an alias.
#[derive(Clone, Copy, Default, PartialEq)]
enum Named {
    /// Nothing, so a new note can have it.
    #[default]
    Nothing,
    Row,
    /// A note that is no choice.
    Note(usize),
}

#[derive(Default)]
pub(super) struct Matches {
    /// Every choice, when there are no words.
    listed: Option<Found>,
    ranked: Vec<usize>,
    /// The matches before the other notes, and the heading of those.
    second_part: Option<(usize, &'static str)>,
    words: String,
    named: Named,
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
            let (list, parts) = self.parts(&index);
            let left_out = self.left_out(&index);
            let out: BTreeSet<_> = left_out.iter().filter_map(|id| list.place(id)).collect();
            let left = |first| first - out.range(..first).count();
            matches.second_part = parts.map(|(first, others)| (left(first), others));
            matches.listed = Some(list.find("", &left_out));
        } else if self.key == "creature" {
            matches.ranked = index.creatures_matching(words, usize::MAX);
            let left_out = |&at: &usize| self.leave_out.contains(&index.items[at].entry.id);
            matches.ranked.retain(|at| !left_out(at));
        } else {
            matches = self.named(&index, words);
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
        let first = found.second_part.map_or(0, |(first, _)| first);
        let (groups, others) = found.ranked.split_at(first);
        let tier = |notes: &[usize]| Some(index.items[*notes.first()?].name_match(words)?.0);
        let clear = match (tier(groups), tier(others)) {
            (None, None) => true,
            (None, _) => index.unique_first(others, words),
            // Another note with a better name is not passed over in silence.
            (Some(group), other) => {
                let first = other.is_none_or(|other| group <= other);
                first && index.unique_first(groups, words)
            }
        };
        // Nor is one with the same title or alias, in the other part.
        let same = found.ranked.first().is_some_and(|first| {
            let item = &index.items[*first];
            let names = [Some(&*item.entry.name), item.matched_alias(words)];
            let mut named = names
                .into_iter()
                .flatten()
                .flat_map(|n| index.notes_named(n));
            named.any(|at| at != *first && found.ranked.contains(&at))
        });
        (clear && !same && !matches!(found.named, Named::Note(_))).then_some(0)
    }

    fn second_part(&self, found: &Option<Matches>) -> Option<(usize, &'static str)> {
        found.as_ref()?.second_part
    }

    fn allow_create(&self, root: &SplatRoot, found: &Option<Matches>, words: &str) -> bool {
        let free = |found: &Matches| found.named == Named::Nothing;
        let free = found.as_ref().is_some_and(free);
        let taken = || matches!(self.creation(root, words), Some(Creation::Taken(_)));
        free && !crate::lookup::filters::Query::parse(words).filtered() && !taken()
    }

    fn unusable(
        &self,
        root: &SplatRoot,
        found: &Option<Matches>,
        name: &str,
        creates: bool,
    ) -> Option<SharedString> {
        let (index, found) = (root.app.lookup.index()?, found.as_ref()?);
        let why = match found.named {
            Named::Row => return None,
            Named::Note(at) => self.why_not(&index, at),
            Named::Nothing => {
                let plan = self.creation(root, name);
                let plan = plan.filter(|plan| creates || matches!(plan, Creation::Taken(_)));
                plan?.made(&index).err()?
            }
        };
        Some(why.into())
    }

    fn create_detail(&self, root: &SplatRoot, words: &str) -> Option<kit::picker::Detail> {
        let index = root.app.lookup.index()?;
        let (path, _) = self.creation(root, words)?.made(&index).ok()?;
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
            let detail = (alias.is_some() || tied).then(|| {
                words.push_str(&format!(" · {}", type_label(&world_type(entry))));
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
