//! The first letter can match almost every note. Keep each rank in display
//! order at load and change time. A query joins a fixed number of shared
//! vectors, even for Show all. Longer searches use the full text indexes.
use super::{ContentIndex, Hit, Item, Origin, Rank, Typed, WrittenSearch};
use crate::body_search::letters;
use imbl::Vector;
use std::{collections::BTreeMap, sync::LazyLock};

/// At equal rank, entries precede sessions. Headings under exact names
/// follow all the exact names, including sessions.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Entry(Origin),
    Written,
    ExactHeading(Origin),
}

type Key = (Rank, Group);

/// Keep the high-volume prose postings small. Within a note the matching
/// headings precede the note, except for exact titles (a separate group).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Heading(u32),
    Entry,
    Written,
}

#[derive(Clone, Copy)]
pub(super) struct Row {
    at: u32,
    part: Part,
}

fn number(n: usize) -> u32 {
    u32::try_from(n).expect("fewer than 2^32 notes or headings")
}

impl Row {
    fn hit(self) -> Hit {
        let at = self.at as usize;
        match self.part {
            Part::Entry => Hit::Entry(at),
            Part::Heading(n) => Hit::Heading(at, n as usize),
            Part::Written => Hit::Written(at),
        }
    }
}

pub(super) enum Hits {
    Ranked(Vec<Hit>, std::collections::HashMap<Hit, usize>),
    Indexed(usize, Vec<(usize, bool, Vector<Row>)>),
}

impl Default for Hits {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl From<Vec<Hit>> for Hits {
    fn from(ranked: Vec<Hit>) -> Self {
        let positions = ranked
            .iter()
            .enumerate()
            .map(|(at, &hit)| (hit, at))
            .collect();
        Self::Ranked(ranked, positions)
    }
}

impl Hits {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Ranked(rows, _) => rows.len(),
            Self::Indexed(count, _) => *count,
        }
    }

    pub(super) fn get(&self, n: usize) -> Option<Hit> {
        match self {
            Self::Ranked(rows, _) => rows.get(n).copied(),
            Self::Indexed(_, groups) => {
                let &(base, _, ref rows) = groups.iter().rev().find(|(base, ..)| *base <= n)?;
                rows.get(n - base).map(|row| row.hit())
            }
        }
    }

    /// Each letter has a bounded set of ranks. Within each, use the same
    /// ordering that maintains postings on an edit.
    pub(super) fn position(&self, index: &ContentIndex, wanted: Hit) -> Option<usize> {
        let (at, part) = match wanted {
            Hit::Entry(at) => (at, Part::Entry),
            Hit::Heading(at, n) => (at, Part::Heading(number(n))),
            Hit::Written(at) => (at, Part::Written),
        };
        match self {
            Self::Ranked(_, positions) => positions.get(&wanted).copied(),
            Self::Indexed(_, groups) => groups.iter().find_map(|(base, written, rows)| {
                if *written != (part == Part::Written) {
                    return None;
                }
                rows.binary_search_by(|other| {
                    let other_at = other.at as usize;
                    let order = if *written {
                        other_at.cmp(&at)
                    } else {
                        index.compare_items(other_at, at)
                    };
                    order.then(other.part.cmp(&part))
                })
                .ok()
                .map(|slot| base + slot)
            }),
        }
    }

    pub(super) fn iter(&self) -> Box<dyn Iterator<Item = Hit> + '_> {
        match self {
            Self::Ranked(rows, _) => Box::new(rows.iter().copied()),
            Self::Indexed(_, groups) => Box::new(
                groups
                    .iter()
                    .flat_map(|(_, _, rows)| rows.iter().map(|row| row.hit())),
            ),
        }
    }
}

/// An initial load is already sorted. Updates use the order of the
/// snapshot they are applied to, including names changed by a rename.
#[derive(Clone, Copy)]
pub(super) enum Change<'a> {
    Build,
    Add(&'a dyn Fn(usize, usize) -> std::cmp::Ordering),
    Remove(&'a dyn Fn(usize, usize) -> std::cmp::Ordering),
}

type Groups = BTreeMap<Key, Vector<Row>>;

#[derive(Clone, Default)]
pub(super) struct Letters {
    hits: BTreeMap<u8, Groups>,
    // Canvas searches files only. Paths count, headings do not get a separate row.
    files: BTreeMap<(u8, u8), Vector<usize>>,
}

fn each(mut bits: u64, mut visit: impl FnMut(u8, &'static Typed)) {
    static QUERIES: LazyLock<Vec<Typed>> = LazyLock::new(|| {
        (b'0'..=b'Z')
            .map(|c| Typed::new(&char::from(c.to_ascii_lowercase()).to_string()))
            .collect()
    });
    while bits != 0 {
        let slot = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        let typed = &QUERIES[slot];
        visit(typed.phrase().as_bytes()[0], typed);
    }
}

impl Letters {
    pub(super) fn find(&self, written: &Self, query: &str) -> Option<Hits> {
        let &[key] = query.as_bytes() else {
            return None;
        };
        if !key.is_ascii_lowercase() && !key.is_ascii_digit() {
            return None;
        }
        let mut groups: Vec<_> = [self, written]
            .into_iter()
            .filter_map(|index| index.hits.get(&key))
            .flatten()
            .collect();
        groups.sort_unstable_by_key(|&(key, _)| key);
        let mut count = 0;
        let mut indexed = Vec::with_capacity(groups.len());
        for (&(_, group), rows) in groups {
            indexed.push((count, group == Group::Written, rows.clone()));
            count += rows.len();
        }
        Some(Hits::Indexed(count, indexed))
    }

    fn put(&mut self, key: u8, group: Key, row: Row, change: Change<'_>) {
        let rows = self.hits.entry(key).or_default().entry(group).or_default();
        change.put(rows, row, |other, row, compare| {
            compare(other.at as usize, row.at as usize).then(other.part.cmp(&row.part))
        });
    }

    pub(super) fn written(&mut self, at: usize, note: &WrittenSearch, change: Change<'_>) {
        let title = letters(&note.title);
        let body = letters(&note.text);
        each(title | body, |key, typed| {
            let rank = super::matching::name_rank(&note.title, typed.phrase())
                .map_or(Rank::typed(6), Rank::typed);
            let row = Row {
                at: number(at),
                part: Part::Written,
            };
            self.put(key, (rank, Group::Written), row, change);
        });
    }

    pub(super) fn entry(&mut self, at: usize, item: &Item, prose: u64, change: Change<'_>) {
        if !item.searched() {
            return;
        }
        if item.in_world() && item.is_campaign_file() {
            let mut put = |key, tier| {
                let rows = self.files.entry((key, tier)).or_default();
                change.put(rows, at, |&other, &at, compare| compare(other, at));
            };
            put(0, 0);
            let mut bits = 0;
            super::world_words(item, &mut |words| bits |= letters(words));
            each(bits, |key, typed| put(key, tier(item, typed.phrase())));
        }
        let origin = item.origin();
        let mut title = letters(&item.lower);
        if item.in_world() {
            for alias in super::world::aliases(&item.entry) {
                title |= letters(&alias.to_lowercase());
            }
        }
        let body = prose | letters(&item.lower_body);
        let headings: Vec<_> = item
            .searchable_headings()
            .iter()
            .map(|h| letters(&h.to_lowercase()))
            .collect();
        each(title | body, |key, typed| {
            let bit = letters(typed.phrase());
            let rank = if title & bit != 0 {
                item.name_rank(typed).unwrap_or(Rank::typed(7))
            } else {
                Rank::typed(7)
            };
            let entry = Group::Entry(origin);
            let heading = if rank == Rank::typed(0) {
                Group::ExactHeading(origin)
            } else {
                entry
            };
            let at = number(at);
            for (n, &mask) in headings.iter().enumerate() {
                if mask & bit != 0 {
                    self.put(
                        key,
                        (rank, heading),
                        Row {
                            at,
                            part: Part::Heading(number(n)),
                        },
                        change,
                    );
                }
            }
            self.put(
                key,
                (rank, entry),
                Row {
                    at,
                    part: Part::Entry,
                },
                change,
            );
        });
    }
}

impl ContentIndex {
    /// Remove with the old order before a move. Insert once the new order is live.
    pub(super) fn change_letters(&mut self, at: usize, add: bool) {
        let mut index = std::mem::take(&mut self.letters);
        let compare = |a, b| self.compare_items(a, b);
        index.entry(
            at,
            &self.items[at],
            self.body_letters.get(at).copied().unwrap_or_default(),
            if add {
                Change::Add(&compare)
            } else {
                Change::Remove(&compare)
            },
        );
        self.letters = index;
    }
}

impl Change<'_> {
    fn put<T: Clone>(
        self,
        rows: &mut Vector<T>,
        row: T,
        order: impl Fn(&T, &T, &dyn Fn(usize, usize) -> std::cmp::Ordering) -> std::cmp::Ordering,
    ) {
        let compare = match self {
            Change::Build => {
                rows.push_back(row);
                return;
            }
            Change::Add(compare) | Change::Remove(compare) => compare,
        };
        let place = rows.binary_search_by(|other| order(other, &row, compare));
        match (place, self) {
            (Err(slot), Change::Add(_)) => rows.insert(slot, row),
            (Ok(slot), Change::Remove(_)) => {
                rows.remove(slot);
            }
            _ => unreachable!("one posting per search row"),
        }
    }
}

/// Campaign files in literal title rank, then natural name order. A persistent
/// vector gives both ends of the list without cloning every matching path.
pub struct FileRows {
    rows: Vector<usize>,
    name: String,
}

fn tier(item: &Item, name: &str) -> u8 {
    if name.is_empty() {
        0
    } else {
        item.name_match(name).map_or(u8::MAX, |(tier, _)| tier)
    }
}

impl FileRows {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn at(&self, row: usize) -> usize {
        self.rows[row]
    }

    /// Only the requested key crosses the picker boundary.
    pub fn path(&self, index: &ContentIndex, row: usize) -> Option<String> {
        self.rows
            .get(row)
            .map(|&at| index.items[at].entry.path.clone())
    }

    pub fn position(&self, index: &ContentIndex, at: usize) -> Option<usize> {
        let rank = tier(&index.items[at], &self.name);
        self.rows
            .binary_search_by(|&other| {
                tier(&index.items[other], &self.name)
                    .cmp(&rank)
                    .then_with(|| index.compare_items(other, at))
            })
            .ok()
    }

    pub fn unique(&self, index: &ContentIndex) -> bool {
        index.unique_first(
            &self.rows.iter().take(2).copied().collect::<Vec<_>>(),
            &self.name,
        )
    }
}

impl ContentIndex {
    pub fn world_files(&self, words: &str) -> FileRows {
        let query = super::filters::Query::parse(words);
        let name = query.text.trim().to_lowercase();
        let indexed = match name.as_bytes() {
            [] => Some(0),
            &[key] if key.is_ascii_alphanumeric() => Some(key),
            _ => None,
        };
        let mut rows = Vector::new();
        if let Some(key) = indexed.filter(|_| !query.filtered()) {
            for (_, group) in self.letters.files.range((key, 0)..=(key, u8::MAX)) {
                rows.append(group.clone());
            }
        } else {
            let filter = Default::default();
            let positions = if query.filtered() {
                self.filtered_notes(&query, &filter)
            } else {
                let docs = self.world_words.holding_phrase(&name);
                #[cfg(any(test, feature = "test-support"))]
                super::RANKED.with(|count| count.set(count.get() + docs.len()));
                docs.into_iter()
                    .filter_map(|doc| self.matching_note(doc, &name, &filter))
                    .collect()
            };
            let mut ranks = BTreeMap::<u8, Vec<usize>>::new();
            for at in positions {
                let item = &self.items[at];
                if item.is_campaign_file() {
                    ranks.entry(tier(item, &name)).or_default().push(at);
                }
            }
            for mut group in ranks.into_values() {
                if !self.appended.is_empty() {
                    self.sort_positions(&mut group);
                }
                rows.extend(group);
            }
        }
        FileRows { rows, name }
    }
}
