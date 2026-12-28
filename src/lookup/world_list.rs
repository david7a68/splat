//! The groups a World search shows. Each result keeps the same note numbers
//! as the search index. Changing a note moves just that number between groups.
use super::*;
use crate::matching::order::{Order, Ordered};
use crate::matching::shelf::RoaringBitmap;

/// The heading of a list group, in order then by its words.
pub type GroupKey = (u8, String);
/// All rows with their depths, for a tree, a stage or the list of faults.
pub type WorldGroups = BTreeMap<GroupKey, Vec<(usize, usize)>>;
/// The groups of a World list. Search results can stay in the index.
pub type WorldList = BTreeMap<GroupKey, WorldRows>;

type Masks = imbl::OrdMap<GroupKey, Arc<RoaringBitmap>>;

#[derive(Default, Clone)]
pub(super) struct Groups {
    types: Masks,
    folders: Masks,
    paths: matching::Labels,
    dates: std::sync::OnceLock<Order>,
}

fn folder(entry: &Entry) -> GroupKey {
    let folder = entry.path.rsplit_once('/').map_or("", |(folder, _)| folder);
    (3, folder.to_owned())
}

fn group(entry: &Entry) -> GroupKey {
    if entry.kind != "world" {
        return folder(entry);
    }
    let kind = world::world_type(entry);
    if world::when(entry).is_some() {
        (2, HISTORY.to_owned())
    } else if kind == world::WorldType::NPC {
        (0, world::type_group(&kind))
    } else if kind == world::WorldType::LOCATION {
        (1, world::type_group(&kind))
    } else {
        (2, world::type_group(&kind))
    }
}

impl Groups {
    pub(super) fn replace(&mut self, at: usize, old: Option<&Item>, item: &Item) {
        let old = old.filter(|item| item.in_world()).map(|item| &item.entry);
        let new = item.in_world().then_some(&item.entry);
        let before = old.map(|e| &e.path);
        let after = new.map(|e| &e.path);
        if before != after {
            let labels = |path: Option<&String>| path.map(|s| s.to_lowercase());
            self.paths
                .replace(at, labels(before).as_slice(), labels(after).as_slice());
        }
        let at = number(at);
        let was = old.map(group);
        let now = new.map(group);
        if was != now
            || old.and_then(world::when) != new.and_then(world::when)
            || old.map(|e| &e.name) != new.map(|e| &e.name)
        {
            self.dates.take();
        }
        for (sets, old, new) in [
            (&mut self.types, was, now),
            (&mut self.folders, old.map(folder), new.map(folder)),
        ] {
            if old == new {
                continue;
            }
            if let Some(key) = old {
                let set = Arc::make_mut(sets.get_mut(&key).expect("the previous group"));
                set.remove(at);
                if set.is_empty() {
                    sets.remove(&key);
                }
            }
            if let Some(key) = new {
                Arc::make_mut(sets.entry(key).or_default()).insert(at);
            }
        }
    }
}

/// A group from the World list. A search keeps the note numbers in
/// name order. A tree or a chronology can supply its own order.
pub struct WorldRows(WorldOrder);

enum WorldOrder {
    Indexed(Ordered),
    List(Vec<(usize, usize)>),
}

impl From<Vec<(usize, usize)>> for WorldRows {
    fn from(rows: Vec<(usize, usize)>) -> Self {
        Self(WorldOrder::List(rows))
    }
}

impl WorldRows {
    /// A search can keep the measured rows of a group that still has the same notes
    /// in the same order. A new tree or stage has to supply its rows again.
    pub fn keeps_order(&self, other: &Self) -> bool {
        matches!((&self.0, &other.0), (WorldOrder::Indexed(a), WorldOrder::Indexed(b)) if a.same_rows(b))
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.len(),
            WorldOrder::List(rows) => rows.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, row: usize) -> Option<(usize, usize)> {
        match &self.0 {
            WorldOrder::Indexed(rows) => Some((rows.get(row)? as usize, 0)),
            WorldOrder::List(rows) => rows.get(row).copied(),
        }
    }

    pub fn row_of(&self, at: usize) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.row_of(number(at)),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| note == at),
        }
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.first_in(of),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| of.contains(number(note))),
        }
    }
}

impl ContentIndex {
    /// A mentions filter searches every World title, alias and path in name order.
    pub(super) fn mention_options(&self, words: &str) -> WorldRows {
        let world = &self.tables.world_set;
        let shown = if words.is_empty() {
            world.clone()
        } else {
            let names = self.name_words.holding(words);
            (names & world) | self.world_order.paths.holding(words)
        };
        self.in_name_order(shown)
    }

    pub fn world_folder(&self, position: usize) -> GroupKey {
        folder(&self.items[position].entry)
    }

    pub fn world_group_key(&self, position: usize) -> GroupKey {
        group(&self.items[position].entry)
    }

    /// A full read for the list of faults or the tree without a search.
    pub fn world_groups(&self, positions: impl IntoIterator<Item = usize>) -> WorldGroups {
        let of = positions.into_iter().map(number).collect();
        self.world_list(&of, false)
            .into_iter()
            .map(|(key, rows)| {
                let rows = match rows.0 {
                    WorldOrder::Indexed(rows) => rows.positions().map(|at| (at, 0)).collect(),
                    WorldOrder::List(rows) => rows,
                };
                (key, rows)
            })
            .collect()
    }

    pub fn in_name_order(&self, shown: RoaringBitmap) -> WorldRows {
        WorldRows(WorldOrder::Indexed(self.tables.by_name.select(shown)))
    }

    /// Groups for a search by type or folder. Locations whose parents
    /// are present and dated events keep their own order.
    pub fn world_list(&self, of: &RoaringBitmap, folders: bool) -> WorldList {
        let all = if folders {
            &self.world_order.folders
        } else {
            &self.world_order.types
        };
        let mut groups = WorldList::new();
        for (key, group) in all {
            let found = group.as_ref() & of;
            if found.is_empty() {
                continue;
            }
            let tree = key.0 == 1 && !self.parents.is_empty();
            let history = key.0 == 2 && key.1 == HISTORY;
            let rows = if tree {
                let places: Vec<_> = self.tables.by_name.select(found).positions().collect();
                WorldRows::from(self.location_tree(&places))
            } else if history {
                let dates = self.world_order.dates.get_or_init(|| {
                    let mut events: Vec<_> = group.iter().collect();
                    events.sort_unstable_by_key(|&at| self.event_order(at as usize));
                    Order::of(events)
                });
                WorldRows(WorldOrder::Indexed(dates.select(found)))
            } else {
                self.in_name_order(found)
            };
            groups.insert(key.clone(), rows);
        }
        groups
    }
}
