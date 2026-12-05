//! A list a picker offers (`kit::Picker`), in its order: each row's key, words and file, with a
//! name index ([`NameList`]). A search reads the index and a picker asks for the rows in view
//! only; `set_words` changes one entry. The owner makes the list once for each change of what it
//! lists, never at a frame or a key.
use super::{NameList, Shown};
use std::collections::HashMap;
use std::hash::Hash;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many rows the lists gave a picker, and how many searches they ran: a test counts
    /// the work, not the time.
    pub static ROWS_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One choice: its key, its words, and what tells it from another of its words.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRow<K> {
    pub key: K,
    pub words: String,
    /// Set only while another row has the same words (in any case).
    pub detail: Option<ChoiceDetail>,
}

/// What tells a row from another of its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceDetail {
    /// Its file, from the campaign's folder.
    File(String),
    /// Its place in story order, from 1.
    Place(usize),
}

/// A list a picker offers, in its order, with its name index. See the module's words.
#[derive(Clone)]
pub struct ChoiceList<K> {
    entries: Vec<Entry<K>>,
    by_key: HashMap<K, usize>,
    /// How many entries have each name, in lower case: a name two have shows its detail.
    count: HashMap<String, usize>,
    names: NameList,
}

/// One entry of a list: its key, its words and its file, if it has one.
#[derive(Clone, PartialEq)]
struct Entry<K> {
    key: K,
    words: String,
    file: Option<String>,
}

impl<K> Default for ChoiceList<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            by_key: HashMap::new(),
            count: HashMap::new(),
            names: NameList::default(),
        }
    }
}

/// The rows a search found, less the rows the picker leaves out (the open event in its own
/// Place after; a note and the groups it is already part of).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    shown: Shown,
    /// The found rows that are left out, in order: a few.
    skip: Vec<usize>,
}

impl Found {
    pub fn len(&self) -> usize {
        self.shown.len() - self.skip.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The place in the list of row `row`.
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

    /// The row of the list's place `place`, if found and not left out.
    pub fn row_of(&self, place: usize) -> Option<usize> {
        let row = self.shown.row_of(place)?;
        match self.skip.binary_search(&row) {
            Ok(_) => None,
            Err(before) => Some(row - before),
        }
    }
}

impl<K: Clone + Eq + Hash> ChoiceList<K> {
    /// The list of `rows` (key, words, file), in their order. A file is shown only for rows
    /// whose words another row has; with no file, a row's place tells them apart.
    pub fn new(rows: impl IntoIterator<Item = (K, String, Option<String>)>) -> Self {
        let entries: Vec<Entry<K>> = rows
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

    /// The list of `rows`, made from `before` (the list of the last read): while its keys are
    /// the same, in the same order, a copy of it with only the changed rows' words and files set
    /// (`set_words`), so a read that changed no name indexes none; else a new list.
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

    /// Whether the list holds exactly `rows`, in their order.
    pub fn holds(&self, rows: &[(K, String, Option<String>)]) -> bool {
        self.entries.len() == rows.len()
            && self
                .entries
                .iter()
                .zip(rows)
                .all(|(entry, (key, words, file))| {
                    entry.key == *key && entry.words == *words && entry.file == *file
                })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The place of `key` in the list, by a look-up.
    pub fn place(&self, key: &K) -> Option<usize> {
        self.by_key.get(key).copied()
    }

    /// The row at `place`, with its detail while another row has its words.
    fn row(&self, place: usize) -> ChoiceRow<K> {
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

    /// The row of `key`, by a look-up.
    pub fn get(&self, key: &K) -> Option<ChoiceRow<K>> {
        self.place(key).map(|place| self.row(place))
    }

    /// The words of `key` are now `words`: its entry, its name in the index and the counts of
    /// its old and new words change, and nothing else (`NameList::rename`).
    pub fn set_words(&mut self, key: &K, words: String) {
        let Some(place) = self.place(key) else {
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

    /// The rows whose words hold `words` (trimmed and in lower case), in the list's order,
    /// less `leave_out`'s (a few keys).
    pub fn find(&self, words: &str, leave_out: &[K]) -> Found {
        #[cfg(any(test, feature = "test-support"))]
        SEARCHES.with(|count| count.set(count.get() + 1));
        let shown = self.names.holding(words);
        let mut skip: Vec<usize> = leave_out
            .iter()
            .filter_map(|key| self.by_key.get(key))
            .filter_map(|&place| shown.row_of(place))
            .collect();
        skip.sort_unstable();
        skip.dedup();
        Found { shown, skip }
    }

    /// The found rows in `range`.
    pub fn rows(&self, found: &Found, range: std::ops::Range<usize>) -> Vec<ChoiceRow<K>> {
        let rows: Vec<ChoiceRow<K>> = range
            .filter_map(|row| found.place(row))
            .map(|place| self.row(place))
            .collect();
        #[cfg(any(test, feature = "test-support"))]
        ROWS_GIVEN.with(|count| count.set(count.get() + rows.len()));
        rows
    }

    /// The found row of `key`: a look-up, then a binary search.
    pub fn position(&self, found: &Found, key: &K) -> Option<usize> {
        found.row_of(*self.by_key.get(key)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_list_finds_by_its_index_and_tells_rows_of_one_name_apart() {
        let list = ChoiceList::new([
            ("a", "Long rest".to_owned(), None),
            ("b", "Bridge fight".to_owned(), None),
            ("c", "Long Rest".to_owned(), None),
            ("d", "Session 2".to_owned(), Some("Session 2.md".to_owned())),
            (
                "e",
                "Session 2".to_owned(),
                Some("Session 2 (copy).md".to_owned()),
            ),
        ]);
        let found = list.find("rest", &[]);
        let rows = list.rows(&found, 0..found.len());
        assert_eq!(
            rows.iter()
                .map(|row| (row.key, row.detail.clone()))
                .collect::<Vec<_>>(),
            [
                ("a", Some(ChoiceDetail::Place(1))),
                ("c", Some(ChoiceDetail::Place(3)))
            ],
            "two of one name (any case) say their places"
        );
        let found = list.find("session", &[]);
        let rows = list.rows(&found, 0..found.len());
        assert_eq!(
            rows.iter()
                .map(|row| row.detail.clone())
                .collect::<Vec<_>>(),
            [
                Some(ChoiceDetail::File("Session 2.md".to_owned())),
                Some(ChoiceDetail::File("Session 2 (copy).md".to_owned()))
            ],
            "and their files, where they have one"
        );
        assert_eq!(
            list.get(&"b").unwrap().detail,
            None,
            "a name of its own says nothing more"
        );
        // A changed entry is found by its new words, and the counts follow: a name two shared
        // and one left says nothing more.
        let mut changed = ChoiceList::new([
            ("a", "Long rest".to_owned(), None),
            ("b", "Bridge fight".to_owned(), None),
            ("c", "Long Rest".to_owned(), None),
        ]);
        changed.set_words(&"c", "Camp".to_owned());
        let found = changed.find("camp", &[]);
        assert_eq!(changed.rows(&found, 0..found.len()).len(), 1);
        assert_eq!(changed.position(&found, &"c"), Some(0));
        assert_eq!(changed.find("rest", &[]).len(), 1);
        assert_eq!(changed.get(&"a").unwrap().detail, None);
        changed.set_words(&"b", "LONG REST".to_owned());
        assert_eq!(
            changed.get(&"b").unwrap().detail,
            Some(ChoiceDetail::Place(2))
        );
        // The left-out row is neither drawn nor found; the rows after it move up one.
        let found = list.find("", &["b"]);
        assert_eq!(found.len(), 4);
        let keys: Vec<&str> = list.rows(&found, 0..4).iter().map(|row| row.key).collect();
        assert_eq!(keys, ["a", "c", "d", "e"]);
        for (row, key) in keys.iter().enumerate() {
            assert_eq!(list.position(&found, key), Some(row), "{key}");
        }
        assert_eq!(list.position(&found, &"b"), None);
        // Several left out: each goes, and the rest keep their order.
        let found = list.find("", &["d", "b"]);
        let keys: Vec<&str> = list.rows(&found, 0..found.len()).iter().map(|row| row.key).collect();
        assert_eq!(keys, ["a", "c", "e"], "several rows left out");
    }
}
