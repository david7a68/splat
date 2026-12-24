use std::borrow::Cow;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static POSTINGS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests count the entries that a search takes from an index.
pub(super) fn took(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    POSTINGS_READ.with(|read| read.set(read.get() + count));
    let _ = count;
}

#[derive(Clone, Default)]
pub struct Postings<'a> {
    lists: Vec<&'a [u32]>,
    unordered: bool,
}

impl<'a> Postings<'a> {
    pub fn new(lists: Vec<&'a [u32]>) -> Self {
        Self {
            lists,
            unordered: false,
        }
    }

    pub fn one(list: &'a [u32]) -> Self {
        Self::new(vec![list])
    }

    pub fn unordered(list: &'a [u32]) -> Self {
        Self {
            lists: vec![list],
            unordered: true,
        }
    }

    pub fn narrowest(
        filters: impl IntoIterator<Item = Option<Self>>,
        search: impl FnOnce(usize) -> Option<Vec<u32>>,
    ) -> Option<Cow<'a, [u32]>> {
        let filter = filters.into_iter().flatten().min_by_key(Self::bound);
        let limit = filter.as_ref().map_or(usize::MAX, Self::bound);
        search(limit)
            .map(Cow::Owned)
            .or_else(|| filter.map(|p| p.read()))
    }

    pub fn bound(&self) -> usize {
        self.lists.iter().map(|list| list.len()).sum()
    }

    pub fn read(&self) -> Cow<'a, [u32]> {
        took(self.bound());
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
