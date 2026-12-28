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
    groups: Option<Found>,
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
            groups: None,
        }
    }
}

/// A picker can put the choices it prefers before the others, or omit a choice.
/// Moving a choice between groups keeps its place in the shared name index.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChoiceGroup {
    First,
    Other,
    Hidden,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    first: Shown,
    other: Shown,
}

impl Found {
    /// A list in name order already has an exact match before a longer prefix.
    pub fn prefixes_first(names: &NameList, words: &str) -> Self {
        let all = names.holding(words);
        if words.is_empty() {
            return Self::all(all);
        }
        let (first, other) = all.split(names.starting_at(0, words));
        Self { first, other }
    }

    pub fn first_len(&self) -> usize {
        self.first.len()
    }

    fn all(first: Shown) -> Self {
        Self {
            first,
            other: Shown::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.first.len() + self.other.len()
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_empty() && self.other.is_empty()
    }

    pub fn place(&self, row: usize) -> Option<usize> {
        match row.checked_sub(self.first.len()) {
            None => self.first.at(row),
            Some(row) => self.other.at(row),
        }
    }

    pub fn places(&self) -> impl Iterator<Item = usize> + '_ {
        self.first.places().chain(self.other.places())
    }

    pub fn row_of(&self, place: usize) -> Option<usize> {
        self.first
            .row_of(place)
            .or_else(|| self.other.row_of(place).map(|row| self.first.len() + row))
    }

    fn remove(&mut self, place: usize) -> bool {
        self.first.remove(place) || self.other.remove(place)
    }
}

fn subtract(count: &mut HashMap<String, usize>, word: &str) {
    if let Some(n) = count.get_mut(word) {
        *n -= 1;
        if *n == 0 {
            count.remove(word);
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
            groups: None,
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
        self.groups
            .as_ref()
            .map_or_else(|| self.entries.is_empty(), Found::is_empty)
    }

    pub fn first_len(&self) -> usize {
        self.groups
            .as_ref()
            .map_or(self.entries.len(), |groups| groups.first.len())
    }

    pub fn set_group(&mut self, key: &K, group: ChoiceGroup) {
        let Some(&place) = self.by_key.get(key) else {
            return;
        };
        if self.groups.is_none() && group == ChoiceGroup::First {
            return;
        }
        let groups = self
            .groups
            .get_or_insert_with(|| Found::all(self.names.holding("")));
        let was_shown = groups.remove(place);
        match group {
            ChoiceGroup::First => groups.first.insert(place),
            ChoiceGroup::Other => groups.other.insert(place),
            ChoiceGroup::Hidden => {}
        }
        let shown = group != ChoiceGroup::Hidden;
        if was_shown != shown {
            let word = self.entries[place].words.to_lowercase();
            if shown {
                *self.count.entry(word).or_default() += 1;
            } else {
                subtract(&mut self.count, &word);
            }
        }
    }

    fn row_of(&self, place: usize) -> Option<usize> {
        self.groups
            .as_ref()
            .map_or(Some(place), |groups| groups.row_of(place))
    }

    /// The row in display order before a search or exclusions.
    pub fn rank(&self, key: &K) -> Option<usize> {
        self.row_of(*self.by_key.get(key)?)
    }

    /// The place in the name index, kept across changes to the display order.
    pub fn place(&self, key: &K) -> Option<usize> {
        let place = *self.by_key.get(key)?;
        self.row_of(place).map(|_| place)
    }

    pub fn key_at(&self, place: usize) -> Option<&K> {
        self.row_of(place)?;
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
                None => ChoiceDetail::Place(self.row_of(place).unwrap_or(place) + 1),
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
        let entry = &self.entries[place];
        if entry.words == words {
            return;
        }
        if self.row_of(place).is_some() {
            subtract(&mut self.count, &entry.words.to_lowercase());
            *self.count.entry(words.to_lowercase()).or_default() += 1;
        }
        self.names.rename(place, &words);
        self.entries[place].words = words;
    }

    pub fn find(&self, words: &str, leave_out: &[K]) -> Found {
        #[cfg(any(test, feature = "test-support"))]
        SEARCHES.with(|count| count.set(count.get() + 1));
        let mut found = match &self.groups {
            None => Found::all(self.names.holding(words)),
            Some(groups) if words.is_empty() => groups.clone(),
            Some(groups) => {
                let names = self.names.holding(words);
                Found {
                    first: groups.first.intersection(&names),
                    other: groups.other.intersection(&names),
                }
            }
        };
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
        let starts = self.names.starting_at(0, words);
        let at = found
            .first
            .first_in(&starts)
            .or_else(|| found.other.first_in(&starts))?;
        found.row_of(at)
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

        // The renamed pair have the same label. Hiding one removes the other's
        // disambiguator, and a preferred match comes before an earlier match.
        let original = list.clone();
        list.set_group(&1, ChoiceGroup::Other);
        list.set_group(&2, ChoiceGroup::Hidden);
        let all = list.find("", &[]);
        assert_eq!(keys(&all), [0, 3, 4, 1]);
        assert_eq!(list.rank(&1), Some(3));
        assert_eq!(list.starting(&all, "old é"), Some(3));
        assert_eq!(list.get(&1).unwrap().detail, None);
        assert!(list.get(&2).is_none());

        list.set_group(&2, ChoiceGroup::First);
        let matches = list.find(words, &[]);
        assert_eq!(keys(&matches), [2, 1]);
        assert_eq!(list.position(&matches, &1), Some(1));
        assert_eq!(list.starting(&matches, "old"), Some(0));
        assert_eq!(list.get(&1).unwrap().detail, Some(ChoiceDetail::Place(5)));
        assert_eq!(keys(&list.find(words, &[2])), [1]);
        assert_eq!(keys(&original.find(words, &[])), [1, 2]);
        assert_eq!(keys(&all), [0, 3, 4, 1]);
    }
}
