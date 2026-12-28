//! Titles and aliases, with enough information to rank literal matches
//! before reading a row. Each alias has its own columns, so a short alias
//! never lends its length to a better match in another name.
use super::{names::Columns, shelf::Form, words};
use roaring::RoaringBitmap;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

type Sets = BTreeMap<usize, Arc<RoaringBitmap>>;
type Fits = BTreeMap<(u8, usize), RoaringBitmap>;

/// Links rank the start of a later word. A World value needs the whole word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    Link,
    Value,
}

#[derive(Clone, Default)]
struct Field {
    names: Columns,
    starts: Sets,
    ends: Sets,
    lengths: Sets,
    /// Word counts of short names, before a label like `[Condition]`.
    short: Sets,
}

/// A label in brackets need not be part of a spelling correction.
pub(super) fn name_length(name: &str) -> usize {
    words(name.split(" [").next().unwrap_or(name)).count()
}

/// Typed words, their other forms, and (for suggestions) close spellings.
#[derive(Clone, Copy)]
pub(super) struct Spellings<'a> {
    pub words: &'a [String],
    pub close: &'a [Form],
}

impl Spellings<'_> {
    /// A typed or corrected word can stand at the start of a longer word.
    /// Its other forms can only match whole words, at a lower rank.
    fn choices(&self, exact: bool) -> impl Iterator<Item = (&str, bool)> {
        let words = if exact { &self.words[..1] } else { self.words };
        let typed = words
            .iter()
            .enumerate()
            .map(move |(n, s)| (s.as_str(), exact || n > 0));
        let near = self.close.iter().filter_map(move |form| match form {
            Form::Start(word) => Some((word.as_str(), exact)),
            Form::Word(word) if !exact => Some((word.as_str(), true)),
            _ => None,
        });
        typed.chain(near)
    }
}

/// str::match_indices skips later occurrences which overlap a previous one.
fn skip_overlaps(
    recent: &mut VecDeque<(usize, RoaringBitmap)>,
    from: usize,
    rows: &mut RoaringBitmap,
) {
    while recent.front().is_some_and(|(end, _)| *end <= from) {
        recent.pop_front();
    }
    for (_, earlier) in recent.iter() {
        *rows -= earlier;
    }
}

impl Field {
    fn mark(&mut self, at: usize, name: &str, add: bool) {
        let edit = |sets: &mut Sets, key| {
            if add {
                Arc::make_mut(sets.entry(key).or_default()).insert(at as u32);
            } else if let Some(rows) = sets.get_mut(&key) {
                let rows = Arc::make_mut(rows);
                rows.remove(at as u32);
                if rows.is_empty() {
                    sets.remove(&key);
                }
            }
        };
        let count = name_length(name);
        if count <= 2 {
            edit(&mut self.short, count);
        }
        edit(&mut self.lengths, name.chars().count());
        edit(&mut self.ends, name.len());
        for (from, c) in name.char_indices() {
            if !c.is_alphanumeric() {
                edit(&mut self.starts, from + c.len_utf8());
                edit(&mut self.ends, from);
            }
        }
    }

    fn exact(&self, prefix: &RoaringBitmap, words: &str) -> RoaringBitmap {
        let length = self.lengths.get(&words.chars().count());
        length.map_or_else(RoaringBitmap::new, |of| prefix & &**of)
    }

    /// Word starts and whole words at each position in this name.
    fn words<'a>(
        &'a self,
        words: &'a str,
    ) -> impl Iterator<Item = (usize, RoaringBitmap, RoaringBitmap)> + 'a {
        let mut recent = VecDeque::new();
        self.names
            .occurrences(words)
            .filter_map(move |(from, mut rows)| {
                // A later occurrence inside one alphanumeric word cannot
                // start a new word. An alternate phrase can overlap itself.
                if words.contains(' ') {
                    skip_overlaps(&mut recent, from, &mut rows);
                    if !rows.is_empty() {
                        recent.push_back((from + words.len(), rows.clone()));
                    }
                }
                if from != 0 {
                    rows &= &**self.starts.get(&from)?;
                }
                let ends = self.ends.get(&(from + words.len()));
                let whole = ends.map_or_else(RoaringBitmap::new, |of| &rows & &**of);
                (!rows.is_empty()).then_some((from, rows, whole))
            })
    }

    fn with_words(
        &self,
        first: Spellings<'_>,
        second: Option<Spellings<'_>>,
        exact: bool,
    ) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        let mut positions = BTreeMap::<usize, [RoaringBitmap; 2]>::new();
        for (side, part) in std::iter::once(first).chain(second).enumerate() {
            for (word, complete) in part.choices(exact) {
                for (at, start, whole) in self.words(word) {
                    let rows = if complete { whole } else { start };
                    if second.is_none() {
                        found |= rows;
                    } else if !rows.is_empty() {
                        positions.entry(at).or_default()[side] |= rows;
                    }
                }
            }
            if positions.is_empty() {
                return found;
            }
        }
        // Both terms must have their own position in the name.
        let (mut first, mut second) = (RoaringBitmap::new(), RoaringBitmap::new());
        for [a, b] in positions.into_values() {
            found |= &a & &second;
            found |= &b & &first;
            first |= a;
            second |= b;
        }
        found
    }

    fn tiers(&self, words: &str, kind: Match) -> [RoaringBitmap; 4] {
        let mut tiers = std::array::from_fn(|_| RoaringBitmap::new());
        let mut recent = VecDeque::<(usize, RoaringBitmap)>::new();
        for (from, mut rows) in self.names.occurrences(words) {
            if from == 0 {
                tiers[0] = self.exact(&rows, words);
                tiers[1] = rows;
                continue;
            }
            // A prefix already wins over every later occurrence.
            rows -= &tiers[1];
            let end = from + words.len();
            if kind == Match::Link {
                skip_overlaps(&mut recent, from, &mut rows);
            }
            if rows.is_empty() {
                continue;
            }
            if let Some(start) = self.starts.get(&from) {
                let first = &rows & &**start;
                match kind {
                    Match::Link => tiers[2] |= first,
                    Match::Value => {
                        if let Some(after) = self.ends.get(&end) {
                            tiers[2] |= first & &**after;
                        }
                    }
                }
            }
            tiers[3] |= &rows;
            if kind == Match::Link {
                recent.push_back((end, rows));
            }
        }
        tiers
    }
}

/// Every name is in lower case. Blank searches use the unfiltered list.
#[derive(Clone, Default)]
pub struct Labels(Vec<Arc<Field>>);

impl Labels {
    pub fn new(rows: impl IntoIterator<Item = Vec<String>>) -> Self {
        let mut labels = Vec::<Vec<(usize, String)>>::new();
        for (at, row) in rows.into_iter().enumerate() {
            for (n, name) in row.into_iter().enumerate() {
                if n == labels.len() {
                    labels.push(Vec::new());
                }
                labels[n].push((at, name));
            }
        }
        let field = |names: Vec<(usize, String)>| {
            let mut field = Field::default();
            for (at, name) in &names {
                field.mark(*at, name, true);
            }
            field.names = Columns::numbered(names.into_iter());
            Arc::new(field)
        };
        Self(labels.into_iter().map(field).collect())
    }

    pub fn replace(&mut self, at: usize, old: &[String], new: &[String]) {
        for n in 0..old.len().max(new.len()) {
            let (old, new) = (old.get(n), new.get(n));
            if old == new {
                continue;
            }
            if n == self.0.len() {
                self.0.push(Arc::default());
            }
            let field = Arc::make_mut(&mut self.0[n]);
            if let Some(old) = old {
                field.mark(at, old, false);
            }
            if let Some(new) = new {
                field.mark(at, new, true);
            }
            field.names.replace(
                at,
                old.map_or("", String::as_str),
                new.map_or("", String::as_str),
            );
        }
    }

    pub fn holding(&self, words: &str) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        if !words.is_empty() {
            for field in &self.0 {
                found |= field.names.holding(words);
            }
        }
        found
    }

    pub(super) fn in_title(&self, words: &str) -> RoaringBitmap {
        self.0
            .first()
            .map_or_else(RoaringBitmap::new, |field| field.names.holding(words))
    }

    pub(super) fn word(&self, word: &str, whole: bool) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        for field in &self.0 {
            for (_, start, complete) in field.words(word) {
                found |= if whole { complete } else { start };
            }
        }
        found
    }

    /// Match one or two words in the same title or alias, in either order.
    /// Keep the short matches separate. A different alias cannot supply
    /// a shorter length or the second word.
    pub(super) fn with_words(
        &self,
        first: Spellings<'_>,
        second: Option<Spellings<'_>>,
        exact: bool,
    ) -> [RoaringBitmap; 2] {
        let mut short = RoaringBitmap::new();
        let mut all = RoaringBitmap::new();
        let count = if second.is_some() { 2 } else { 1 };
        let corrected = !first.close.is_empty() || second.is_some_and(|p| !p.close.is_empty());
        for field in &self.0 {
            let found = field.with_words(first, second, exact);
            if corrected && !found.is_empty() {
                for (_, rows) in field.short.range(..=count) {
                    short |= &found & &**rows;
                }
            }
            all |= found;
        }
        [short, all]
    }

    /// Keep each note at its best title or alias rank.
    pub fn ranks(&self, words: &str) -> [RoaringBitmap; 4] {
        self.ranked(words, Match::Value)
    }

    /// Like name_fit, but keep ties in list order regardless of the name's length.
    pub fn link_ranks(&self, words: &str) -> [RoaringBitmap; 4] {
        self.ranked(words, Match::Link)
    }

    fn ranked(&self, words: &str, kind: Match) -> [RoaringBitmap; 4] {
        let mut ranks = std::array::from_fn(|_| RoaringBitmap::new());
        if !words.is_empty() {
            for field in &self.0 {
                let tiers = field.tiers(words, kind);
                for (rank, rows) in ranks.iter_mut().zip(tiers) {
                    *rank |= rows;
                }
            }
            let mut used = RoaringBitmap::new();
            for rows in &mut ranks {
                *rows -= &used;
                used |= &*rows;
            }
        }
        ranks
    }

    /// Items with this exact title or alias.
    pub fn exact(&self, words: &str) -> RoaringBitmap {
        let mut matched = RoaringBitmap::new();
        if !words.is_empty() {
            for field in &self.0 {
                let prefix = field.names.starting_at(0, words);
                matched |= field.exact(&prefix, words);
            }
        }
        matched
    }

    /// Use the best name or alias for each row.
    pub fn fits(&self, words: &str) -> Fits {
        self.ordered(words, false)
    }

    /// Timeline links use reverse chronological order within a tied rank.
    pub fn latest(&self, words: &str) -> impl Iterator<Item = ((u8, usize), usize)> + use<> {
        self.fits(words).into_iter().flat_map(|(fit, rows)| {
            rows.into_iter().rev().map(move |at| {
                super::postings::took(1);
                (fit, at as usize)
            })
        })
    }

    /// Prefer a canvas name to a match in the same name with its extension.
    pub fn with_fallback(&self, words: &str) -> Fits {
        self.ordered(words, true)
    }

    fn ordered(&self, words: &str, fallback: bool) -> Fits {
        let mut found = Fits::new();
        if words.is_empty() {
            return found;
        }
        let mut already = RoaringBitmap::new();
        for field in &self.0 {
            let mut tiers = field.tiers(words, Match::Link);
            for (tier, rows) in tiers.iter_mut().enumerate() {
                *rows -= &already;
                if rows.is_empty() {
                    continue;
                }
                if fallback {
                    already |= &*rows;
                }
                for (&length, of) in &field.lengths {
                    let group = &*rows & &**of;
                    if !group.is_empty() {
                        *found.entry((tier as u8, length)).or_default() |= group;
                    }
                }
            }
        }
        // An alias can beat the title. Keep a row only at its best rank.
        if !fallback {
            let mut used = RoaringBitmap::new();
            found.retain(|_, rows| {
                *rows -= &used;
                used |= &*rows;
                !rows.is_empty()
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_and_its_aliases_keep_their_own_ranks_through_a_rename() {
        let names = [
            vec!["mill", "old mill gate", "mi"],
            vec!["the mill", "mill keeper"],
            vec!["windmill", "le café", "mill"],
            vec!["x.a.a.a", "ཀ mill", "南門"],
            vec!["canvas road", "canvas road.canvas"],
        ];
        let mut names = names.map(|row| row.into_iter().map(str::to_owned).collect::<Vec<_>>());
        let old = Labels::new(names.clone());
        let check = |labels: &Labels, names: &[Vec<String>]| {
            for words in [
                "m",
                "mill",
                "mill ",
                "ll",
                "old mi",
                ".a.",
                "é",
                "café",
                "門",
                "ཀ",
                "can",
                "road.canvas",
            ] {
                let mut holding = RoaringBitmap::new();
                for first in [false, true] {
                    let mut expected = Fits::new();
                    for (at, row) in names.iter().enumerate() {
                        let mut matches = row
                            .iter()
                            .filter_map(|name| crate::matching::name_fit(name, words));
                        let best = if first { matches.next() } else { matches.min() };
                        if let Some(fit) = best {
                            expected.entry(fit).or_default().insert(at as u32);
                            holding.insert(at as u32);
                        }
                    }
                    let found = if first {
                        labels.with_fallback(words)
                    } else {
                        labels.fits(words)
                    };
                    assert_eq!(found, expected, "{words}, first: {first}");
                }
                assert_eq!(labels.holding(words), holding, "{words}");
            }
        };
        let mut changed = old.clone();
        let before = names.clone();
        for (at, row) in [
            (1, vec!["south gate"]),
            (3, vec!["mill", "café", "gate", "old mi"]),
        ] {
            let new: Vec<_> = row.into_iter().map(str::to_owned).collect();
            changed.replace(at, &names[at], &new);
            names[at] = new;
        }
        check(&old, &before);
        check(&changed, &names);
    }
}
