use super::{NameList, Shown};
use imbl::{HashMap, Vector};
use std::{cmp::Ordering, hash::Hash, sync::Arc};

type Compare<K> = Arc<dyn Fn(&K, &K) -> Ordering + Send + Sync>;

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
    display: Vector<usize>,
    compare: Option<Compare<K>>,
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
            display: Vector::new(),
            compare: None,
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
            display: (0..entries.len()).collect(),
            compare: None,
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
        if list.compare.take().is_some() {
            list.display = (0..rows.len()).collect();
        }
        for (place, (key, words, file)) in rows.into_iter().enumerate() {
            list.entries[place].file = file;
            list.set_words(&key, words);
        }
        list
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn put_by(
        &mut self,
        key: K,
        words: String,
        file: Option<String>,
        compare: impl Fn(&K, &K) -> Ordering + Send + Sync + 'static,
    ) {
        if let Some(place) = self.place(&key) {
            let doc = self.display.remove(place);
            self.entries[doc].file = file;
            self.set_words(&key, words);
        } else {
            let doc = self.entries.len();
            self.names.rename(doc, &words);
            self.by_key.insert(key.clone(), doc);
            *self.count.entry(words.to_lowercase()).or_default() += 1;
            self.entries.push_back(Entry {
                key: key.clone(),
                words,
                file,
            });
        }
        let entries = &self.entries;
        self.display.insert_ord_by(self.by_key[&key], |&a, &b| {
            compare(&entries[a].key, &entries[b].key)
        });
        self.compare = Some(Arc::new(compare));
    }

    fn display_position(&self, doc: usize) -> usize {
        let Some(compare) = self.compare.as_ref() else {
            return doc;
        };
        self.display
            .binary_search_by(|&other| compare(&self.entries[other].key, &self.entries[doc].key))
            .unwrap_or_else(|slot| slot)
    }

    pub fn place(&self, key: &K) -> Option<usize> {
        self.by_key.get(key).map(|&doc| self.display_position(doc))
    }

    pub fn key_at(&self, place: usize) -> Option<&K> {
        Some(&self.entries[*self.display.get(place)?].key)
    }

    fn row(&self, place: usize) -> ChoiceRow<K> {
        let entry = &self.entries[self.display[place]];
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
        let mut shown = self.names.holding(words);
        if self.compare.is_some() {
            shown.in_display_order(|doc| self.display_position(doc));
        }
        let mut skip: Vec<usize> = leave_out
            .iter()
            .filter_map(|key| self.place(key))
            .filter_map(|place| shown.row_of(place))
            .collect();
        skip.sort_unstable();
        skip.dedup();
        Found { shown, skip }
    }

    pub fn rows(&self, found: &Found, range: std::ops::Range<usize>) -> Vec<ChoiceRow<K>> {
        let rows: Vec<ChoiceRow<K>> = range
            .filter_map(|row| found.place(row))
            .map(|place| self.row(place))
            .collect();
        #[cfg(any(test, feature = "test-support"))]
        ROWS_GIVEN.with(|count| count.set(count.get() + rows.len()));
        rows
    }

    pub fn position(&self, found: &Found, key: &K) -> Option<usize> {
        found.row_of(self.place(key)?)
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
        let keys: Vec<&str> = list
            .rows(&found, 0..found.len())
            .iter()
            .map(|row| row.key)
            .collect();
        assert_eq!(keys, ["a", "c", "e"], "several rows left out");
    }
}
