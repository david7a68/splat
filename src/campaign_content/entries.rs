//! Campaign package entries. A catalogue owns one name order. The visible list,
//! its counts, keyboard actions and bulk changes use the same positions.
use super::{Catalogue, Closure, Counts, Section};
use splat_content::matching::{Labels, Shown, shelf::RoaringBitmap};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Default)]
struct Order {
    ids: Vec<Uuid>,
    positions: HashMap<Uuid, u32>,
}

#[derive(Clone, Default)]
pub struct EntryIds {
    order: Arc<Order>,
    shown: Shown,
}

impl EntryIds {
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn get(&self, row: usize) -> Option<&Uuid> {
        self.order.ids.get(self.shown.at(row)?)
    }

    pub fn last(&self) -> Option<&Uuid> {
        self.get(self.len().checked_sub(1)?)
    }

    pub fn position(&self, id: &Uuid) -> Option<usize> {
        self.shown.row_of(*self.order.positions.get(id)? as usize)
    }

    pub fn contains(&self, id: &Uuid) -> bool {
        self.position(id).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Uuid> {
        self.shown.places().map(|at| &self.order.ids[at])
    }
}

impl std::ops::Index<usize> for EntryIds {
    type Output = Uuid;

    fn index(&self, row: usize) -> &Uuid {
        self.get(row).expect("a package entry row")
    }
}

#[derive(Default)]
pub struct Found {
    pub ids: EntryIds,
    /// The kinds among the entries that match the search.
    pub kinds: Vec<(Section, usize)>,
    /// How many of the entries the DM chose.
    pub chosen: usize,
}

type ListKey = (Option<Uuid>, String, Section);

#[derive(Default)]
pub(super) struct EntryIndex {
    order: Arc<Order>,
    names: Labels,
    packages: HashMap<Uuid, RoaringBitmap>,
    kinds: HashMap<Section, RoaringBitmap>,
    direct: RoaringBitmap,
    required: RoaringBitmap,
    listed: Option<(ListKey, Arc<Found>)>,
}

impl EntryIndex {
    pub fn new(catalogue: &Catalogue) -> Self {
        let mut names: Vec<_> = catalogue
            .entries
            .iter()
            .map(|(&id, item)| (item.entry.name.to_lowercase(), id))
            .collect();
        names.sort_unstable();
        let mut order = Order::default();
        let mut kinds = HashMap::<_, RoaringBitmap>::new();
        for (at, (_, id)) in names.iter().enumerate() {
            let at = u32::try_from(at).expect("fewer than 2^32 entries");
            order.ids.push(*id);
            order.positions.insert(*id, at);
            let kind = Section::for_entry(&catalogue.entries[id].entry);
            kinds.entry(kind).or_default().insert(at);
        }
        let modules = catalogue.modules.iter().filter(|module| !module.private);
        let packages = modules
            .map(|module| {
                let ids = module
                    .entries
                    .iter()
                    .filter(|id| catalogue.selectable(**id));
                (module.id, ids.map(|id| order.positions[id]).collect())
            })
            .collect();
        Self {
            order: Arc::new(order),
            names: Labels::new(names.into_iter().map(|(name, _)| vec![name])),
            packages,
            kinds,
            ..Default::default()
        }
    }

    /// The file was read again or a whole package changed.
    pub fn reset(&mut self, closure: &Closure) -> HashMap<Uuid, Counts> {
        self.listed = None;
        let at = |id: &Uuid| self.order.positions[id];
        self.direct = closure.direct.iter().map(at).collect();
        self.required = closure.required.keys().map(at).collect();
        self.packages
            .iter()
            .map(|(&id, entries)| {
                let total = entries.len() as usize;
                let required = entries.intersection_len(&self.required) as usize;
                // Closure counts an entry as required only when it is not a direct choice.
                let ticked = required + entries.intersection_len(&self.direct) as usize;
                let counts = Counts {
                    total,
                    required,
                    ticked,
                };
                (id, counts)
            })
            .collect()
    }

    pub fn tick(&mut self, id: Uuid, direct: bool, required: bool) {
        self.listed = None;
        let at = self.order.positions[&id];
        for (set, on) in [(&mut self.direct, direct), (&mut self.required, required)] {
            if on {
                set.insert(at);
            } else {
                set.remove(at);
            }
        }
    }

    pub fn found(&mut self, module: Option<Uuid>, search: &str, kind: Section) -> Arc<Found> {
        let key = (module, search.to_lowercase(), kind);
        if let Some((_, found)) = self.listed.as_ref().filter(|(last, _)| *last == key) {
            return found.clone();
        }
        let empty = RoaringBitmap::new();
        let package = match module {
            None => &self.required,
            Some(id) => self.packages.get(&id).unwrap_or(&empty),
        };
        let mut matches = if key.1.is_empty() {
            package.clone()
        } else {
            self.names.holding(&key.1) & package
        };
        let of = |kind| self.kinds.get(&kind).unwrap_or(&empty);
        let groups = Section::GROUPS.iter().flat_map(|(_, sections)| *sections);
        let kinds = groups
            .filter_map(|&section| {
                let count = matches.intersection_len(of(section)) as usize;
                (count > 0 || (section == kind && kind != Section::All)).then_some((section, count))
            })
            .collect();
        if kind != Section::All {
            matches &= of(kind);
        }
        let chosen = matches.intersection_len(&self.direct) as usize;
        let ids = EntryIds {
            order: Arc::clone(&self.order),
            shown: matches.into(),
        };
        let found = Arc::new(Found { ids, kinds, chosen });
        self.listed = Some((key, Arc::clone(&found)));
        found
    }
}
