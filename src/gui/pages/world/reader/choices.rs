//! The notes and stat blocks that a value can name.
use super::{Host, SplatRoot, kit, relationships};
use crate::lookup::{ContentIndex, EntryRows, ExactChoice, ItemChoices};
use crate::world::{Creation, SuggestedPlace, WorldType, type_label, world_type};
use gpui::{AnyElement, Context, SharedString};
use splat_content::matching::choices::{ChoiceList, Found};
use std::collections::BTreeSet;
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
        &self.parts(index).0.list
    }

    /// The notes that the value can name. In a list of two parts, the notes of the type that the
    /// value asks for come first: their count, and the heading of the others.
    fn parts<'a>(
        &self,
        index: &'a ContentIndex,
    ) -> (&'a ItemChoices, Option<(usize, &'static str)>) {
        let lists = &index.world_lists;
        let asked = crate::world::field_creation(self.key).map(|new| new.kind());
        let (two, others) = match self.key {
            _ if asked == Some(WorldType::LOCATION) => (&lists.places, "Your own types"),
            _ if asked == Some(WorldType::ORGANIZATION) => (&lists.groups, "Other notes"),
            "new_parent" => return (&lists.parents, None),
            "creature" => return (&lists.creatures, None),
            "member" => return (&lists.members, None),
            _ => return (&lists.notes, None),
        };
        (two, Some((two.list.first_len(), others)))
    }

    /// The campaign's notes that match the words: the first part of the list before the other,
    /// and the best before the rest.
    fn named(&self, index: &ContentIndex, words: &str) -> Matches {
        let (list, parts) = self.parts(index);
        let (ranked, first, named) = index.value_matches(list, words, &self.left_out(index));
        Matches {
            words: words.to_owned(),
            ranked,
            named,
            second_part: parts.map(|(_, others)| (first, others)),
            listed: None,
        }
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

#[derive(Default)]
pub(super) struct Matches {
    /// Every choice, when there are no words.
    listed: Option<Found>,
    ranked: EntryRows,
    /// The matches before the other notes, and the heading of those.
    second_part: Option<(usize, &'static str)>,
    words: String,
    named: ExactChoice,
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
            let list = &list.list;
            let left_out = self.left_out(&index);
            let out: BTreeSet<_> = left_out.iter().filter_map(|id| list.rank(id)).collect();
            let left = |first| first - out.range(..first).count();
            matches.second_part = parts.map(|(first, others)| (left(first), others));
            matches.listed = Some(list.find("", &left_out));
        } else if self.key == "creature" {
            matches.ranked = index.creatures_matching(words, &self.leave_out);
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

    fn preselect(&self, root: &SplatRoot, found: &Option<Matches>, words: &str) -> Option<usize> {
        let Some(found) = found.as_ref().filter(|found| !found.words.is_empty()) else {
            return Some(0);
        };
        let index = root.app.lookup.index()?;
        let first = found.second_part.map_or(0, |(first, _)| first);
        let notes = |from: usize, to| (from..to).filter_map(|row| found.ranked.get(row));
        let tier = |at: usize| Some(index.items[at].name_match(words)?.0);
        let group = notes(0, first).next().and_then(tier);
        let other = notes(first, found.ranked.len()).next().and_then(tier);
        let clear = match (group, other) {
            (None, None) => true,
            (None, _) => index.unique_first(notes(first, found.ranked.len()), words),
            // Another note with a better name is not passed over in silence.
            (Some(group), other) => {
                let first_fits = other.is_none_or(|other| group <= other);
                first_fits && index.unique_first(notes(0, first), words)
            }
        };
        // Nor is one that shares a title or an alias with the first, in the other part.
        let same = found
            .ranked
            .get(0)
            .is_some_and(|at| index.also_named(&found.ranked, at));
        (clear && !same && !matches!(found.named, ExactChoice::Note(_))).then_some(0)
    }

    fn second_part(&self, found: &Option<Matches>) -> Option<(usize, &'static str)> {
        found.as_ref()?.second_part
    }

    fn allow_create(&self, root: &SplatRoot, found: &Option<Matches>, words: &str) -> bool {
        let free =
            |found: &Matches| matches!(found.named, ExactChoice::Nothing | ExactChoice::Partial);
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
            ExactChoice::Row => return None,
            ExactChoice::Note(at) => self.why_not(&index, at),
            ExactChoice::Nothing | ExactChoice::Partial => {
                let plan = self.creation(root, name);
                let plan = plan.filter(|plan| creates || matches!(plan, Creation::Taken(_)));
                plan?.made().err()?
            }
        };
        Some(why.into())
    }

    fn create_detail(&self, root: &SplatRoot, words: &str) -> Option<kit::picker::Detail> {
        let (path, _) = self.creation(root, words)?.made().ok()?;
        Some(kit::picker::Detail::Path(path.into()))
    }

    fn no_match_for_create(&self, found: &Option<Matches>) -> Option<&'static str> {
        if found.as_ref()?.named != ExactChoice::Partial {
            return None;
        }
        let kind = crate::world::field_creation(self.key)?.kind();
        Some(if kind == WorldType::LOCATION {
            "No matching place."
        } else {
            "No matching choice."
        })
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
            let at = found.ranked.get(row)?;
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
            let tied = near.any(|other| tier(other) == tier(at));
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
            None => found.ranked.position(&index, *key),
        }
    }
}
