use super::{LiteralIndex, postings::took};
use imbl::{OrdMap, Vector};
use roaring::{MultiOps, RoaringBitmap};
use rustc_hash::FxHashMap;
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Column lookups include work that never visits an individual name.
    pub static COLUMN_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static NAMES_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn tested(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_TESTED.with(|tested| tested.set(tested.get() + count));
    let _ = count;
}

/// Each byte has a column for its offset. Intersect consecutive columns
/// to find even a long phrase without visiting the names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Columns(OrdMap<(u8, usize), Arc<RoaringBitmap>>);

impl Columns {
    pub fn new(rows: impl Iterator<Item = impl AsRef<str>>) -> Self {
        Self::numbered(rows.enumerate())
    }

    pub(super) fn numbered(rows: impl Iterator<Item = (usize, impl AsRef<str>)>) -> Self {
        let mut columns = FxHashMap::<_, RoaringBitmap>::default();
        for (place, text) in rows {
            for (offset, byte) in text.as_ref().bytes().enumerate() {
                columns
                    .entry((byte, offset))
                    .or_default()
                    .insert(place as u32);
            }
        }
        Self(
            columns
                .into_iter()
                .map(|(key, set)| (key, Arc::new(set)))
                .collect(),
        )
    }

    pub fn replace(&mut self, place: usize, old: &str, new: &str) {
        let (old, new) = (old.as_bytes(), new.as_bytes());
        for offset in 0..old.len().max(new.len()) {
            let (old, new) = (old.get(offset), new.get(offset));
            if old == new {
                continue;
            }
            if let Some(&byte) = old {
                let key = (byte, offset);
                let set = Arc::make_mut(&mut self.0[&key]);
                set.remove(place as u32);
                if set.is_empty() {
                    self.0.remove(&key);
                }
            }
            if let Some(&byte) = new {
                let set = self.0.entry((byte, offset)).or_default();
                Arc::make_mut(set).insert(place as u32);
            }
        }
    }

    pub(super) fn starting_at(&self, offset: usize, words: &str) -> RoaringBitmap {
        words
            .bytes()
            .enumerate()
            .map(|(n, byte)| {
                #[cfg(any(test, feature = "test-support"))]
                COLUMN_LOOKUPS.set(COLUMN_LOOKUPS.get() + 1);
                self.0.get(&(byte, offset + n)).map(Arc::as_ref).ok_or(())
            })
            .intersection()
            .unwrap_or_default()
    }

    pub(super) fn occurrences<'a>(
        &'a self,
        part: &'a str,
    ) -> impl Iterator<Item = (usize, RoaringBitmap)> + 'a {
        let first = part.as_bytes()[0];
        self.0
            .range((first, 0)..=(first, usize::MAX))
            .map(move |(&(_, offset), _)| (offset, self.starting_at(offset, part)))
    }

    /// Indexed text containing this part. A blank part matches no text.
    pub fn holding(&self, part: &str) -> RoaringBitmap {
        if part.is_empty() {
            return RoaringBitmap::new();
        }
        self.occurrences(part).map(|(_, rows)| rows).union()
    }

    /// Positions containing every part, or None when no part was supplied.
    pub fn holding_each<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a str>,
    ) -> Option<RoaringBitmap> {
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(|part| self.holding(part))
            .reduce(|a, b| a & b)
    }
}

#[derive(Clone, Default)]
pub struct NameList {
    words: Vector<Arc<str>>,
    all: Arc<RoaringBitmap>,
    columns: Columns,
}

impl NameList {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let words: Vector<Arc<str>> = names
            .into_iter()
            .map(|name| name.to_lowercase().into())
            .collect();
        tested(words.len());
        let columns = Columns::new(words.iter());
        let mut all = RoaringBitmap::new();
        all.insert_range(0..words.len() as u32);
        Self {
            words,
            columns,
            all: Arc::new(all),
        }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn rename(&mut self, place: usize, name: &str) {
        let lower = name.to_lowercase();
        self.columns.replace(place, &self.words[place], &lower);
        self.words[place] = lower.into();
    }

    /// A new file takes the next free number, even when its name sorts first.
    pub fn push(&mut self, name: &str) {
        let at = self.len();
        tested(1);
        self.words.push_back(Arc::from(""));
        self.rename(at, name);
        Arc::make_mut(&mut self.all).insert(at as u32);
    }

    pub fn starting_at(&self, offset: usize, words: &str) -> RoaringBitmap {
        self.columns.starting_at(offset, words)
    }

    pub fn holding(&self, words: &str) -> Shown {
        self.holding_each([words])
    }

    /// The places whose words hold each of these parts, in any order.
    pub fn holding_each<'a>(&self, parts: impl IntoIterator<Item = &'a str>) -> Shown {
        let kept = self.columns.holding_each(parts);
        Shown(kept.map_or_else(|| self.all.clone(), Arc::new))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown(Arc<RoaringBitmap>);

impl From<RoaringBitmap> for Shown {
    fn from(rows: RoaringBitmap) -> Self {
        Self(Arc::new(rows))
    }
}

impl From<Shown> for RoaringBitmap {
    fn from(rows: Shown) -> Self {
        Arc::unwrap_or_clone(rows.0)
    }
}

impl Shown {
    pub fn len(&self) -> usize {
        self.0.len() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn remove(&mut self, place: usize) -> bool {
        took(1);
        Arc::make_mut(&mut self.0).remove(place as u32)
    }

    pub(super) fn insert(&mut self, place: usize) {
        took(1);
        Arc::make_mut(&mut self.0).insert(place as u32);
    }

    pub(super) fn intersection(&self, other: &Self) -> Self {
        Self(Arc::new(&*self.0 & &*other.0))
    }

    /// Put a known subset first and keep the other positions in their order.
    pub(super) fn split(mut self, first: RoaringBitmap) -> (Self, Self) {
        *Arc::make_mut(&mut self.0) -= &first;
        (Self(Arc::new(first)), self)
    }

    pub(super) fn first_in(&self, prefix: &RoaringBitmap) -> Option<usize> {
        (&*self.0 & prefix).min().map(|at| at as usize)
    }

    pub fn at(&self, row: usize) -> Option<usize> {
        took(1);
        self.0.select(row.try_into().ok()?).map(|at| at as usize)
    }

    pub fn places(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().inspect(|_| took(1)).map(|at| at as usize)
    }

    pub fn row_of(&self, place: usize) -> Option<usize> {
        took(1);
        let place = u32::try_from(place).ok()?;
        self.0
            .contains(place)
            .then(|| self.0.rank(place) as usize - 1)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static NAMES_INDEXED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn indexed(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_INDEXED.with(|indexed| indexed.set(indexed.get() + count));
    let _ = count;
}

pub struct KeyedNames<K> {
    // Also indexes whole notes. Use four-byte keys independent of text length.
    index: LiteralIndex,
    keys: Vec<K>,
    entries: std::collections::HashMap<K, usize>,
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
        tested(names.len());
        let entries = keys
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        Self {
            index: LiteralIndex::new(names.len(), |at, add| add(&names[at].to_lowercase())),
            keys,
            entries,
        }
    }

    pub fn put(&mut self, key: K, name: &str) {
        let lower = name.to_lowercase();
        let at = if let Some(&at) = self.entries.get(&key) {
            if self.index.text(at) == lower {
                return;
            }
            at
        } else {
            let at = self.keys.len();
            self.entries.insert(key.clone(), at);
            self.keys.push(key);
            at
        };
        self.index.replace(at, |add| add(&lower));
        indexed(1);
    }

    pub fn remove(&mut self, key: &K) {
        let Some(at) = self.entries.remove(key) else {
            return;
        };
        self.keys.swap_remove(at);
        let len = self.keys.len();
        if at < len {
            self.entries.insert(self.keys[at].clone(), at);
            let moved = self.index.text(len).to_owned();
            self.index.replace(at, |add| add(&moved));
            indexed(1);
        }
        self.index.remove_last(len);
    }

    pub fn sync<'a>(&mut self, items: impl IntoIterator<Item = (K, &'a str)>) {
        let mut seen = std::collections::HashSet::new();
        for (key, name) in items {
            seen.insert(key.clone());
            self.put(key, name);
        }
        let gone: Vec<K> = self
            .entries
            .keys()
            .filter(|key| !seen.contains(*key))
            .cloned()
            .collect();
        for key in &gone {
            self.remove(key);
        }
    }

    /// Whether the words of `key` hold this part, in lower case.
    pub fn holds<Q>(&self, key: &Q, part: &str) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: std::hash::Hash + Eq + ?Sized,
    {
        let at = self.entries.get(key);
        tested(1);
        at.is_some_and(|&at| self.index.text(at).contains(part))
    }

    /// How many names can hold this part, without a look at them.
    pub fn at_most(&self, part: &str) -> u64 {
        self.index.at_most(part)
    }

    pub fn holding(&self, words: &str) -> impl Iterator<Item = &K> {
        self.holding_each([words])
    }

    pub fn holding_each<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a str>,
    ) -> impl Iterator<Item = &K> {
        let found = self.index.containing(parts);
        let all = 0..if found.is_none() { self.keys.len() } else { 0 };
        let kept = found.into_iter().flatten().map(|at| at as usize);
        all.chain(kept).map(|at| &self.keys[at])
    }
}
