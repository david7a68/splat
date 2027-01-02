pub mod asked;
pub mod choices;
pub mod fts;
mod index;
mod labels;
mod names;
mod postings;
pub mod shelf;
pub use index::{BodyIndex, LiteralIndex, LiteralWordIndex, LiteralWords, SearchIndex};
#[cfg(any(test, feature = "test-support"))]
pub use index::{DOCUMENTS_TOKENISED, LINE_LOOKUPS};
pub use labels::Labels;
#[cfg(any(test, feature = "test-support"))]
pub use names::{COLUMN_LOOKUPS, NAMES_INDEXED, NAMES_TESTED};
pub use names::{Columns, KeyedNames, NameList, Shown};
#[cfg(any(test, feature = "test-support"))]
pub use postings::POSTINGS_READ;

/// For sorted labels, mark the first byte that separates each group, then repeat
/// within each remaining tie. A shorter label can differ at its end. Identical
/// labels have no further split (for instance two copies of one file).
pub fn differences<T>(rows: &[T], label: fn(&T) -> &str) -> Vec<Vec<usize>> {
    let mut marks = vec![Vec::new(); rows.len()];
    let mut pending = vec![(0..rows.len(), 0)];
    while let Some((range, from)) = pending.pop() {
        if range.len() < 2 {
            continue;
        }
        let group = &rows[range.clone()];
        let first = label(&group[0]).as_bytes();
        let last = label(&group[group.len() - 1]).as_bytes();
        let at = from
            + first[from..]
                .iter()
                .zip(&last[from..])
                .take_while(|(a, b)| a == b)
                .count();
        if at == last.len() {
            continue;
        }
        for row in &mut marks[range.clone()] {
            row.push(at);
        }
        let part = |row: &T| label(row).as_bytes().get(at).copied();
        let mut start = range.start;
        for tie in group.chunk_by(|a, b| part(a) == part(b)) {
            if tie.len() > 1 && part(&tie[0]).is_some() {
                pending.push((start..start + tie.len(), at + 1));
            }
            start += tie.len();
        }
    }
    marks
}

pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Rank {
    pub typo: bool,
    tier: u8,
}

impl Rank {
    /// After each rank of a search.
    pub const LAST: Self = Self::typo(u8::MAX);

    pub const fn typed(tier: u8) -> Self {
        Self { typo: false, tier }
    }

    const fn typo(tier: u8) -> Self {
        Self { typo: true, tier }
    }

    /// The name says it, and not only a fact.
    pub fn is_in_name(self) -> bool {
        self.tier < if self.typo { 4 } else { 10 }
    }

    /// The name or a whole word of a fact says it, and not only the text.
    pub fn is_near(self) -> bool {
        self.tier < if self.typo { 4 } else { 11 }
    }
}

pub fn name_rank(name: &str, query: &str) -> Option<u8> {
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else {
        occurrence(name, query)
    }
}

/// How well a name fits the words that the DM typed for it, the best first: the whole name, its
/// start, the start of a later word, a part of a word. Then the shorter name is better.
pub fn name_fit(name: &str, words: &str) -> Option<(u8, usize)> {
    let starts = |(at, _): (usize, &str)| {
        let before = name[..at].chars().next_back();
        before.is_none_or(|c| !c.is_alphanumeric())
    };
    let fit = match () {
        () if name == words => 0,
        () if name.starts_with(words) => 1,
        () if name.match_indices(words).any(starts) => 2,
        () if name.contains(words) => 3,
        () => return None,
    };
    Some((fit, name.chars().count()))
}

pub fn names_lower_word(text: &str, name: &str) -> bool {
    occurrence(text, name) == Some(2)
}

fn occurrence(text: &str, name: &str) -> Option<u8> {
    if name.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(found) = text[from..].find(name) {
        let at = from + found;
        if whole_words_at(text, at..at + name.len()) {
            return Some(2);
        }
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    (from != 0).then_some(3)
}

pub fn whole_words_at(text: &str, range: std::ops::Range<usize>) -> bool {
    let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    boundary(text[..range.start].chars().next_back()) && boundary(text[range.end..].chars().next())
}

/// Each typed word takes a word of the name for itself.
fn assign(fits: &[Vec<bool>]) -> bool {
    let words = fits.first().map_or(0, Vec::len);
    let mut owner = vec![None; words];
    (0..fits.len()).all(|typed| augment(fits, typed, &mut vec![false; words], &mut owner))
}

fn augment(
    fits: &[Vec<bool>],
    typed: usize,
    seen: &mut [bool],
    owner: &mut [Option<usize>],
) -> bool {
    for word in 0..owner.len() {
        if seen[word] || !fits[typed][word] {
            continue;
        }
        seen[word] = true;
        if owner[word].is_none_or(|other| augment(fits, other, seen, owner)) {
            owner[word] = Some(typed);
            return true;
        }
    }
    false
}

fn typos_allowed(typed: &str) -> usize {
    match typed.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

fn within(a: &str, b: &str, limit: usize) -> bool {
    if a == b {
        return true;
    }
    if limit == 0 || a.len().abs_diff(b.len()) > limit * 4 {
        return false;
    }

    // Only the first difference needs a decision. With at most two edits
    // this visits at most 1 + 4 + 16 branches, even for a pasted long word.
    fn fits<T: Eq>(a: &[T], b: &[T], left: usize) -> bool {
        if left == 0 {
            return a == b;
        }
        if a.len().abs_diff(b.len()) > left {
            return false;
        }
        let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[same..], &b[same..]);
        a.is_empty()
            || b.is_empty()
            || fits(&a[1..], &b[1..], left - 1)
            || fits(&a[1..], b, left - 1)
            || fits(a, &b[1..], left - 1)
            || (a.get(1) == b.first() && b.get(1) == a.first() && fits(&a[2..], &b[2..], left - 1))
    }
    if a.is_ascii() && b.is_ascii() {
        fits(a.as_bytes(), b.as_bytes(), limit)
    } else {
        fits(
            &a.chars().collect::<Vec<_>>(),
            &b.chars().collect::<Vec<_>>(),
            limit,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_labels_split_again_only_within_each_tie() {
        let labels = ["Ash", "Ash", "Ash 2014", "Ash 2024", "Elm", "Elm"];
        let marks = differences(&labels, |label| label);
        assert_eq!(
            marks,
            [
                vec![0, 3],
                vec![0, 3],
                vec![0, 3, 6],
                vec![0, 3, 6],
                vec![0],
                vec![0],
            ]
        );
        assert_eq!(differences(&["é", "ê"], |label| label), [vec![1], vec![1]]);
        assert!(differences::<String>(&[], String::as_str).is_empty());
    }

    #[test]
    fn swapped_letters_are_one_change() {
        assert!(within("potion", "potoin", 1));
        assert!(within("healing", "healng", 1));
        assert!(!within("healing", "heeling", 0));
        assert!(within("tarrasque", "tarasquee", 2));
        assert!(!within("tarrasque", "tarasqu", 1));
    }
}
