use crate::content::loot::Loot;
use crate::roll_table::{Table, TableRoll, tables_in};
use imbl::{OrdMap, Vector};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub lower: String,
    pub link: String,
    pub detail: String,
    pub source: String,
    pub facts: splat_content::content::creature_filter::Facets,
}

/// One choice per key. Within a key, the first file by path wins even if its
/// table is broken. Keep the other files in case the first one loses the key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    files: OrdMap<String, Vector<Arc<Table>>>,
    keys: Arc<Vector<String>>,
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

    fn put(&mut self, table: Table) {
        let files = self.files.entry(table.key.clone()).or_default();
        match files.binary_search_by(|other| other.path.cmp(&table.path)) {
            Ok(at) => files[at] = Arc::new(table),
            Err(at) => files.insert(at, Arc::new(table)),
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
        for table in new {
            gone.remove(&table.key);
            if !self.files.contains_key(&table.key) {
                Arc::make_mut(&mut self.keys).insert_ord(table.key.clone());
            }
            self.put(table);
        }
        for key in gone {
            if let Some(files) = self.files.get_mut(&key)
                && let Ok(at) = files.binary_search_by(|entry| entry.path.as_str().cmp(path))
            {
                files.remove(at);
                if files.is_empty() {
                    self.files.remove(&key);
                    if let Ok(at) = self.keys.binary_search(&key) {
                        Arc::make_mut(&mut self.keys).remove(at);
                    }
                }
            }
        }
        true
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
    pub items: Arc<Vec<Item>>,
}

impl Sources {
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
