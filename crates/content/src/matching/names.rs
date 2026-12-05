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
    }
}
