//! The first letters of a link often match almost every note's prose.
//! When titles and aliases already fill the picker, nothing in those
//! bodies can displace them. Keep prefixes ordered when a file changes.
use super::{Item, Origin, Role, world};
use imbl::{HashMap, OrdSet};
use std::sync::Arc;
use uuid::Uuid;

type NameOrder = (Vec<(String, u64)>, String, Uuid);

impl Item {
    pub(super) fn name_order(&self) -> NameOrder {
        (
            crate::library::natural_key(&self.lower),
            self.lower.clone(),
            self.entry.id,
        )
    }
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Name {
    partial: bool,
    origin: Origin,
    order: Arc<NameOrder>,
    at: usize,
}

#[derive(Default, Clone)]
pub(super) struct ShortNames(HashMap<String, OrdSet<Name>>);

impl ShortNames {
    pub(super) fn best(&self, query: &str, count: usize) -> Option<Vec<usize>> {
        let names = self.0.get(query)?;
        (names.len() >= count).then(|| names.iter().take(count).map(|row| row.at).collect())
    }

    pub(super) fn add(&mut self, at: usize, item: &Item) {
        self.change(at, item, true);
    }

    pub(super) fn remove(&mut self, at: usize, item: &Item) {
        self.change(at, item, false);
    }

    fn change(&mut self, at: usize, item: &Item, add: bool) {
        if item.is_heading() || (!item.searched() && item.note_role() != Some(Role::Session)) {
            return;
        }
        let mut prefixes = std::collections::BTreeSet::new();
        let mut collect = |name: &str| {
            for end in 1..=3 {
                if let Some(prefix) = name.get(..end)
                    && prefix.chars().all(char::is_alphanumeric)
                {
                    prefixes.insert(prefix.to_owned());
                }
            }
        };
        collect(&item.lower);
        if item.in_world() {
            for alias in world::aliases(&item.entry) {
                collect(&alias.to_lowercase());
            }
        }
        let order = Arc::new(item.name_order());
        for prefix in prefixes {
            let name = Name {
                partial: !matches!(item.name_match(&prefix), Some((0, _))),
                origin: item.origin(),
                order: order.clone(),
                at,
            };
            if add {
                self.0.entry(prefix).or_default().insert(name);
            } else if let Some(rows) = self.0.get_mut(&prefix) {
                rows.remove(&name);
                if rows.is_empty() {
                    self.0.remove(&prefix);
                }
            }
        }
    }
}
