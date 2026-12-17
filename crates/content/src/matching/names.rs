//! A list of names in its own order, for a field that keeps the names that hold its words (a
//! lower-case `contains`): an Add menu's fights or groups, a campaign's needed entries. The
//! index returns the matching positions directly. [`Shown`] gives the count and each row's
//! place, so a list can draw just the rows in view.
use super::LiteralIndex;
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Names indexed at load or checked to verify a substring longer than four bytes.
    pub static NAMES_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn tested(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_TESTED.with(|tested| tested.set(tested.get() + count));
    let _ = count;
}

/// See the module's words. The one way to make one is [`NameList::new`].
#[derive(Clone, Default)]
pub struct NameList {
    words: LiteralIndex,
}

impl NameList {
    /// The list of `names`, in their order.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let names: Vec<_> = names.into_iter().collect();
        tested(names.len());
        let words = LiteralIndex::new(names.len(), |at, add| add(&names[at].to_lowercase()));
        Self { words }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn rename(&mut self, place: usize, name: &str) {
        self.words.replace(place, |add| add(&name.to_lowercase()));
    }

    pub fn holding(&self, words: &str) -> Shown {
        let kept = self.words.containing([words], usize::MAX);
        Shown {
            every: self.len(),
            kept: kept.map(Into::into),
        }
    }

    /// Rank a match at its original place, using the lower-case name already in the index.
    pub fn name_rank(&self, place: usize, words: &str) -> Option<u8> {
        if place >= self.len() {
            return None;
        }
        super::name_rank(self.words.text(place), words)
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
    /// Reorder just the search hits. The empty query already names every row.
    pub(super) fn in_display_order(&mut self, position: impl Fn(usize) -> usize) {
        if let Some(kept) = &mut self.kept {
            let rows = Arc::make_mut(kept);
            for doc in &mut *rows {
                *doc = u32::try_from(position(*doc as usize)).expect("fewer than 2^32 rows");
            }
            rows.sort_unstable();
        }
    }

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

    /// The row of the name at `place` in the list, if the search kept it: a binary search, as
    /// the kept places are in the list's order.
    pub fn row_of(&self, place: usize) -> Option<usize> {
        match &self.kept {
            None => (place < self.every).then_some(place),
            Some(kept) => {
                let place = u32::try_from(place).ok()?;
                kept.binary_search(&place).ok()
            }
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

/// A dense list of names. Removing a key moves only the last row.
pub struct KeyedNames<K> {
    index: NameList,
    keys: Vec<K>,
    entries: std::collections::HashMap<K, usize>,
    revision: u64,
}

impl<K: std::hash::Hash + Eq + Clone> Default for KeyedNames<K> {
    fn default() -> Self {
        Self::new(std::iter::empty())
    }
}

impl<K: std::hash::Hash + Eq + Clone> KeyedNames<K> {
    pub fn new<'a>(items: impl IntoIterator<Item = (K, &'a str)>) -> Self {
        let (keys, names): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        indexed(keys.len());
        let entries = keys
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        Self {
            index: NameList::new(names),
            keys,
            entries,
            revision: 0,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn put(&mut self, key: K, name: &str) -> bool {
        let lower = name.to_lowercase();
        let at = if let Some(&at) = self.entries.get(&key) {
            if self.index.words.text(at) == lower {
                return false;
            }
            at
        } else {
            let at = self.keys.len();
            self.entries.insert(key.clone(), at);
            self.keys.push(key);
            at
        };
        self.index.words.replace(at, |add| add(&lower));
        indexed(1);
        self.revision += 1;
        true
    }

    pub fn remove(&mut self, key: &K) -> bool {
        let Some(at) = self.entries.remove(key) else {
            return false;
        };
        self.keys.swap_remove(at);
        let len = self.keys.len();
        if at < len {
            self.entries.insert(self.keys[at].clone(), at);
            let moved = self.index.words.text(len).to_owned();
            self.index.words.replace(at, |add| add(&moved));
            indexed(1);
        }
        self.index.words.remove_last(len);
        self.revision += 1;
        true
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
            .filter(|key| !seen.contains(*key))
            .cloned()
            .collect();
        for key in &gone {
            any |= self.remove(key);
        }
        any
    }

    pub fn holding(&self, words: &str) -> impl Iterator<Item = &K> {
        let found = self.index.holding(words);
        (0..found.len())
            .filter_map(move |row| found.at(row))
            .map(|at| &self.keys[at])
    }
}

#[cfg(test)]
mod tests {
    use super::super::DOCUMENTS_TOKENISED;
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
        // A kept name's row is found from its place; a name the search left out has none.
        let mill = list.holding("mill");
        assert_eq!(
            (mill.row_of(0), mill.row_of(1), mill.row_of(2)),
            (Some(0), Some(1), None)
        );
        assert_eq!(
            (list.holding("").row_of(4), list.holding("").row_of(5)),
            (Some(4), None)
        );
        // Only matching rows are returned, including for a whole phrase.
        let tests = |list: &NameList, words: &str| {
            NAMES_TESTED.set(0);
            super::super::POSTINGS_READ.set(0);
            let found = list.holding(words);
            (
                found.len(),
                NAMES_TESTED.get(),
                super::super::POSTINGS_READ.get(),
            )
        };
        assert_eq!(tests(&list, "s"), (4, 0, 4));
        assert_eq!(tests(&list, "the mill"), (2, 2, 2));
        let mut list = NameList::new(names);
        list.rename(1, "The Old Bridge");
        let found = |list: &NameList, words: &str| {
            let shown = list.holding(words);
            (0..shown.len())
                .map(|row| shown.at(row).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(found(&list, "pond"), [] as [usize; 0]);
        assert_eq!(found(&list, "bridge"), [1]);
        assert_eq!(found(&list, "old b"), [1]);
        assert_eq!(found(&list, "the"), [0, 1]);
        assert_eq!(tests(&list, "mill"), (1, 0, 1));
        // Many edits still touch only the rows that change.
        let many: Vec<String> = (0..300).map(|at| format!("Stop {at}")).collect();
        let mut list = NameList::new(many.iter().map(String::as_str));
        DOCUMENTS_TOKENISED.set(0);
        for at in 0..=256 {
            list.rename(at, &format!("Camp {at}"));
        }
        assert_eq!(DOCUMENTS_TOKENISED.get(), 257);
        assert_eq!(found(&list, "camp 256"), [256]);
        assert_eq!(found(&list, "stop 256"), [] as [usize; 0]);
        assert_eq!(found(&list, "stop 299"), [299]);
    }
}
