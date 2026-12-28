use crate::content::loot::Loot;
use crate::roll_table::{Table, TableRoll, tables_in};
use imbl::{OrdMap, Vector};
use splat_content::matching::choices::ChoiceList;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub path: String,
    pub lower: String,
    pub link: String,
    pub detail: String,
    pub source: String,
    pub facts: splat_content::content::creature_filter::Facets,
}

/// The link of a selectable item resolves to that item alone. Keep the source
/// order for equal titles. A change to the item's words or facts keeps its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemList {
    order: Arc<Vec<String>>,
    by_link: OrdMap<String, Arc<Item>>,
}

impl FromIterator<Item> for ItemList {
    fn from_iter<I: IntoIterator<Item = Item>>(items: I) -> Self {
        let mut order = Vec::new();
        let mut by_link = OrdMap::new();
        for item in items {
            order.push(item.link.clone());
            by_link.insert(item.link.clone(), Arc::new(item));
        }
        Self {
            order: Arc::new(order),
            by_link,
        }
    }
}

impl std::ops::Index<usize> for ItemList {
    type Output = Item;
    fn index(&self, at: usize) -> &Item {
        &self.by_link[&self.order[at]]
    }
}

impl ItemList {
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Item> {
        self.order.iter().map(|key| self.by_link[key].as_ref())
    }

    /// A picker can miss several saves. The map skips unchanged branches even
    /// when the reader still has the snapshot from before the first save.
    pub fn changes<'a>(&'a self, next: &'a Self) -> Option<Vec<(&'a Item, &'a Item)>> {
        if !Arc::ptr_eq(&self.order, &next.order) {
            return None;
        }
        self.by_link
            .diff(&next.by_link)
            .map(|diff| match diff {
                imbl::ordmap::DiffItem::Update {
                    old: (_, old),
                    new: (_, new),
                } => Some((old.as_ref(), new.as_ref())),
                _ => None,
            })
            .collect()
    }
}

/// One choice per key. Within a key, the first file by path wins even if its
/// table is broken. Keep the other files in case the first one loses the key.
#[derive(Clone, Default)]
pub struct Tables {
    files: OrdMap<String, Vector<Arc<Table>>>,
    keys: Arc<Vector<String>>,
    choices: Arc<OnceLock<TableChoices>>,
}

struct TableChoices {
    list: ChoiceList<String>,
    differences: Vec<Vec<usize>>,
}

/// The keys of one name are unique and sorted. Find the first byte that
/// tells them apart, then repeat for keys still alike up to that byte.
fn key_differences(tables: &[&Table], differences: &mut [Vec<usize>], from: usize) {
    if tables.len() < 2 {
        return;
    }
    let first = tables[0].key.as_bytes();
    let last = tables[tables.len() - 1].key.as_bytes();
    let at = from
        + first[from..]
            .iter()
            .zip(&last[from..])
            .take_while(|(a, b)| a == b)
            .count();
    for row in differences.iter_mut() {
        row.push(at);
    }
    let part = |table: &Table| table.key.as_bytes().get(at).copied();
    let mut start = 0;
    for group in tables.chunk_by(|a, b| part(a) == part(b)) {
        key_differences(group, &mut differences[start..start + group.len()], at + 1);
        start += group.len();
    }
}

// Looking at the choices cannot change whether two snapshots agree.
impl PartialEq for Tables {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files && self.keys == other.keys
    }
}

impl std::fmt::Debug for Tables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tables")
            .field("files", &self.files)
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

impl FromIterator<Table> for Tables {
    fn from_iter<I: IntoIterator<Item = Table>>(tables: I) -> Self {
        let mut result = Self::default();
        for table in tables {
            result.put(table);
        }
        result.keys = Arc::new(result.files.keys().cloned().collect());
        result
    }
}

impl Tables {
    pub fn of(sources: Option<&Sources>) -> &Self {
        static EMPTY: std::sync::LazyLock<Tables> = std::sync::LazyLock::new(Tables::default);
        sources.map_or(&EMPTY, |sources| &sources.tables)
    }

    pub fn in_campaign<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        // Resolve repeated markers within one file in source order.
        notes
            .into_iter()
            .flat_map(|note| tables_in([note]))
            .collect()
    }

    /// Did the name or file shown for this key change?
    fn put(&mut self, table: Table) -> bool {
        let files = self.files.entry(table.key.clone()).or_default();
        match files.binary_search_by(|other| other.path.cmp(&table.path)) {
            Ok(at) => {
                let renamed = at == 0 && files[at].name() != table.name();
                files[at] = Arc::new(table);
                renamed
            }
            Err(at) => {
                files.insert(at, Arc::new(table));
                at == 0
            }
        }
    }

    /// Replace the contribution of one private note. An edit to prose outside
    /// its tables can leave even the previous table results in use.
    pub fn replace(&mut self, path: &str, before: &str, after: &str) -> bool {
        let old = tables_in([(path, before)]);
        let new = tables_in([(path, after)]);
        if old == new {
            return false;
        }
        let mut gone: std::collections::BTreeSet<_> =
            old.into_iter().map(|table| table.key).collect();
        let mut names_changed = false;
        for table in new {
            gone.remove(&table.key);
            if !self.files.contains_key(&table.key) {
                Arc::make_mut(&mut self.keys).insert_ord(table.key.clone());
            }
            names_changed |= self.put(table);
        }
        for key in gone {
            if let Some(files) = self.files.get_mut(&key)
                && let Ok(at) = files.binary_search_by(|entry| entry.path.as_str().cmp(path))
            {
                files.remove(at);
                names_changed |= at == 0;
                if files.is_empty() {
                    self.files.remove(&key);
                    if let Ok(at) = self.keys.binary_search(&key) {
                        Arc::make_mut(&mut self.keys).remove(at);
                    }
                }
            }
        }
        if names_changed {
            self.choices = Default::default();
        }
        true
    }

    /// The journey picker is shared by Timeline and the session plan. A change
    /// to dice or a result keeps both the order and the search index.
    pub fn choices(&self) -> &ChoiceList<String> {
        &self.table_choices().list
    }

    /// Bytes where this key differs from others under the same name.
    pub fn key_differences(&self, at: usize) -> &[usize] {
        &self.table_choices().differences[at]
    }

    fn table_choices(&self) -> &TableChoices {
        self.choices.get_or_init(|| {
            let mut tables: Vec<_> = self.iter().collect();
            // Keep key order within a name.
            tables.sort_by_key(|table| table.name());
            let mut differences = vec![Vec::new(); tables.len()];
            let mut at = 0;
            for group in tables.chunk_by(|a, b| a.name() == b.name()) {
                key_differences(group, &mut differences[at..at + group.len()], 0);
                at += group.len();
            }
            let list = ChoiceList::new(tables.into_iter().map(|table| {
                (
                    table.key.clone(),
                    table.name().to_owned(),
                    Some(table.source()),
                )
            }));
            TableChoices { list, differences }
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(String::as_str)
    }

    pub fn shares_keys(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.keys, &other.keys)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn table(&self, key: &str) -> Option<&Table> {
        self.files.get(key)?.front().map(Arc::as_ref)
    }

    pub fn get(&self, at: usize) -> Option<&Table> {
        self.table(self.keys.get(at)?)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Table> + Clone {
        self.files.iter().map(|(_, files)| files[0].as_ref())
    }
}

impl std::ops::Index<usize> for Tables {
    type Output = Table;
    fn index(&self, at: usize) -> &Table {
        &self.files[&self.keys[at]][0]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sources {
    pub tables: Tables,
    pub items: Arc<ItemList>,
}

impl Sources {
    /// A new link, name or owner needs the full list of choices again.
    pub fn replace_item(&mut self, next: Item) -> Option<bool> {
        let old = self.items.by_link.get(&next.link)?.as_ref();
        if old.name != next.name
            || old.lower != next.lower
            || old.source != next.source
            || old.path != next.path
        {
            return None;
        }
        if old == &next {
            return Some(false);
        }
        Arc::make_mut(&mut self.items)
            .by_link
            .insert(next.link.clone(), Arc::new(next));
        Some(true)
    }

    /// When the caller supplies a priority order, keep the first table it gave for each key.
    pub fn tables_from<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Tables {
        tables_in(notes).into_iter().collect()
    }

    pub fn roll(&self, key: &str) -> Result<TableRoll, String> {
        let table = self.table(key);
        let gone = || format!("No roll table has the key “{key}”.");
        table.ok_or_else(gone)?.roll(None)
    }

    pub fn table(&self, key: &str) -> Option<&Table> {
        self.tables.table(key)
    }

    pub fn problem(&self, key: &str) -> Option<String> {
        self.roll(key).err()
    }

    pub fn missing<'a>(&self, lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut keys = Vec::new();
        for line in lines {
            if let Loot::Roll { key, .. } = Loot::parse(line)
                && self.problem(&key).is_some()
                && !keys.contains(&key)
            {
                keys.push(key);
            }
        }
        keys
    }
}
