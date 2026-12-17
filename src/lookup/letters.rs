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
    Ranked(Vec<Hit>),
    Indexed(Vector<Row>),
}

impl Default for Hits {
    fn default() -> Self {
        Self::Ranked(Vec::new())
    }
}

impl From<Vec<Hit>> for Hits {
    fn from(ranked: Vec<Hit>) -> Self {
        Self::Ranked(ranked)
    }
}

impl Hits {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Ranked(rows) => rows.len(),
            Self::Indexed(rows) => rows.len(),
        }
    }

    pub(super) fn get(&self, n: usize) -> Option<Hit> {
        match self {
            Self::Ranked(rows) => rows.get(n).copied(),
            Self::Indexed(rows) => rows.get(n).map(|row| row.hit()),
        }
    }

    pub(super) fn iter(&self) -> Box<dyn Iterator<Item = Hit> + '_> {
        match self {
            Self::Ranked(rows) => Box::new(rows.iter().copied()),
            Self::Indexed(rows) => Box::new(rows.iter().map(|row| row.hit())),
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
pub(super) struct Letters(BTreeMap<u8, Groups>);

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
            .filter_map(|index| index.0.get(&key))
            .flatten()
            .collect();
        groups.sort_unstable_by_key(|&(key, _)| key);
        let mut indexed = Vector::new();
        for (_, rows) in groups {
            indexed.append(rows.clone());
        }
        Some(Hits::Indexed(indexed))
    }

    fn put(&mut self, key: u8, group: Key, row: Row, change: Change<'_>) {
        let rows = self.0.entry(key).or_default().entry(group).or_default();
        let compare = match change {
            Change::Build => {
                rows.push_back(row);
                return;
            }
            Change::Add(compare) | Change::Remove(compare) => compare,
        };
        let place = rows.binary_search_by(|other| {
            compare(other.at as usize, row.at as usize).then(other.part.cmp(&row.part))
        });
        match (place, change) {
            (Err(slot), Change::Add(_)) => rows.insert(slot, row),
            (Ok(slot), Change::Remove(_)) => {
                rows.remove(slot);
            }
            _ => unreachable!("one posting per search row"),
        }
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
        let origin = item.origin();
        let mut title = letters(&item.lower);
        if item.in_world() {
            for alias in super::world::aliases(&item.entry) {
                title |= letters(&alias.to_lowercase());
            }
        }
        let body = prose | letters(&item.lower_body);
        let headings: Vec<_> = item
            .headings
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
