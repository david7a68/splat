use super::{NameList, Shown};
use imbl::{HashMap, Vector};
use std::hash::Hash;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static ROWS_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRow<K> {
    pub key: K,
    pub words: String,
    pub detail: Option<ChoiceDetail>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceDetail {
    File(String),
    Place(usize),
}

#[derive(Clone)]
pub struct ChoiceList<K> {
    entries: Vector<Entry<K>>,
    by_key: HashMap<K, usize>,
    count: HashMap<String, usize>,
    names: NameList,
}

#[derive(Clone, PartialEq)]
struct Entry<K> {
    key: K,
    words: String,
    file: Option<String>,
}

impl<K> Default for ChoiceList<K> {
    fn default() -> Self {
        Self {
            entries: Vector::new(),
            by_key: HashMap::new(),
            count: HashMap::new(),
            names: NameList::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    shown: Shown,
    skip: Vec<usize>,
}

impl Found {
    pub fn len(&self) -> usize {
        self.shown.len() - self.skip.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn place(&self, row: usize) -> Option<usize> {
        let mut row = row;
        for &skip in &self.skip {
            if skip <= row {
                row += 1;
            } else {
                break;
            }
        }
        self.shown.at(row)
    }

    pub fn row_of(&self, place: usize) -> Option<usize> {
        let row = self.shown.row_of(place)?;
        match self.skip.binary_search(&row) {
            Ok(_) => None,
            Err(before) => Some(row - before),
        }
    }
}

impl<K: Clone + Eq + Hash> ChoiceList<K> {
    pub fn new(rows: impl IntoIterator<Item = (K, String, Option<String>)>) -> Self {
        let entries: Vector<Entry<K>> = rows
            .into_iter()
            .map(|(key, words, file)| Entry { key, words, file })
            .collect();
        let mut count: HashMap<String, usize> = HashMap::new();
        for entry in &entries {
            *count.entry(entry.words.to_lowercase()).or_default() += 1;
        }
        let names = NameList::new(entries.iter().map(|entry| entry.words.as_str()));
        let by_key = entries
            .iter()
            .enumerate()
            .map(|(place, entry)| (entry.key.clone(), place))
            .collect();
        Self {
            entries,
            by_key,
            count,
            names,
        }
    }

    pub fn follow(before: &Self, rows: Vec<(K, String, Option<String>)>) -> Self {
        let same_keys = before.entries.len() == rows.len()
            && before
                .entries
                .iter()
                .zip(&rows)
                .all(|(entry, (key, ..))| entry.key == *key);
        if !same_keys {
            return Self::new(rows);
        }
        let mut list = before.clone();
        for (place, (key, words, file)) in rows.into_iter().enumerate() {
            list.entries[place].file = file;
            list.set_words(&key, words);
        }
        list
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn place(&self, key: &K) -> Option<usize> {
        self.by_key.get(key).copied()
    }

    pub fn key_at(&self, place: usize) -> Option<&K> {
        Some(&self.entries.get(place)?.key)
    }

    fn row(&self, place: usize) -> ChoiceRow<K> {
        #[cfg(any(test, feature = "test-support"))]
        ROWS_GIVEN.with(|count| count.set(count.get() + 1));
        let entry = &self.entries[place];
        let shared = self
            .count
            .get(&entry.words.to_lowercase())
            .is_some_and(|n| *n > 1);
        ChoiceRow {
            key: entry.key.clone(),
            words: entry.words.clone(),
            detail: shared.then(|| match &entry.file {
                Some(file) => ChoiceDetail::File(file.clone()),
                None => ChoiceDetail::Place(place + 1),
            }),
        }
    }

    pub fn get(&self, key: &K) -> Option<ChoiceRow<K>> {
        self.place(key).map(|place| self.row(place))
    }

    pub fn set_words(&mut self, key: &K, words: String) {
        let Some(&place) = self.by_key.get(key) else {
            return;
        };
        let entry = &mut self.entries[place];
        if entry.words == words {
            return;
        }
        let old = entry.words.to_lowercase();
        if let Some(n) = self.count.get_mut(&old) {
            *n -= 1;
            if *n == 0 {
                self.count.remove(&old);
            }
        }
        *self.count.entry(words.to_lowercase()).or_default() += 1;
        self.names.rename(place, &words);
        entry.words = words;
    }

    pub fn find(&self, words: &str, leave_out: &[K]) -> Found {
        #[cfg(any(test, feature = "test-support"))]
        SEARCHES.with(|count| count.set(count.get() + 1));
        let shown = self.names.holding(words);
        let mut skip: Vec<usize> = leave_out
            .iter()
            .filter_map(|key| self.place(key))
            .filter_map(|place| shown.row_of(place))
            .collect();
        skip.sort_unstable();
        skip.dedup();
        Found { shown, skip }
    }

    /// The first row that starts with these words, which are in lower case.
    pub fn starting(&self, found: &Found, words: &str) -> Option<usize> {
        let starts = |place| self.names.starts(place, words);
        (0..found.len()).find(|&row| found.place(row).is_some_and(starts))
    }

    pub fn rows(&self, found: &Found, range: std::ops::Range<usize>) -> Vec<ChoiceRow<K>> {
        range
            .filter_map(|row| found.place(row))
            .map(|place| self.row(place))
            .collect()
    }

    pub fn position(&self, found: &Found, key: &K) -> Option<usize> {
        found.row_of(self.place(key)?)
    }
}
