//! A list of names in its own order, for a field that keeps the names that hold its words (a
//! lower-case `contains`): an Add menu's fights or groups, a campaign's needed entries. The
//! words of the names are indexed once, where the list is made, so a search tests only the names
//! its words can be in ([`WordIndex::holding_phrase`]), and its answer, [`Shown`], is a count and
//! a row's place, for a list that draws only the rows in view.
use super::WordIndex;
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many names a search tested, and how many a list's index read when it was made: a
    /// test counts the work, not the time.
    pub static NAMES_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn tested(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_TESTED.with(|tested| tested.set(tested.get() + count));
    let _ = count;
}

/// See the module's words. The one way to make one is [`NameList::new`].
pub struct NameList {
    /// Each name in lower case, in the list's order.
    lower: Vec<Box<str>>,
    words: WordIndex,
}

impl Default for NameList {
    fn default() -> Self {
        Self::new(std::iter::empty::<&str>())
    }
}

impl NameList {
    /// The list of `names`, in their order.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let lower: Vec<Box<str>> = names
            .into_iter()
            .map(|name| name.to_lowercase().into())
            .collect();
        tested(lower.len());
        let words = WordIndex::new(lower.len(), |at, add| add(&lower[at]));
        Self { lower, words }
    }

    pub fn len(&self) -> usize {
        self.lower.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lower.is_empty()
    }

    /// The names that hold `words` (in lower case, as the field's rule makes them), in the
    /// list's order; with no words, every name.
    pub fn holding(&self, words: &str) -> Shown {
        if words.is_empty() {
            return Shown {
                every: self.len(),
                kept: None,
            };
        }
        let candidates = self.words.holding_phrase(words);
        tested(candidates.len());
        let kept: Vec<u32> = candidates
            .into_iter()
            .filter(|&at| self.lower[at].contains(words))
            .map(|at| u32::try_from(at).expect("fewer than 2^32 names"))
            .collect();
        Shown {
            every: self.len(),
            kept: Some(kept.into()),
        }
    }
}

/// The rows a search of a [`NameList`] keeps: places in the list, in its order. Only
/// [`NameList::holding`] makes one, so a list draws what its search found and reads no other
/// name. Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    every: usize,
    /// None: every name of the list.
    kept: Option<Arc<[u32]>>,
}

impl Shown {
    pub fn len(&self) -> usize {
        self.kept.as_ref().map_or(self.every, |kept| kept.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The place in the list of row `row`.
    pub fn at(&self, row: usize) -> Option<usize> {
        match &self.kept {
            None => (row < self.every).then_some(row),
            Some(kept) => kept.get(row).map(|&at| at as usize),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many names an index lowered and indexed (a whole build counts each name, a change
    /// of one entry counts one): a test counts the work of a change.
    pub static NAMES_INDEXED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn indexed(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_INDEXED.with(|indexed| indexed.set(indexed.get() + count));
    let _ = count;
}

/// Names by a stable key (a file, a row's id), searched by their words, that follows a change of
/// one entry in O(1): a read builds the index whole (`new`); `put` and `remove` change one key,
/// beside the index (`since`) with its old entry left out (`stale`). A search reads the index and
/// tests the few keys changed since one by one. When the changes since outgrow a quarter of the
/// index, it is built again from the names now, so a search stays a read of the index.
pub struct KeyedNames<K> {
    index: NameList,
    /// Each entry's key.
    keys: Vec<K>,
    /// The entry of each key.
    entries: std::collections::HashMap<K, u32>,
    /// Entries whose key has another name now, or is gone.
    stale: std::collections::HashSet<u32>,
    /// Keys given a new name, or added, since the build: each one's name in lower case.
    since: std::collections::HashMap<K, Box<str>>,
    /// Moves at each change: a search kept by it is good while it is the same.
    revision: u64,
}

impl<K: std::hash::Hash + Eq + Clone> Default for KeyedNames<K> {
    fn default() -> Self {
        Self::new(std::iter::empty::<(K, &str)>())
    }
}

impl<K: std::hash::Hash + Eq + Clone> KeyedNames<K> {
    /// The names `items`, each by its key (a key comes once).
    pub fn new<'a>(items: impl IntoIterator<Item = (K, &'a str)>) -> Self {
        let (keys, names): (Vec<K>, Vec<&str>) = items.into_iter().unzip();
        indexed(keys.len());
        let entries = keys
            .iter()
            .enumerate()
            .map(|(at, key)| {
                (
                    key.clone(),
                    u32::try_from(at).expect("fewer than 2^32 names"),
                )
            })
            .collect();
        Self {
            index: NameList::new(names),
            keys,
            entries,
            stale: std::collections::HashSet::new(),
            since: std::collections::HashMap::new(),
            revision: 0,
        }
    }

    /// Moves at each change of a name.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The name of `key` now, in lower case.
    fn lower(&self, key: &K) -> Option<&str> {
        if let Some(name) = self.since.get(key) {
            return Some(name);
        }
        let &entry = self.entries.get(key)?;
        (!self.stale.contains(&entry)).then(|| &*self.index.lower[entry as usize])
    }

    /// `key` has the name `name` now. Whether that changed it.
    pub fn put(&mut self, key: K, name: &str) -> bool {
        let lower = name.to_lowercase();
        if self.lower(&key) == Some(lower.as_str()) {
            return false;
        }
        indexed(1);
        if let Some(&entry) = self.entries.get(&key) {
            self.stale.insert(entry);
        }
        self.since.insert(key, lower.into());
        self.changed();
        true
    }

    /// `key` is gone. Whether it was there.
    pub fn remove(&mut self, key: &K) -> bool {
        let mut was = self.since.remove(key).is_some();
        if let Some(&entry) = self.entries.get(key) {
            was |= self.stale.insert(entry);
        }
        if was {
            self.changed();
        }
        was
    }

    /// The names are `items` now: each key's name is put, and a key not among them goes. The
    /// comparison is one look-up a key; only a changed name is indexed. Whether any changed.
    pub fn sync<'a>(&mut self, items: impl IntoIterator<Item = (K, &'a str)>) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut any = false;
        for (key, name) in items {
            seen.insert(key.clone());
            any |= self.put(key, name);
        }
        let gone: Vec<K> = self
            .entries
            .keys()
            .chain(self.since.keys())
            .filter(|key| !seen.contains(*key))
            .cloned()
            .collect();
        for key in &gone {
            any |= self.remove(key);
        }
        any
    }

    fn changed(&mut self) {
        self.revision += 1;
        if self.since.len() + self.stale.len() > 64.max(self.keys.len() / 4) {
            let names: Vec<(K, String)> = self
                .entries
                .iter()
                .filter(|(_, entry)| !self.stale.contains(entry))
                .map(|(key, &entry)| (key.clone(), self.index.lower[entry as usize].to_string()))
                .chain(
                    self.since
                        .iter()
                        .map(|(key, name)| (key.clone(), name.to_string())),
                )
                .collect();
            let revision = self.revision;
            *self = Self::new(names.iter().map(|(key, name)| (key.clone(), name.as_str())));
            self.revision = revision;
        }
    }

    /// The keys whose names hold `words` (in lower case, not empty): an index read, and a test of
    /// each key changed since the build.
    pub fn holding<'a>(&'a self, words: &'a str) -> impl Iterator<Item = &'a K> + 'a {
        let found = self.index.holding(words);
        tested(self.since.len());
        (0..found.len())
            .filter_map(move |row| found.at(row))
            .filter(|&entry| !self.stale.contains(&(entry as u32)))
            .map(|entry| &self.keys[entry])
            .chain(
                self.since
                    .iter()
                    .filter(move |(_, name)| name.contains(words))
                    .map(|(key, _)| key),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_keeps_the_names_that_hold_its_words() {
        let names = [
            "Ambush at the Mill",
            "The Mill Pond",
            "Wolves (pack)",
            "Smugglers' Cove",
            "Brigands",
        ];
        let list = NameList::new(names);
        let shown = |words: &str| -> Vec<&str> {
            let shown = list.holding(words);
            (0..shown.len())
                .map(|row| names[shown.at(row).unwrap()])
                .collect()
        };
        for words in ["", "mill", "ill", "the mill", "(pa", "' c", "s", "zzz", " "] {
            let every: Vec<&str> = names
                .iter()
                .copied()
                .filter(|name| name.to_lowercase().contains(words))
                .collect();
            assert_eq!(shown(words), every, "{words:?}");
        }
        assert_eq!(list.holding("").at(5), None);
    }
}
