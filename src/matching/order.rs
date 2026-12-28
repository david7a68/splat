//! Most files start in name order. History, and a list after a rename,
//! can instead have many short runs of consecutive file numbers.
use super::shelf::RoaringBitmap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Default)]
pub struct Order(Arc<Vec<Part>>);

/// At most this many neighbours to check at each level. A long run in
/// file order takes one place, whether it has ten files or a hundred thousand.
const WIDTH: usize = 24;

#[derive(Clone)]
pub(crate) enum Part {
    Run(Range<u32>),
    Group(Arc<Group>),
}

#[derive(Clone)]
pub(crate) struct Group {
    members: RoaringBitmap,
    parts: Vec<Part>,
}

impl Part {
    fn group(parts: Vec<Part>) -> Self {
        let mut members = RoaringBitmap::new();
        for part in &parts {
            part.include(&mut members);
        }
        Self::Group(Arc::new(Group { members, parts }))
    }

    fn split(parts: &mut Vec<Self>) -> [Self; 2] {
        let right = parts.split_off(WIDTH / 2);
        [Self::group(std::mem::take(parts)), Self::group(right)]
    }

    fn include(&self, set: &mut RoaringBitmap) {
        match self {
            Self::Run(range) => {
                set.insert_range(range.clone());
            }
            Self::Group(group) => *set |= &group.members,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Run(range) => range.len(),
            Self::Group(group) => group.members.len() as usize,
        }
    }

    fn last(&self) -> u32 {
        match self {
            Self::Run(range) => range.end - 1,
            Self::Group(group) => group.parts.last().expect("nonempty group").last(),
        }
    }

    pub(crate) fn contains(&self, at: u32) -> bool {
        match self {
            Self::Run(range) => range.contains(&at),
            Self::Group(group) => group.members.contains(at),
        }
    }

    pub(crate) fn count(&self, found: &RoaringBitmap) -> usize {
        match self {
            Self::Run(range) if range.len() == 1 => usize::from(found.contains(range.start)),
            Self::Run(range) => found.range_cardinality(range.clone()) as usize,
            Self::Group(group) => found.intersection_len(&group.members) as usize,
        }
    }
}

/// Add a file to one run. Split a full group on the way back up so later
/// searches still visit one bounded group at each level.
fn insert(parts: &mut Vec<Part>, mut rank: usize, at: u32) {
    for i in 0..parts.len() {
        let len = parts[i].len();
        if rank > len {
            rank -= len;
            continue;
        }
        match &mut parts[i] {
            Part::Run(range) if rank == len && range.end == at => range.end += 1,
            Part::Run(range) => {
                let cut = range.start + rank as u32;
                let split = [range.start..cut, at..at + 1, cut..range.end];
                parts.splice(
                    i..=i,
                    split.into_iter().filter(|r| !r.is_empty()).map(Part::Run),
                );
            }
            Part::Group(group) => {
                let group = Arc::make_mut(group);
                insert(&mut group.parts, rank, at);
                if group.parts.len() > WIDTH {
                    let pair = Part::split(&mut group.parts);
                    parts.splice(i..=i, pair);
                } else {
                    group.members.insert(at);
                }
            }
        }
        return;
    }
    parts.push(Part::Run(at..at + 1));
}

#[cfg(test)]
thread_local! {
    pub(crate) static PARTS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Order {
    pub fn of(places: impl IntoIterator<Item = u32>) -> Self {
        let mut parts = Vec::new();
        for at in places {
            if let Some(Part::Run(range)) = parts.last_mut()
                && range.end == at
            {
                range.end += 1;
            } else {
                parts.push(Part::Run(at..at + 1));
            }
        }
        while parts.len() > WIDTH {
            parts = parts
                .chunks(WIDTH)
                .map(|chunk| Part::group(chunk.to_vec()))
                .collect();
        }
        Self(Arc::new(parts))
    }

    /// Count complete groups before the file, then search the one run
    /// that can contain it.
    pub fn rank(&self, compare: impl Fn(u32) -> std::cmp::Ordering) -> usize {
        let mut before = 0;
        let mut parts = self.0.as_slice();
        loop {
            let n = parts.partition_point(|part| compare(part.last()).is_lt());
            before += parts[..n].iter().map(Part::len).sum::<usize>();
            match parts.get(n) {
                None => return before,
                Some(Part::Group(group)) => parts = &group.parts,
                Some(Part::Run(range)) => {
                    let (mut lo, mut hi) = (range.start, range.end);
                    while lo < hi {
                        let mid = lo.midpoint(hi);
                        if compare(mid).is_lt() {
                            lo = mid + 1;
                        } else {
                            hi = mid;
                        }
                    }
                    return before + (lo - range.start) as usize;
                }
            }
        }
    }

    /// Insert a new position, greater than every old position.
    pub fn insert_next(&mut self, at: u32, rank: usize) {
        let parts = Arc::make_mut(&mut self.0);
        insert(parts, rank, at);
        if parts.len() > WIDTH {
            *parts = Part::split(parts).into();
        }
    }

    /// The first run accepted by the caller. Skipping a group skips all
    /// its runs. Headings can count more than one hit in the same file.
    pub(crate) fn run(&self, mut enter: impl FnMut(&Part) -> bool) -> Option<Range<u32>> {
        let mut parts = self.0.as_slice();
        loop {
            match parts.iter().find(|part| {
                #[cfg(test)]
                PARTS_READ.set(PARTS_READ.get() + 1);
                enter(part)
            })? {
                Part::Run(range) => return Some(range.clone()),
                Part::Group(group) => parts = &group.parts,
            }
        }
    }

    /// Walk all the runs for callers that need the entire result.
    pub fn runs(&self) -> impl Iterator<Item = Range<u32>> + '_ {
        let mut stack = vec![self.0.iter()];
        std::iter::from_fn(move || {
            loop {
                match stack.last_mut()?.next() {
                    Some(Part::Run(range)) => {
                        #[cfg(test)]
                        PARTS_READ.set(PARTS_READ.get() + 1);
                        return Some(range.clone());
                    }
                    Some(Part::Group(group)) => stack.push(group.parts.iter()),
                    None => {
                        stack.pop();
                    }
                }
            }
        })
    }

    pub fn select(&self, found: RoaringBitmap) -> Ordered {
        let spans = if self.0.len() > 1 && !found.is_empty() {
            vec![Span::default(); self.0.len()]
        } else {
            Vec::new()
        };
        Ordered {
            found,
            spans,
            order: self.clone(),
        }
    }
}

/// A group of equal rank. Nearby rows reuse the count of matches in
/// each group they pass. Keep the counts with this search only.
#[derive(Clone, Default)]
pub struct Ordered {
    found: RoaringBitmap,
    order: Order,
    spans: Vec<Span>,
}

#[derive(Clone, Default)]
struct Span {
    count: OnceLock<usize>,
    children: OnceLock<Vec<Self>>,
}

#[cfg(test)]
impl Ordered {
    pub(crate) fn span_count(&self) -> usize {
        self.spans.len()
    }
}

impl Ordered {
    /// The same run order and the same note numbers give exactly the same rows.
    pub fn same_rows(&self, other: &Self) -> bool {
        self.same_order(other) && self.found == other.found
    }

    /// The same order also preserves the relative order of any subset.
    pub fn same_order(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.order.0, &other.order.0)
    }

    pub fn members(&self) -> &RoaringBitmap {
        &self.found
    }

    fn run(&self, mut enter: impl FnMut(&Part, usize) -> bool) -> Option<Range<u32>> {
        let mut spans = self.spans.iter();
        self.order.run(|part| {
            let span = spans.next();
            let count = || part.count(&self.found);
            let len = span.map_or_else(count, |s| *s.count.get_or_init(count));
            if !enter(part, len) {
                return false;
            }
            if let Some(span) = span
                && let Part::Group(group) = part
            {
                // Cache groups only. A run in History can be a single file.
                spans = if matches!(group.parts.first(), Some(Part::Group(_))) {
                    span.children
                        .get_or_init(|| vec![Span::default(); group.parts.len()])
                        .iter()
                } else {
                    [].iter()
                };
            }
            true
        })
    }

    /// Locate a row. A split also needs the parts we skip on the way.
    fn locate(&self, mut row: usize, mut skip: impl FnMut(&Part)) -> Option<(Range<u32>, u32)> {
        let run = self.run(|part, len| {
            if row < len {
                return true;
            }
            if len != 0 {
                skip(part);
                row -= len;
            }
            false
        })?;
        let at = if run.len() == 1 {
            run.start
        } else {
            let before = self.found.range_cardinality(..run.start) as usize;
            self.found.select((before + row) as u32)?
        };
        Some((run, at))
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
            let (run, at) = self
                .locate(mid, |part| part.include(&mut prefix))
                .expect("the middle row");
            prefix.insert_range(run.start..at);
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
        if self.spans.is_empty() {
            self.found.select(row as u32)
        } else {
            self.locate(row, |_| {}).map(|(_, at)| at)
        }
    }

    /// Read a whole group in display order, without selecting each row from the start.
    pub fn numbers(&self) -> impl Iterator<Item = u32> {
        let natural = self.order.0.is_empty().then_some(&self.found);
        natural
            .into_iter()
            .flatten()
            .chain(self.order.runs().flat_map(|run| self.found.range(run)))
            .take(self.len())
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

    fn before(&self, take: impl Fn(&Part) -> bool) -> Option<(Range<u32>, usize)> {
        let mut row = 0;
        let run = self.run(|part, len| {
            if len != 0 && take(part) {
                return true;
            }
            row += len;
            false
        })?;
        Some((run, row))
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        let choices = &self.found & of;
        if choices.is_empty() {
            return None;
        }
        if choices.len() == self.found.len() {
            return Some(0);
        }
        if self.spans.is_empty() || choices.len() == 1 {
            return self.row_of(choices.min()?);
        }
        let (run, row) = self.before(|part| part.count(&choices) != 0)?;
        let first = choices.range(run.clone()).next()?;
        Some(row + self.found.range_cardinality(run.start..first) as usize)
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
        if self.spans.is_empty() {
            return Some(self.found.rank(at) as usize - 1);
        }
        let (range, row) = self.before(|part| part.contains(at))?;
        Some(row + self.found.range_cardinality(range.start..at) as usize)
    }
}
