//! Saved spellings for each free-text World field. Keep counts so a change to one
//! note removes a suggestion only when the last use goes away.
use super::{InlineField, Item, named_relationship, reader_field};
use crate::matching::{
    Columns,
    order::{Order, Ordered},
    shelf::RoaringBitmap,
};
use splat::content::formats::{one_or_many, unread_world};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Default)]
pub(crate) struct FieldUses(BTreeMap<InlineField, SavedValues>);

/// A spelling keeps its number until the next load. Only those still in use
/// appear in the menu, even if the last use goes away during an edit.
#[derive(Clone, Default)]
pub struct SavedValues {
    rows: imbl::Vector<Spelling>,
    numbers: imbl::HashMap<Arc<str>, u32>,
    live: Arc<RoaringBitmap>,
    order: Order,
    columns: Columns,
}

#[derive(Clone)]
struct Spelling {
    lower: Arc<str>,
    words: Arc<str>,
    uses: usize,
}

#[derive(Default)]
pub struct Suggestions {
    values: SavedValues,
    found: Ordered,
}

impl FieldUses {
    pub(crate) fn get(&self, field: InlineField) -> Option<&SavedValues> {
        self.0.get(&field)
    }

    #[cfg(test)]
    pub(crate) fn counts(&self) -> BTreeMap<InlineField, BTreeMap<&str, usize>> {
        self.0
            .iter()
            .map(|(&field, values)| {
                let counts = values
                    .rows
                    .iter()
                    .filter(|row| row.uses != 0)
                    .map(|row| (row.words.as_ref(), row.uses))
                    .collect();
                (field, counts)
            })
            .collect()
    }

    pub(crate) fn replace(&mut self, old: Option<&Item>, new: &Item) {
        let entry = |item: &Item| item.is_private() && item.entry.kind == "world";
        let old = old.filter(|item| entry(item));
        let new = entry(new).then_some(new);
        if old.is_none() && new.is_none() {
            return;
        }
        for &field in InlineField::ALL {
            if matches!(field, InlineField::Visibility | InlineField::Priority) {
                continue;
            }
            let key = field.key();
            let readable = |item: &&Item| unread_world(&item.entry, key).is_none();
            let before = old
                .filter(readable)
                .and_then(|item| reader_field(&item.entry, key));
            let after = new
                .filter(readable)
                .and_then(|item| reader_field(&item.entry, key));
            if before == after {
                continue;
            }
            for (value, add) in [(before, false), (after, true)] {
                let Some(value) = value else { continue };
                for words in one_or_many(value) {
                    let words = if field == InlineField::Relationships {
                        let Some((role, _)) = named_relationship(words) else {
                            continue;
                        };
                        role
                    } else {
                        words.trim()
                    };
                    if words.is_empty() || words.contains(['\r', '\n']) {
                        continue;
                    }
                    let list = self.0.entry(field).or_default();
                    list.change(words, add);
                    if list.live.is_empty() {
                        self.0.remove(&field);
                    }
                }
            }
        }
    }
}

impl SavedValues {
    fn change(&mut self, words: &str, add: bool) {
        let number = match self.numbers.get(words) {
            Some(&at) => at,
            None => {
                let at = u32::try_from(self.rows.len()).expect("fewer than 2^32 spellings");
                let lower = words.to_lowercase();
                let rank = self.order.rank(|n| {
                    let row = &self.rows[n as usize];
                    (row.lower.as_ref(), row.words.as_ref()).cmp(&(lower.as_str(), words))
                });
                self.order.insert_next(at, rank);
                self.columns.replace(at as usize, "", &lower);
                let words: Arc<str> = words.into();
                self.numbers.insert(words.clone(), at);
                self.rows.push_back(Spelling {
                    lower: lower.into(),
                    words,
                    uses: 0,
                });
                at
            }
        };
        let count = &mut self.rows[number as usize].uses;
        if add {
            *count += 1;
            if *count == 1 {
                Arc::make_mut(&mut self.live).insert(number);
            }
        } else {
            *count -= 1;
            if *count == 0 {
                Arc::make_mut(&mut self.live).remove(number);
            }
        }
    }

    pub fn contains(&self, words: &str) -> bool {
        self.numbers
            .get(words)
            .is_some_and(|&n| self.live.contains(n))
    }

    /// A pause can put the unfinished spelling in the index. Check the same
    /// revision for both the use count and the note that supplied it.
    pub fn only_on(&self, item: &Item, field: InlineField, words: &str) -> bool {
        self.numbers
            .get(words)
            .is_some_and(|&n| self.rows[n as usize].uses == 1)
            && reader_field(&item.entry, field.key())
                .is_some_and(|value| one_or_many(value).iter().any(|s| s.trim() == words))
    }

    /// The picker supplies lower-case text. Intersect the matches with the
    /// spellings still in use and read only the rows the menu displays.
    pub fn matching(&self, words: &str) -> Suggestions {
        let rows = if words.is_empty() {
            self.live.as_ref().clone()
        } else {
            self.columns.holding(words) & self.live.as_ref()
        };
        Suggestions {
            values: self.clone(),
            found: self.order.select(rows),
        }
    }
}

impl Suggestions {
    pub fn position(&self, words: &str) -> Option<usize> {
        self.found.row_of(*self.values.numbers.get(words)?)
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn words(&self, at: usize) -> &str {
        let number = self.found.get(at).expect("a visible suggestion");
        &self.values.rows[number as usize].words
    }
}
