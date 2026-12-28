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

/// Unreadable files in scan order. A search and a suggested new name use the same paths.
#[derive(Default)]
pub struct BrokenPaths {
    names: matching::NameList,
    positions: HashMap<String, usize>,
    files: HashMap<String, usize>,
}

impl BrokenPaths {
    pub(super) fn new(rows: &[(String, String)]) -> Self {
        let names = matching::NameList::new(rows.iter().map(|(path, _)| path.as_str()));
        let mut positions = HashMap::new();
        let mut files = HashMap::new();
        for (at, (path, _)) in rows.iter().enumerate() {
            positions.entry(path.clone()).or_insert(at);
            let [name, _] = file_keys(path);
            files.entry(name).or_insert(at);
        }
        Self {
            names,
            positions,
            files,
        }
    }

    pub fn position(&self, path: &str) -> Option<usize> {
        self.positions.get(path).copied()
    }

    pub fn matching(&self, search: &str) -> matching::Shown {
        self.names
            .holding_each(search.to_lowercase().split_whitespace())
    }
}

impl ContentIndex {
    /// The first unreadable file with this name, as in the repair list.
    pub fn unread_with_file(&self, name: &str) -> Option<&str> {
        let name = splat::content::links::fold(name);
        let at = self.broken_paths.files.get(&name)?;
        Some(&self.broken_world[*at].0)
    }
}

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
#[derive(Clone)]
pub struct WorldRows(WorldOrder);

#[derive(Clone)]
enum WorldOrder {
    Indexed(Ordered),
    Tree(Arc<places::Tree>),
    List(Arc<Vec<(usize, usize)>>),
    /// A plain addition can enter this group without changing the place tree.
    Unplaced(imbl::Vector<usize>),
}

impl From<Vec<(usize, usize)>> for WorldRows {
    fn from(rows: Vec<(usize, usize)>) -> Self {
        Self(WorldOrder::List(Arc::new(rows)))
    }
}

impl WorldRows {
    pub fn unplaced(index: &ContentIndex, mut notes: Vec<usize>) -> Self {
        index.sort_positions(&mut notes);
        Self(WorldOrder::Unplaced(notes.into_iter().collect()))
    }

    pub fn is_unplaced(&self) -> bool {
        matches!(self.0, WorldOrder::Unplaced(_))
    }

    pub fn insert_unplaced(&mut self, index: &ContentIndex, at: usize) {
        let WorldOrder::Unplaced(notes) = &mut self.0 else {
            unreachable!("only the unplaced group can receive a plain note");
        };
        let row = notes
            .binary_search_by(|&old| index.compare_items(old, at))
            .expect_err("the new note has no earlier position");
        notes.insert(row, at);
    }

    /// A search can keep the measured rows of a group that still has the same notes
    /// in the same order. A new tree or stage has to supply its rows again.
    pub fn keeps_order(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (WorldOrder::Indexed(a), WorldOrder::Indexed(b)) => a.same_rows(b),
            (WorldOrder::Tree(a), WorldOrder::Tree(b)) => a.same_rows(b),
            _ => false,
        }
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.len(),
            WorldOrder::Tree(rows) => rows.len(),
            WorldOrder::List(rows) => rows.len(),
            WorldOrder::Unplaced(rows) => rows.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A caller reading the whole group should walk a deep tree once
    /// instead of following the path from its root for every row.
    pub fn all_rows(&self) -> Box<dyn Iterator<Item = (usize, usize)> + '_> {
        match &self.0 {
            WorldOrder::Indexed(rows) => Box::new(rows.all_positions().map(|at| (at, 0))),
            WorldOrder::Tree(tree) => Box::new(tree.all().into_iter()),
            WorldOrder::List(rows) => Box::new(rows.iter().copied()),
            WorldOrder::Unplaced(rows) => Box::new(rows.iter().map(|&at| (at, 0))),
        }
    }

    pub fn get(&self, row: usize) -> Option<(usize, usize)> {
        match &self.0 {
            WorldOrder::Indexed(rows) => Some((rows.get(row)? as usize, 0)),
            WorldOrder::Tree(rows) => rows.get(row),
            WorldOrder::List(rows) => rows.get(row).copied(),
            WorldOrder::Unplaced(rows) => Some((*rows.get(row)?, 0)),
        }
    }

    pub fn row_of(&self, index: &ContentIndex, at: usize) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.row_of(number(at)),
            WorldOrder::Tree(rows) => rows.row_of(at),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| note == at),
            WorldOrder::Unplaced(rows) => rows
                .binary_search_by(|&note| index.compare_items(note, at))
                .ok(),
        }
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.first_in(of),
            WorldOrder::Tree(rows) => rows.first_in(of),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| of.contains(number(note))),
            WorldOrder::Unplaced(rows) => rows.iter().position(|&note| of.contains(number(note))),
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
                    WorldOrder::Indexed(rows) => rows.all_positions().map(|at| (at, 0)).collect(),
                    WorldOrder::Tree(tree) => tree.all(),
                    WorldOrder::List(rows) => Arc::unwrap_or_clone(rows),
                    WorldOrder::Unplaced(rows) => rows.into_iter().map(|at| (at, 0)).collect(),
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
            let history = key.0 == 2 && key.1 == HISTORY;
            let rows = if key.0 == 1
                && let Some(tree) =
                    places::Tree::select(&self.parents, &self.tables.by_name, &found)
            {
                WorldRows(WorldOrder::Tree(Arc::new(tree)))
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
