//! A load assigns numbers in name order. A rename or an addition can move
//! one of them. Keep the runs still in order so searches need no row sort.
use super::shelf::RoaringBitmap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Order(Arc<Positions>);

/// The positions in display order and the last position of each consecutive run.
/// A new file takes the next free position, wherever its name belongs in the list.
#[derive(Clone, Default)]
struct Positions {
    rows: imbl::Vector<u32>,
    ends: imbl::OrdSet<u32>,
}

impl Order {
    pub fn of(places: impl IntoIterator<Item = u32>) -> Self {
        let rows: imbl::Vector<_> = places.into_iter().collect();
        let mut ends = imbl::OrdSet::new();
        for (&at, &next) in rows.iter().zip(rows.iter().skip(1)) {
            if next != at + 1 {
                ends.insert(at);
            }
        }
        ends.extend(rows.back().copied());
        Self(Arc::new(Positions { rows, ends }))
    }

    pub fn rank(&self, compare: impl Fn(u32) -> std::cmp::Ordering) -> usize {
        self.0
            .rows
            .binary_search_by(|&at| compare(at))
            .unwrap_or_else(|at| at)
    }

    /// Insert a new position, greater than every old position. Only its predecessor
    /// can stop or start a run. The following rows keep their positions.
    pub fn insert_next(&mut self, at: u32, rank: usize) {
        let order = Arc::make_mut(&mut self.0);
        if rank > 0 {
            let previous = order.rows[rank - 1];
            if previous + 1 == at {
                order.ends.remove(&previous);
            } else {
                order.ends.insert(previous);
            }
        }
        order.ends.insert(at);
        order.rows.insert(rank, at);
    }

    pub fn runs(&self) -> impl Iterator<Item = Range<u32>> + '_ {
        let mut rank = 0;
        std::iter::from_fn(move || {
            let start = *self.0.rows.get(rank)?;
            let last = *self.0.ends.get_next(&start)?;
            let run = start..last + 1;
            rank += run.len();
            Some(run)
        })
    }

    pub fn select(&self, found: RoaringBitmap) -> Ordered {
        let mut spans = Vec::new();
        if self.0.ends.len() > 1 {
            let mut row = 0;
            for run in self.runs() {
                let len = found.range_cardinality(run.clone()) as usize;
                if len != 0 {
                    let before = found.range_cardinality(..run.start) as usize;
                    spans.push((row, before..before + len));
                    row += len;
                }
            }
        }
        Ordered {
            found,
            spans,
            order: self.clone(),
        }
    }
}

/// A group of equal rank. Each span gives the first row it fills and
/// the positions in the bitmap that belong there.
#[derive(Clone, Default)]
pub struct Ordered {
    found: RoaringBitmap,
    order: Order,
    spans: Vec<(usize, Range<usize>)>,
}

impl Ordered {
    /// The same run order and the same note numbers give exactly the same rows.
    pub fn same_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.order.0, &other.order.0) && self.found == other.found
    }

    pub fn members(&self) -> &RoaringBitmap {
        &self.found
    }

    /// Split siblings in display order, even after a move or addition.
    pub fn halves(&self) -> [Self; 2] {
        let mid = self.len() / 2;
        let left = if self.spans.is_empty() {
            let mut prefix = self.found.clone();
            prefix.remove_biggest((self.len() - mid) as u64);
            prefix
        } else {
            let mut prefix = RoaringBitmap::new();
            for (from, span) in &self.spans {
                if *from >= mid {
                    break;
                }
                let first = self.found.select(span.start as u32).expect("a span");
                let last = span.start + span.len().min(mid - from) - 1;
                let last = self.found.select(last as u32).expect("a span");
                prefix.insert_range(first..=last);
            }
            prefix & &self.found
        };
        let right = &self.found - &left;
        [self.order.select(left), self.order.select(right)]
    }

    pub fn len(&self) -> usize {
        self.found.len() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub fn get(&self, row: usize) -> Option<u32> {
        if row >= self.len() {
            return None;
        }
        #[cfg(any(test, feature = "test-support"))]
        crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
        let at = self.spans.partition_point(|(from, _)| *from <= row);
        let position = match at {
            0 => row,
            _ => {
                let (from, span) = &self.spans[at - 1];
                span.start + (row - from)
            }
        };
        self.found.select(position as u32)
    }

    /// Read a whole group in display order, without selecting each row from the start.
    pub fn numbers(&self) -> impl Iterator<Item = u32> {
        // A selection without a sort order uses the numbers themselves, as in get.
        let natural = self.order.0.rows.is_empty().then_some(&self.found);
        natural
            .into_iter()
            .flatten()
            .chain(self.order.runs().flat_map(|run| self.found.range(run)))
    }

    /// Visit all results in one pass. Keep the same row count as a direct read.
    pub fn all_positions(&self) -> impl Iterator<Item = usize> {
        self.numbers().map(|at| {
            #[cfg(any(test, feature = "test-support"))]
            crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
            at as usize
        })
    }

    pub fn positions(self) -> impl Iterator<Item = usize> {
        (0..self.len()).map(move |row| self.get(row).expect("a result") as usize)
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        let choices = &self.found & of;
        let first = if self.spans.is_empty() {
            choices.min()?
        } else {
            self.order
                .runs()
                .find_map(|run| choices.range(run).next())?
        };
        self.row_of(first)
    }

    pub fn remove(&mut self, at: u32) {
        if self.found.remove(at) {
            *self = self.order.select(std::mem::take(&mut self.found));
        }
    }

    pub fn row_of(&self, at: u32) -> Option<usize> {
        if !self.found.contains(at) {
            return None;
        }
        let position = self.found.rank(at) as usize - 1;
        let span = self.spans.iter().find(|(_, span)| span.contains(&position));
        Some(span.map_or(position, |(from, span)| from + (position - span.start)))
    }
}
