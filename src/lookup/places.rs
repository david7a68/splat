//! A filter keeps only direct links whose two ends are shown. Every other
//! place becomes a root. Siblings always use the same order as a flat search.
use super::number;
use crate::matching::order::{Order, Ordered};
use crate::matching::shelf::RoaringBitmap;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

/// The same links serve every search until the next change to link targets.
/// Keep loops for warnings, but do not follow their edges in either tree.
#[derive(Default)]
pub(super) struct Parents {
    all: HashMap<usize, usize>,
    /// Direct children in display order, including links in loops.
    inside: HashMap<Uuid, Vec<usize>>,
    scopes: Mutex<Vec<(Uuid, bool, RoaringBitmap)>>,
    loops: HashSet<usize>,
    holders: RoaringBitmap,
    links: Option<Links>,
}

impl Parents {
    pub fn new(all: HashMap<usize, usize>, inside: HashMap<Uuid, Vec<usize>>) -> Self {
        // Each note has at most one parent. Walk each edge once. A repeated
        // note starts a loop only if it belongs to this walk.
        let mut seen = HashSet::new();
        let mut loops = HashSet::new();
        let mut path = Vec::new();
        for &start in all.keys() {
            path.clear();
            let mut at = start;
            while let Some(&parent) = all.get(&at) {
                if !seen.insert(at) {
                    if let Some(first) = path.iter().position(|&p| p == at) {
                        loops.extend(&path[first..]);
                    }
                    break;
                }
                path.push(at);
                at = parent;
            }
        }
        let mut children = BTreeMap::<_, RoaringBitmap>::new();
        for (&at, &parent) in &all {
            if !loops.contains(&at) {
                children
                    .entry(number(parent))
                    .or_default()
                    .insert(number(at));
            }
        }
        let holders = children.keys().copied().collect();
        let mut links: Vec<_> = children.into_iter().collect();
        Self {
            all,
            inside,
            scopes: Mutex::default(),
            loops,
            holders,
            links: (!links.is_empty()).then(|| Links::new(&mut links)),
        }
    }

    pub fn of(&self, at: usize) -> Option<usize> {
        self.all.get(&at).copied()
    }

    pub fn inside(&self, id: Uuid) -> &[usize] {
        self.inside.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Within and the in: filter share the same members while the links
    /// stay the same. Keep a few recent choices for switching lists and
    /// combining filters. Keeping every subtree could cost quadratic space.
    pub fn contents(
        &self,
        place: Uuid,
        nested: bool,
        id_of: impl Fn(usize) -> Uuid,
    ) -> RoaringBitmap {
        let mut scopes = self.scopes.lock().expect("the recent places");
        if let Some(i) = scopes
            .iter()
            .position(|&(id, deep, _)| (id, deep) == (place, nested))
        {
            scopes[..=i].rotate_right(1);
            return scopes[0].2.clone();
        }

        let mut found = RoaringBitmap::new();
        let mut stack = vec![place];
        while let Some(id) = stack.pop() {
            for &at in self.inside(id) {
                #[cfg(any(test, feature = "test-support"))]
                crate::content::work::entry_work(crate::content::work::EntryWork::Scope);
                let child = id_of(at);
                if child != place && found.insert(number(at)) && nested {
                    stack.push(child);
                }
            }
        }
        scopes.insert(0, (place, nested, found.clone()));
        scopes.truncate(8);
        found
    }

    pub fn in_loop(&self, at: usize) -> bool {
        self.loops.contains(&at)
    }

    fn tree_parent(&self, at: usize) -> Option<usize> {
        self.of(at).filter(|_| !self.in_loop(at))
    }

    /// A full read visits each location once, however deep its branch.
    pub fn location_tree(&self, locations: &[usize]) -> Vec<(usize, usize)> {
        let present: HashSet<usize> = locations.iter().copied().collect();
        let mut children = BTreeMap::<Option<usize>, Vec<usize>>::new();
        for &at in locations {
            let parent = self.tree_parent(at).filter(|p| present.contains(p));
            children.entry(parent).or_default().push(at);
        }
        let mut rows = Vec::with_capacity(locations.len());
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            if let Some(at) = parent {
                rows.push((at, depth - 1));
            }
            if let Some(group) = children.remove(&parent) {
                stack.extend(group.into_iter().rev().map(|at| (Some(at), depth + 1)));
            }
        }
        rows
    }

    fn children(&self, of: &RoaringBitmap) -> RoaringBitmap {
        let Some(links) = &self.links else {
            return RoaringBitmap::new();
        };
        let parents = of & &self.holders;
        links.children_of(&parents, parents.len())
    }

    fn under(&self, at: u32) -> &RoaringBitmap {
        let mut links = self.links.as_ref().expect("a parent");
        while let Some([left, right]) = links.halves.as_deref() {
            links = if at <= left.last { left } else { right };
        }
        debug_assert_eq!(links.first, at);
        &links.children
    }
}

/// Consecutive groups of parents. When a whole group matches, take all its
/// children together. Split only a group that is partly present.
struct Links {
    first: u32,
    last: u32,
    count: u64,
    children: RoaringBitmap,
    halves: Option<Box<[Self; 2]>>,
}

impl Links {
    fn new(links: &mut [(u32, RoaringBitmap)]) -> Self {
        let first = links[0].0;
        let last = links[links.len() - 1].0;
        let count = links.len() as u64;
        let (children, halves) = if links.len() == 1 {
            (std::mem::take(&mut links[0].1), None)
        } else {
            let (left, right) = links.split_at_mut(links.len() / 2);
            let halves = Box::new([Self::new(left), Self::new(right)]);
            (&halves[0].children | &halves[1].children, Some(halves))
        };
        Self {
            first,
            last,
            count,
            children,
            halves,
        }
    }

    fn children_of(&self, parents: &RoaringBitmap, count: u64) -> RoaringBitmap {
        if count == 0 {
            return RoaringBitmap::new();
        }
        if count == self.count {
            return self.children.clone();
        }
        let [left, right] = self.halves.as_deref().expect("part of a group");
        let n = parents.range_cardinality(left.first..=left.last);
        left.children_of(parents, n) | right.children_of(parents, count - n)
    }
}

pub(super) struct Tree {
    parents: Arc<Parents>,
    found: RoaringBitmap,
    /// A reminder and its parent can be in different groups. Keep all
    /// matching parents for the order, but count only this group's rows.
    visible: Option<RoaringBitmap>,
    order: Order,
    roots: Siblings,
}

/// A range of siblings and the number of rows under them, including their
/// own rows. A requested row can split a range in two or open the children
/// of one parent. Later requests reuse that part of the search.
struct Siblings {
    names: Ordered,
    rows: usize,
    shown: usize,
    parts: OnceLock<Vec<Self>>,
}

impl Siblings {
    fn new(names: Ordered, rows: usize, shown: usize) -> Self {
        Self {
            names,
            rows,
            shown,
            parts: OnceLock::new(),
        }
    }

    fn split(&self, tree: &Tree) -> (&Self, &Self) {
        let parts = self.parts.get_or_init(|| {
            let [left, right] = self.names.halves();
            let n = tree.before(
                left.members(),
                right.members(),
                self.rows,
                RoaringBitmap::len,
            );
            let shown = if self.shown == self.rows {
                n
            } else {
                tree.before(left.members(), right.members(), self.shown, |m| {
                    m.intersection_len(tree.visible())
                })
            };
            vec![
                tree.group(left, n, shown),
                tree.group(right, self.rows - n, self.shown - shown),
            ]
        });
        (&parts[0], &parts[1])
    }

    fn under(&self, tree: &Tree, children: &RoaringBitmap, rows: usize, shown: usize) -> &Self {
        &self.parts.get_or_init(|| {
            let names = tree.order.select(children & &tree.found);
            vec![tree.group(names, rows, shown)]
        })[0]
    }
}

impl Drop for Siblings {
    fn drop(&mut self) {
        // A place can be as deep as the campaign. Release the opened
        // branches iteratively, just as we read them.
        if let Some(mut stack) = self.parts.take() {
            while let Some(mut group) = stack.pop() {
                if let Some(parts) = group.parts.take() {
                    stack.extend(parts);
                }
            }
        }
    }
}

/// These three operations must visit rows in exactly the same order.
enum Find<'a> {
    Row(usize),
    Path(Vec<u32>),
    First(&'a RoaringBitmap, usize),
}

impl Tree {
    /// With no surviving link the ordinary flat order suffices.
    pub fn select(parents: &Arc<Parents>, order: &Order, found: &RoaringBitmap) -> Option<Self> {
        let children = parents.children(found);
        if children.is_disjoint(found) {
            return None;
        }
        let count = found.len() as usize;
        let roots = Siblings::new(order.select(found - children), count, count);
        Some(Self {
            parents: parents.clone(),
            found: found.clone(),
            visible: None,
            order: order.clone(),
            roots,
        })
    }

    /// The same order, restricted to one part of a split list.
    pub fn only(&self, visible: RoaringBitmap) -> Self {
        Self {
            parents: self.parents.clone(),
            found: self.found.clone(),
            order: self.order.clone(),
            roots: Siblings::new(
                self.roots.names.clone(),
                self.roots.rows,
                visible.len() as usize,
            ),
            visible: (visible.len() != self.found.len()).then_some(visible),
        }
    }

    fn visible(&self) -> &RoaringBitmap {
        self.visible.as_ref().unwrap_or(&self.found)
    }

    fn group(&self, names: Ordered, rows: usize, shown: usize) -> Siblings {
        // A range of leaves has no hidden parents left to follow.
        if names.len() == rows && shown != rows {
            let visible = self.order.select(names.members() & self.visible());
            Siblings::new(visible, shown, shown)
        } else {
            Siblings::new(names, rows, shown)
        }
    }

    pub fn same_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.parents, &other.parents)
            && self.found == other.found
            && self.visible == other.visible
            && self.roots.names.same_rows(&other.roots.names)
    }

    pub fn all(&self) -> Vec<(usize, usize)> {
        let places: Vec<_> = self
            .order
            .select(self.found.clone())
            .all_positions()
            .collect();
        let mut rows = self.parents.location_tree(&places);
        if let Some(visible) = &self.visible {
            rows.retain(|&(at, _)| visible.contains(number(at)));
        }
        rows
    }

    pub fn len(&self) -> usize {
        self.roots.shown
    }

    fn children(&self, of: &RoaringBitmap) -> RoaringBitmap {
        self.parents.children(of) & &self.found
    }

    /// How many of the wanted rows come from the first half? Stop when
    /// either half ends. Otherwise a chain with a leaf at each fork would
    /// count the full length of the chain again at every fork.
    fn before(
        &self,
        left: &RoaringBitmap,
        right: &RoaringBitmap,
        total: usize,
        count: impl Fn(&RoaringBitmap) -> u64,
    ) -> usize {
        let mut first = count(left) as usize;
        let mut last = count(right) as usize;
        if first + last == total {
            return first;
        }
        let (mut left, mut right) = (self.children(left), self.children(right));
        while !left.is_empty() && !right.is_empty() {
            first += count(&left) as usize;
            last += count(&right) as usize;
            left = self.children(&left);
            right = self.children(&right);
        }
        if left.is_empty() { first } else { total - last }
    }

    pub fn get(&self, row: usize) -> Option<(usize, usize)> {
        if row >= self.len() {
            return None;
        }
        let (_, at, depth) = self.find(Find::Row(row))?;
        Some((at, depth))
    }

    pub fn row_of(&self, at: usize) -> Option<usize> {
        if !self.visible().contains(number(at)) {
            return None;
        }
        let mut path = vec![number(at)];
        let mut next = at;
        while let Some(parent) = self.parents.tree_parent(next) {
            if !self.found.contains(number(parent)) {
                break;
            }
            path.push(number(parent));
            next = parent;
        }
        Some(self.find(Find::Path(path))?.0)
    }

    pub fn first_in(&self, of: &RoaringBitmap) -> Option<usize> {
        let choices = self.visible.as_ref().map(|visible| visible & of);
        let count = choices
            .as_ref()
            .map_or_else(|| self.found.intersection_len(of), RoaringBitmap::len)
            as usize;
        let of = choices.as_ref().unwrap_or(of);
        if count == 0 {
            return None;
        }
        if count == self.len() {
            return Some(0);
        }
        Some(self.find(Find::First(of, count))?.0)
    }

    /// Skip whole subtrees together. Once we reach a single parent its
    /// children occupy all the remaining rows. A chain uses no recursion.
    fn find(&self, mut target: Find<'_>) -> Option<(usize, usize, usize)> {
        let (mut start, mut depth) = (0, 0);
        let mut group = &self.roots;
        loop {
            let names = &group.names;
            if names.len() == group.rows {
                let offset = match &target {
                    Find::Row(row) => row - start,
                    Find::Path(path) => names.row_of(*path.last()?)?,
                    Find::First(of, _) => names.first_in(of)?,
                };
                return Some((start + offset, names.get(offset)? as usize, depth));
            }
            if names.len() > 1 {
                let (left, right) = group.split(self);
                let before = match &mut target {
                    Find::Row(row) => *row < start + left.shown,
                    Find::Path(path) => left.names.members().contains(*path.last()?),
                    Find::First(of, count) => {
                        let n =
                            self.before(left.names.members(), right.names.members(), *count, |m| {
                                m.intersection_len(of)
                            });
                        if n > 0 {
                            *count = n;
                        }
                        n > 0
                    }
                };
                group = if before {
                    left
                } else {
                    start += left.shown;
                    right
                };
                continue;
            }
            // Siblings under a single parent follow its row. A single
            // child needs no new bitmap, range or order of its own.
            let mut at = names.members().min()?;
            let end = start + group.shown;
            let mut remaining = group.rows;
            loop {
                let visible = self.visible.as_ref().is_none_or(|set| set.contains(at));
                let here = match &mut target {
                    Find::Row(row) => visible && *row == start,
                    Find::Path(path) => {
                        path.pop()?;
                        path.is_empty()
                    }
                    Find::First(of, _) => of.contains(at),
                };
                if here {
                    #[cfg(any(test, feature = "test-support"))]
                    crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
                    return Some((start, at as usize, depth));
                }
                start += usize::from(visible);
                depth += 1;
                remaining -= 1;
                let below = self.parents.under(at);
                if below.len() > 1 {
                    group = group.under(self, below, remaining, end - start);
                    break;
                }
                at = below.min()?;
            }
        }
    }
}
