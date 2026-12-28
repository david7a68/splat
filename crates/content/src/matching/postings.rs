use crate::content::creature_filter::FactList;
use roaring::{MultiOps, RoaringBitmap};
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

#[derive(Clone)]
enum Lists<'a> {
    Source(&'a [u32]),
    Facts(Vec<&'a FactList>),
}

#[derive(Clone)]
pub struct Postings<'a>(Lists<'a>);

impl Default for Postings<'_> {
    fn default() -> Self {
        Self::one(&[])
    }
}

impl<'a> Postings<'a> {
    pub(crate) fn new(lists: Vec<&'a FactList>) -> Self {
        Self(Lists::Facts(lists))
    }

    pub fn one(list: &'a [u32]) -> Self {
        Self(Lists::Source(list))
    }

    pub fn narrowest(filters: impl IntoIterator<Item = Option<Self>>) -> Option<Cow<'a, [u32]>> {
        let filter = filters.into_iter().flatten().min_by_key(Self::bound);
        filter.map(|p| p.read())
    }

    pub fn bound(&self) -> usize {
        match &self.0 {
            Lists::Source(list) => list.len(),
            Lists::Facts(lists) => lists.iter().map(|list| list.ids().len()).sum(),
        }
    }

    pub(crate) fn mask(&self) -> RoaringBitmap {
        match &self.0 {
            Lists::Source(_) => self.read().iter().copied().collect(),
            Lists::Facts(lists) => lists.iter().map(|list| list.mask()).union(),
        }
    }

    pub fn read(&self) -> Cow<'a, [u32]> {
        let bound = self.bound();
        took(bound);
        let lists = match &self.0 {
            Lists::Source(list) => return Cow::Borrowed(list),
            Lists::Facts(lists) => lists.as_slice(),
        };
        match lists {
            [] => Cow::Borrowed(&[]),
            [list] => Cow::Borrowed(list.read()),
            lists => {
                let mut all = Vec::with_capacity(bound);
                for list in lists {
                    all.extend(list.ids().iter().copied());
                }
                all.sort_unstable();
                all.dedup();
                Cow::Owned(all)
            }
        }
    }
}
