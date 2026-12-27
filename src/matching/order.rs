//! A load assigns numbers in name order. A rename or an addition can move
//! one of them. Keep the runs still in order so searches need no row sort.
use super::shelf::RoaringBitmap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Default)]
pub(crate) struct Order(Arc<[Range<u32>]>);

impl Order {
    pub fn of(places: impl IntoIterator<Item = u32>) -> Self {
        let mut runs = Vec::<Range<u32>>::new();
        for place in places {
            match runs.last_mut() {
                Some(run) if run.end == place => run.end += 1,
                _ => runs.push(place..place + 1),
            }
        }
        Self(runs.into())
    }

    pub fn runs(&self) -> &[Range<u32>] {
        &self.0
    }

    pub fn select(&self, found: RoaringBitmap) -> Ordered {
        let mut spans = Vec::new();
        if self.0.len() > 1 {
            let mut row = 0;
            for run in self.0.iter() {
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
#[derive(Clone)]
pub(crate) struct Ordered {
    found: RoaringBitmap,
    order: Order,
    spans: Vec<(usize, Range<usize>)>,
}

impl Ordered {
    /// The same run order and the same note numbers give exactly the same rows.
    pub fn same_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.order.0, &other.order.0) && self.found == other.found
    }

    pub fn len(&self) -> usize {
        self.found.len() as usize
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
                .iter()
                .find_map(|run| choices.range(run.clone()).next())?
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
