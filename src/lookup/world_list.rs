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

type Masks<K = GroupKey> = imbl::OrdMap<K, Arc<RoaringBitmap>>;

fn move_note<K: Ord + Clone>(sets: &mut Masks<K>, at: u32, old: Option<K>, new: Option<K>) {
    if old == new {
        return;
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

#[derive(Default, Clone)]
pub(super) struct Groups {
    types: Masks,
    folders: Masks,
    /// Even a story can have a date. Keep the type group within each stage
    /// to read its History rows in date order and the other rows by name.
    stages: Masks<(GroupKey, GroupKey)>,
    paths: matching::Labels,
    dates: std::sync::OnceLock<Order>,
    /// Plain Reminders preserves note number order across edits.
    number_order: Order,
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
        let stage = |item: &Item| {
            world::stories::is_story(item)
                .then(|| (world::stories::group(item), group(&item.entry)))
        };
        move_note(
            &mut self.stages,
            number(at),
            old.and_then(stage),
            stage(item),
        );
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
        move_note(&mut self.types, at, was, now);
        move_note(&mut self.folders, at, old.map(folder), new.map(folder));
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
    /// The groups of a search shown as one flat list. Each part carries
    /// its first row in the list.
    Flat(Arc<Vec<(usize, WorldRows)>>),
    List(Arc<Vec<(usize, usize)>>),
    /// A plain addition can enter this group without changing the place tree.
    Unplaced {
        notes: imbl::Vector<usize>,
        has_place: bool,
    },
}

impl From<Vec<(usize, usize)>> for WorldRows {
    fn from(rows: Vec<(usize, usize)>) -> Self {
        Self(WorldOrder::List(Arc::new(rows)))
    }
}

#[cfg(test)]
impl WorldRows {
    pub(super) fn span_count(&self) -> usize {
        let WorldOrder::Indexed(rows) = &self.0 else {
            panic!("expected an indexed group")
        };
        rows.span_count()
    }
}

impl WorldRows {
    fn flat(parts: impl IntoIterator<Item = Self>) -> Self {
        let mut first = 0;
        let parts = parts
            .into_iter()
            .map(|rows| {
                let start = first;
                first += rows.len();
                (start, rows)
            })
            .collect();
        Self(WorldOrder::Flat(Arc::new(parts)))
    }

    pub fn unplaced(index: &ContentIndex, mut notes: Vec<usize>) -> Self {
        index.sort_positions(&mut notes);
        let has_place = notes
            .iter()
            .any(|&at| world::reader_field(&index.items[at].entry, "in").is_some());
        Self(WorldOrder::Unplaced {
            notes: notes.into_iter().collect(),
            has_place,
        })
    }

    pub fn is_unplaced(&self) -> bool {
        matches!(self.0, WorldOrder::Unplaced { .. })
    }

    pub fn has_unlinked_place(&self) -> bool {
        matches!(
            self.0,
            WorldOrder::Unplaced {
                has_place: true,
                ..
            }
        )
    }

    pub fn insert_unplaced(&mut self, index: &ContentIndex, at: usize) {
        let WorldOrder::Unplaced { notes, has_place } = &mut self.0 else {
            unreachable!("only the unplaced group can receive a plain note");
        };
        let row = notes
            .binary_search_by(|&old| index.compare_items(old, at))
            .expect_err("the new note has no earlier position");
        *has_place |= world::reader_field(&index.items[at].entry, "in").is_some();
        notes.insert(row, at);
    }

    /// Keep the measured rows of a group that still has the same notes in the same order.
    pub fn keeps_order(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (WorldOrder::Indexed(a), WorldOrder::Indexed(b)) => a.same_rows(b),
            (WorldOrder::Tree(a), WorldOrder::Tree(b)) => a.same_rows(b),
            (WorldOrder::Flat(a), WorldOrder::Flat(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((_, a), (_, b))| a.keeps_order(b))
            }
            _ => false,
        }
    }

    /// The one extra row, provided every other member stays in the same order.
    /// The first or last note of its kind can bring or take the whole group.
    pub fn extra_row(&self, other: Option<&Self>, at: usize) -> Option<usize> {
        let Some(other) = other else {
            return (self.len() == 1 && self.get(0)?.0 == at).then_some(0);
        };
        match (&self.0, &other.0) {
            (WorldOrder::Indexed(more), WorldOrder::Indexed(less))
                if more.same_order(less)
                    && more.len() == less.len() + 1
                    && !less.members().contains(number(at))
                    && less.members().is_subset(more.members()) =>
            {
                more.row_of(number(at))
            }
            // A Journal stage or Other notes can combine several kinds of note.
            (WorldOrder::Flat(more), WorldOrder::Flat(less)) => {
                let mut rest = less.iter().peekable();
                let mut extra = None;
                for (first, part) in more.iter() {
                    if rest.next_if(|(_, old)| part.keeps_order(old)).is_some() {
                        continue;
                    }
                    let before = if more.len() == less.len() {
                        Some(&rest.next()?.1)
                    } else {
                        None
                    };
                    let row = part.extra_row(before, at)?;
                    if extra.replace(first + row).is_some() {
                        return None;
                    }
                }
                extra.filter(|_| rest.next().is_none())
            }
            _ => None,
        }
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.len(),
            WorldOrder::Tree(rows) => rows.len(),
            WorldOrder::Flat(parts) => parts.last().map_or(0, |(first, rows)| first + rows.len()),
            WorldOrder::List(rows) => rows.len(),
            WorldOrder::Unplaced { notes: rows, .. } => rows.len(),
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
            WorldOrder::Flat(parts) => Box::new(
                parts
                    .iter()
                    .flat_map(|(_, rows)| rows.all_rows())
                    .map(|(at, _)| (at, 0)),
            ),
            WorldOrder::List(rows) => Box::new(rows.iter().copied()),
            WorldOrder::Unplaced { notes: rows, .. } => Box::new(rows.iter().map(|&at| (at, 0))),
        }
    }

    pub fn get(&self, row: usize) -> Option<(usize, usize)> {
        match &self.0 {
            WorldOrder::Indexed(rows) => Some((rows.get(row)? as usize, 0)),
            WorldOrder::Tree(rows) => rows.get(row),
            WorldOrder::Flat(parts) => {
                let i = parts.partition_point(|(start, _)| *start <= row);
                let (first, rows) = parts.get(i.checked_sub(1)?)?;
                Some((rows.get(row - first)?.0, 0))
            }
            WorldOrder::List(rows) => rows.get(row).copied(),
            WorldOrder::Unplaced { notes: rows, .. } => Some((*rows.get(row)?, 0)),
        }
    }

    pub fn row_of(&self, index: &ContentIndex, at: usize) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.row_of(number(at)),
            WorldOrder::Tree(rows) => rows.row_of(at),
            WorldOrder::Flat(parts) => parts
                .iter()
                .find_map(|(first, rows)| Some(first + rows.row_of(index, at)?)),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| note == at),
            WorldOrder::Unplaced { notes: rows, .. } => rows
                .binary_search_by(|&note| index.compare_items(note, at))
                .ok(),
        }
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        match &self.0 {
            WorldOrder::Indexed(rows) => rows.first_in(of),
            WorldOrder::Tree(rows) => rows.first_in(of),
            WorldOrder::Flat(parts) => parts
                .iter()
                .find_map(|(first, rows)| Some(first + rows.first_in(of)?)),
            WorldOrder::List(rows) => rows.iter().position(|&(note, _)| of.contains(number(note))),
            WorldOrder::Unplaced { notes: rows, .. } => {
                rows.iter().position(|&note| of.contains(number(note)))
            }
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
                    WorldOrder::Tree(tree) => tree.all(),
                    WorldOrder::List(rows) => Arc::unwrap_or_clone(rows),
                    _ => rows.all_rows().collect(),
                };
                (key, rows)
            })
            .collect()
    }

    pub fn in_name_order(&self, shown: RoaringBitmap) -> WorldRows {
        WorldRows(WorldOrder::Indexed(self.tables.by_name.select(shown)))
    }

    /// The ordinary display order before a search splits the rows between
    /// the Journal or Reminders and the other notes.
    fn matching_groups<'a>(
        &'a self,
        of: &'a RoaringBitmap,
        folders: bool,
    ) -> impl Iterator<Item = (&'a GroupKey, RoaringBitmap)> {
        let all = if folders {
            &self.world_order.folders
        } else {
            &self.world_order.types
        };
        all.iter().filter_map(move |(key, group)| {
            let found = group.as_ref() & of;
            (!found.is_empty()).then_some((key, found))
        })
    }

    fn by_name_or_date(&self, key: &GroupKey, found: RoaringBitmap) -> WorldRows {
        if key.0 != 2 || key.1 != HISTORY {
            return self.in_name_order(found);
        }
        let dates = self.world_order.dates.get_or_init(|| {
            let mut events: Vec<_> = self.world_order.types[key]
                .iter()
                .map(|at| at as usize)
                .collect();
            self.sort_events(&mut events);
            Order::of(events.into_iter().map(number))
        });
        WorldRows(WorldOrder::Indexed(dates.select(found)))
    }

    fn place_order(&self, key: &GroupKey, found: &RoaringBitmap) -> Option<places::Tree> {
        if key.0 != 1 {
            return None;
        }
        places::Tree::select(&self.parents, &self.tables.by_name, found)
    }

    /// Groups for a search by type or folder. Locations whose parents
    /// are present and dated events keep their own order.
    pub fn world_list(&self, of: &RoaringBitmap, folders: bool) -> WorldList {
        self.matching_groups(of, folders)
            .map(|(key, found)| {
                let rows = match self.place_order(key, &found) {
                    Some(tree) => WorldRows(WorldOrder::Tree(Arc::new(tree))),
                    None => self.by_name_or_date(key, found),
                };
                (key.clone(), rows)
            })
            .collect()
    }

    /// Only a text search adds a final group of matches outside the Journal.
    pub fn journal_search(&self, of: &RoaringBitmap, others: Option<GroupKey>) -> WorldList {
        let mut rest = others.map(|key| (key, of.clone()));
        let mut parts = BTreeMap::<_, Vec<_>>::new();
        for ((stage, key), mask) in &self.world_order.stages {
            let found = of & mask.as_ref();
            if !found.is_empty() {
                if let Some((_, rest)) = &mut rest {
                    *rest -= &found;
                }
                parts
                    .entry(stage.clone())
                    .or_default()
                    .push(self.by_name_or_date(key, found));
            }
        }
        if let Some((others, rest)) = rest
            && !rest.is_empty()
        {
            parts.insert(
                others,
                self.world_list(&rest, false).into_values().collect(),
            );
        }
        parts
            .into_iter()
            .map(|(key, rows)| (key, WorldRows::flat(rows)))
            .collect()
    }

    fn reminder_targets(&self) -> RoaringBitmap {
        self.stories.reminded() & &self.tables.private
    }

    /// Before a filter or a search, reminder targets follow note number within each type.
    pub fn reminders(&self) -> WorldList {
        let targets = self.reminder_targets();
        let order = &self.world_order.number_order;
        self.matching_groups(&targets, false)
            .map(|(key, found)| {
                (
                    key.clone(),
                    WorldRows(WorldOrder::Indexed(order.select(found))),
                )
            })
            .collect()
    }

    /// A filter keeps the order of all matching locations, including parents with no reminder.
    pub fn reminder_search(&self, of: &RoaringBitmap, others: Option<GroupKey>) -> WorldList {
        let targets = self.reminder_targets();
        let mut groups = WorldList::new();
        let mut rest = Vec::new();
        for (key, found) in self.matching_groups(of, false) {
            let tree = self.place_order(key, &found);
            let rows = |part| match &tree {
                Some(tree) => WorldRows(WorldOrder::Tree(Arc::new(tree.only(part)))),
                None => self.by_name_or_date(key, part),
            };
            let own = &found & &targets;
            if !own.is_empty() {
                groups.insert(key.clone(), WorldRows::flat([rows(own)]));
            }
            if others.is_some() {
                let other = found - &targets;
                if !other.is_empty() {
                    rest.push(rows(other));
                }
            }
        }
        if let Some(others) = others
            && !rest.is_empty()
        {
            groups.insert(others, WorldRows::flat(rest));
        }
        groups
    }
}
