use super::NameList;
pub use super::Shown as Found;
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

impl Found {
    pub fn place(&self, row: usize) -> Option<usize> {
        self.at(row)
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
        let mut found = self.names.holding(words);
        for place in leave_out.iter().filter_map(|key| self.place(key)) {
            found.remove(place);
        }
        found
    }

    /// The first row that starts with these words, which are in lower case.
    pub fn starting(&self, found: &Found, words: &str) -> Option<usize> {
        if words.is_empty() {
            return (!found.is_empty()).then_some(0);
        }
        self.names
            .starting_at(0, words)
            .iter()
            .find_map(|at| found.row_of(at as usize))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::{NAMES_TESTED, POSTINGS_READ};

    #[test]
    fn a_common_word_reads_only_the_requested_rows_and_exclusions() {
        let reads = [2_500, 10_000].map(|size| {
            let list = ChoiceList::new((0..size).map(|at| {
                let prefix = if at < size - 2 { "Old " } else { "" };
                (at, format!("{prefix}Mimic {at}"), None)
            }));
            ["m", "mi", "mimic"].map(|words| {
                POSTINGS_READ.set(0);
                NAMES_TESTED.set(0);
                ROWS_GIVEN.set(0);
                let found = list.find(words, &[1, size - 2, 1]);
                assert_eq!(found.len(), size - 2);
                let last = size - 3;
                assert_eq!(list.starting(&found, words), Some(last));
                assert_eq!(list.position(&found, &(size - 1)), Some(last));
                assert_eq!(list.position(&found, &1), None);
                let rows = list.rows(&found, last - 7..last + 1);
                assert_eq!(rows[0].key, size - 9);
                assert_eq!(rows[7].key, size - 1);
                assert_eq!(ROWS_GIVEN.get(), 8);
                (POSTINGS_READ.get(), NAMES_TESTED.get())
            })
        });
        assert!(
            reads
                .iter()
                .flatten()
                .all(|&(places, names)| (8..=24).contains(&places) && names == 0),
            "places and names read for 8 rows at 2,500 and 10,000 choices: {reads:?}"
        );
    }

    #[test]
    fn a_rename_preserves_old_results_and_matches_only_contiguous_words() {
        let names = [
            "Écho",
            "Old Écho lake",
            "Echo",
            "Écho la ho lake",
            "Écho Lake",
        ];
        let mut list = ChoiceList::new(
            names
                .into_iter()
                .enumerate()
                .map(|(at, name)| (at, name.to_owned(), None)),
        );
        let words = "écho lake";
        let before = list.find(words, &[]);
        assert_eq!(list.starting(&before, words), Some(1));
        list.set_words(&4, "Lake".into());
        list.set_words(&2, "Old Écho Lake".into());
        let after = list.find(words, &[]);
        let keys = |found: &Found| {
            (0..found.len())
                .map(|row| found.place(row).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&before), [1, 4]);
        assert_eq!(keys(&after), [1, 2]);
        assert_eq!(list.starting(&after, words), None);
        assert_eq!(keys(&list.find("", &[2])), [0, 1, 3, 4]);
    }
}
