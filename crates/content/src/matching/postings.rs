//! Postings: lists of document numbers, each sorted, that an index keeps (a word's documents, a
//! fact's creatures, a section's notes). A search picks the narrowest set of postings by
//! [`Postings::bound`], read from the lists' lengths alone, and reads only that one
//! ([`Postings::read`]): the work of a search is bounded by its smallest posting, never by the
//! whole list.
use std::borrow::Cow;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many document numbers were read out of postings on this thread: a test counts the
    /// work, not the time. `Postings::read` is the one way to read them.
    pub static POSTINGS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Some postings of an index, not read yet. See the module's words.
#[derive(Clone, Default)]
pub struct Postings<'a> {
    lists: Vec<&'a [u32]>,
    /// A list is in another order (`unordered`): reading sorts it.
    unordered: bool,
}

impl<'a> Postings<'a> {
    /// The documents of `lists`, each sorted.
    pub fn new(lists: Vec<&'a [u32]>) -> Self {
        Self {
            lists,
            unordered: false,
        }
    }

    /// The documents of one sorted list.
    pub fn one(list: &'a [u32]) -> Self {
        Self::new(vec![list])
    }

    /// The documents of one list in another order (each once), such as creatures by their
    /// challenge.
    pub fn unordered(list: &'a [u32]) -> Self {
        Self {
            lists: vec![list],
            unordered: true,
        }
    }

    /// These postings and `other`'s: the documents of either.
    pub fn and(mut self, other: Postings<'a>) -> Self {
        self.lists.extend(other.lists);
        self.unordered |= other.unordered;
        self
    }

    /// At least as many as the documents, from the lists' lengths only (a document in two lists
    /// counts twice).
    pub fn bound(&self) -> usize {
        self.lists.iter().map(|list| list.len()).sum()
    }

    /// The documents, sorted, each once. One list is its own answer; more are merged.
    pub fn read(&self) -> Cow<'a, [u32]> {
        #[cfg(any(test, feature = "test-support"))]
        POSTINGS_READ.with(|read| read.set(read.get() + self.bound()));
        match self.lists.as_slice() {
            [] => Cow::Borrowed(&[]),
            [list] if !self.unordered => Cow::Borrowed(list),
            lists => {
                let mut all: Vec<u32> = lists.concat();
                all.sort_unstable();
                all.dedup();
                Cow::Owned(all)
            }
        }
    }
}
