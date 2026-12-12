//! A sorted list in blocks of at most [`MOST`] entries: a new entry goes into one block, so an
//! insert moves at most a block's entries and the list of blocks, never the whole list.
//! The order is the caller's: each search takes a predicate that is true for a first part of
//! the list and false after it, as `slice::partition_point` does.

/// The most entries a block holds before it splits in two.
const MOST: usize = 512;

use std::sync::Arc;

/// See the module's words.
#[derive(Clone)]
pub(super) struct Blocks<T> {
    /// Each block holds one or more entries; the blocks in order hold the list in order.
    blocks: imbl::Vector<Arc<Vec<T>>>,
}

/// A place in a [`Blocks`]: a block and an entry in it, or the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    block: usize,
    entry: usize,
}

impl<T: Copy> Blocks<T> {
    /// The list of `sorted`, as it is.
    pub(super) fn of(sorted: Vec<T>) -> Self {
        let blocks = sorted
            .chunks(MOST / 2)
            .map(|block| Arc::new(block.to_vec()))
            .collect();
        Self { blocks }
    }

    /// The first place whose entry `before` is false for (the end when it is true for each).
    /// Each entry the search tests is counted (`visited`).
    pub(super) fn partition_point(&self, mut before: impl FnMut(&T) -> bool) -> At {
        let mut test = |entry: &T| {
            visited(1);
            before(entry)
        };
        let block = self
            .blocks
            .binary_search_by(|block| {
                if test(block.last().expect("a block is never empty")) {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                }
            })
            .unwrap_or_else(|at| at);
        match self.blocks.get(block) {
            None => self.end(),
            Some(entries) => At {
                block,
                entry: entries.partition_point(&mut test),
            },
        }
    }

    /// The end of the list.
    fn end(&self) -> At {
        At {
            block: self.blocks.len(),
            entry: 0,
        }
    }

    /// The entry at `at` (`None` at the end).
    pub(super) fn get(&self, at: At) -> Option<T> {
        self.blocks.get(at.block)?.get(at.entry).copied()
    }

    /// The place after `at`.
    pub(super) fn next(&self, at: At) -> At {
        let entry = at.entry + 1;
        if self
            .blocks
            .get(at.block)
            .is_some_and(|block| entry < block.len())
        {
            At {
                block: at.block,
                entry,
            }
        } else {
            At {
                block: at.block + 1,
                entry: 0,
            }
        }
    }

    /// The entries from `at` on, in order.
    pub(super) fn from(&self, at: At) -> impl Iterator<Item = T> + '_ {
        let first = self
            .blocks
            .get(at.block)
            .map_or(&[][..], |block| &block[at.entry..]);
        first
            .iter()
            .chain(
                self.blocks
                    .focus()
                    .narrow((at.block + 1).min(self.blocks.len())..)
                    .into_iter()
                    .flat_map(|b| b.iter()),
            )
            .copied()
    }

    /// `value` at `at` (what `partition_point` gave for it), the entries from there one later.
    pub(super) fn insert(&mut self, at: At, value: T) {
        if self.blocks.is_empty() {
            self.blocks.push_back(Arc::new(vec![value]));
            return;
        }
        // The end is the end of the last block.
        let (block, entry) = if at.block == self.blocks.len() {
            let last = self.blocks.len() - 1;
            (last, self.blocks[last].len())
        } else {
            (at.block, at.entry)
        };
        let entries = Arc::make_mut(&mut self.blocks[block]);
        entries.insert(entry, value);
        if entries.len() > MOST {
            let second = entries.split_off(MOST / 2);
            self.blocks.insert(block + 1, Arc::new(second));
        }
    }

    /// Every entry, in order (tests).
    #[cfg(test)]
    pub(super) fn all(&self) -> Vec<T> {
        self.blocks.iter().flat_map(|b| b.iter()).copied().collect()
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many entries of an index's sorted lists a search tested on this thread: a test counts
    /// the work of a change.
    pub static ENTRIES_VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count `count` entries tested (tests only).
#[cfg_attr(not(any(test, feature = "test-support")), allow(unused_variables))]
pub(super) fn visited(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    ENTRIES_VISITED.with(|visited| visited.set(visited.get() + count));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_insert_keeps_the_order_and_splits_a_full_block() {
        let mut list = Blocks::of((0..2_000u32).map(|n| n * 2).collect());
        for n in (0..2_000u32).rev() {
            let at = list.partition_point(|&entry| entry < n * 2 + 1);
            list.insert(at, n * 2 + 1);
        }
        assert_eq!(list.all(), (0..4_000).collect::<Vec<u32>>());
        assert!(
            list.blocks
                .iter()
                .all(|block| !block.is_empty() && block.len() <= MOST)
        );
        let at = list.partition_point(|&entry| entry < 3_998);
        assert_eq!(list.get(at), Some(3_998));
        assert_eq!(list.get(list.next(list.next(at))), None);
        assert_eq!(list.from(at).collect::<Vec<_>>(), [3_998, 3_999]);
        let mut empty = Blocks::of(Vec::new());
        let at = empty.partition_point(|_: &u32| true);
        empty.insert(at, 5);
        assert_eq!(empty.all(), [5]);
    }
}
