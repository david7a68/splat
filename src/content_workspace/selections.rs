//! A checkpoint shares the ordered choices and only the edits made since the
//! last bulk operation. Restoring a tick cancels every removal of that id.
use super::{Catalogue, EntryRef, PackageSelection, Selection};
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

#[derive(Clone)]
pub struct WorkingChoices {
    base: Arc<Vec<PackageSelection>>,
    positions: Arc<HashMap<(Uuid, Uuid), Vec<usize>>>,
    edits: Vec<(Uuid, Changes)>,
}

#[derive(Default, Clone)]
struct Changes {
    name: String,
    removed: imbl::HashSet<usize>,
    added: imbl::HashMap<Uuid, usize>,
    next: usize,
}

impl WorkingChoices {
    pub fn new(choices: Vec<PackageSelection>, catalogue: &Catalogue) -> Self {
        let mut positions = HashMap::<_, Vec<_>>::new();
        for choice in &choices {
            if let Selection::Selected { entries } = &choice.selection
                && let Ok(module) = catalogue.resolve_ref(&choice.package)
            {
                for (at, reference) in entries.iter().enumerate() {
                    if let Ok(id) = catalogue.resolve_ref(reference) {
                        positions.entry((module, id)).or_default().push(at);
                    }
                }
            }
        }
        Self {
            base: Arc::new(choices),
            positions: Arc::new(positions),
            edits: Vec::new(),
        }
    }

    pub fn base(&self) -> &Arc<Vec<PackageSelection>> {
        &self.base
    }

    pub fn edited(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn chosen(&self, module: Uuid) -> Option<&PackageSelection> {
        let choice = self.base.iter().find(|s| s.package.id == Some(module))?;
        if let Selection::Selected { entries } = &choice.selection
            && self.edits.iter().any(|(id, edits)| {
                *id == module && edits.removed.len() == entries.len() && edits.added.is_empty()
            })
        {
            return None;
        }
        Some(choice)
    }

    pub fn enabled(&self, module: Uuid) -> bool {
        self.chosen(module).is_some()
            || self
                .edits
                .iter()
                .any(|(id, e)| *id == module && !e.added.is_empty())
    }

    pub fn tick(&mut self, module: Uuid, name: &str, id: Uuid, checked: bool) {
        let at = self
            .edits
            .iter()
            .position(|(owner, _)| *owner == module)
            .unwrap_or_else(|| {
                self.edits.push((
                    module,
                    Changes {
                        name: name.to_owned(),
                        ..Default::default()
                    },
                ));
                self.edits.len() - 1
            });
        let edits = &mut self.edits[at].1;
        if let Some(positions) = self.positions.get(&(module, id)) {
            for &position in positions {
                if checked {
                    edits.removed.remove(&position);
                } else {
                    edits.removed.insert(position);
                }
            }
        } else if checked {
            edits.added.insert(id, edits.next);
            edits.next += 1;
        } else {
            edits.added.remove(&id);
        }
        if edits.removed.is_empty() && edits.added.is_empty() {
            self.edits.remove(at);
        }
    }

    pub fn ordered(&self) -> Vec<PackageSelection> {
        let mut choices = self.base.as_ref().clone();
        for (module, edits) in &self.edits {
            let index = choices
                .iter()
                .position(|s| s.package.id == Some(*module))
                .unwrap_or_else(|| {
                    choices.push(PackageSelection {
                        name: Some(edits.name.clone()),
                        package: EntryRef::id(*module),
                        selection: Selection::Selected {
                            entries: Vec::new(),
                        },
                    });
                    choices.len() - 1
                });
            if let Selection::Selected { entries } = &mut choices[index].selection {
                let mut at = 0;
                entries.retain(|_| {
                    let keep = !edits.removed.contains(&at);
                    at += 1;
                    keep
                });
                let mut additions: Vec<_> = edits.added.iter().collect();
                additions.sort_unstable_by_key(|(_, at)| **at);
                entries.extend(additions.into_iter().map(|(id, _)| EntryRef::id(*id)));
                if entries.is_empty() {
                    choices.remove(index);
                }
            }
        }
        choices
    }
}

use super::{Closure, Edges};
use std::collections::{BTreeSet, HashSet};

/// Kosaraju's two traversals, with explicit stacks for long dependency chains.
/// Singletons need no storage unless they refer to themselves.
pub(super) fn cycles(edges: &HashMap<Uuid, Vec<Uuid>>) -> Vec<Vec<Uuid>> {
    let mut reverse = HashMap::<_, Vec<_>>::new();
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    for &root in edges.keys() {
        let mut stack = vec![(root, false)];
        while let Some((id, finish)) = stack.pop() {
            if finish {
                order.push(id);
            } else if seen.insert(id) {
                stack.push((id, true));
                for &target in edges.get(&id).into_iter().flatten() {
                    reverse.entry(target).or_default().push(id);
                    stack.push((target, false));
                }
            }
        }
    }
    let mut groups = Vec::new();
    for root in order.into_iter().rev() {
        if !seen.remove(&root) {
            continue;
        }
        let mut group = vec![root];
        let mut at = 0;
        while at < group.len() {
            for &id in reverse.get(&group[at]).into_iter().flatten() {
                if seen.remove(&id) {
                    group.push(id);
                }
            }
            at += 1;
        }
        if group.len() > 1
            || edges
                .get(&root)
                .is_some_and(|targets| targets.contains(&root))
        {
            groups.push(group);
        }
    }
    groups
}

/// A cycle lives as one unit while a direct choice or an outside edge supports it.
/// Internal edges are reasons, but cannot keep the unit alive.
#[derive(Default)]
pub struct Dependencies {
    edges: HashMap<Uuid, Edges>,
    unit: HashMap<Uuid, Uuid>,
    groups: HashMap<Uuid, Vec<Uuid>>,
    support: HashMap<Uuid, usize>,
    invalid: HashSet<Uuid>,
    live_cycles: usize,
}

impl Dependencies {
    pub fn new(catalogue: &Catalogue) -> Self {
        let mut index = Self::default();
        let mut edges = HashMap::new();
        let mut rules = HashMap::new();
        for (&id, entry) in &catalogue.entries {
            let outgoing = catalogue.edges(id);
            if entry.entry.kind == "rule_group" {
                rules.insert(id, outgoing.groups(catalogue));
            }
            if !outgoing.targets.is_empty() {
                edges.insert(id, outgoing.targets.iter().copied().collect());
            }
            if !outgoing.targets.is_empty() || !outgoing.faults.is_empty() {
                index.edges.insert(id, outgoing);
            }
        }
        for group in cycles(&edges) {
            let unit = group[0];
            index
                .unit
                .extend(group.iter().map(|&member| (member, unit)));
            index.groups.insert(unit, group);
        }
        index.invalid = cycles(&rules).into_iter().flatten().collect();
        index
    }

    fn unit(&self, id: Uuid) -> Uuid {
        self.unit.get(&id).copied().unwrap_or(id)
    }

    pub fn reset(&mut self, closure: &Closure, catalogue: &Catalogue) {
        self.support.clear();
        for id in closure.direct.iter().chain(closure.broken.keys()) {
            *self.support.entry(self.unit(*id)).or_default() += 1;
        }
        for (&id, users) in &closure.users {
            let unit = self.unit(id);
            let outside = users
                .iter()
                .filter(|user| self.unit(**user) != unit)
                .count();
            *self.support.entry(unit).or_default() += outside;
        }
        self.live_cycles = self
            .invalid
            .iter()
            .filter(|id| {
                catalogue.entries[id].private
                    || closure.direct.contains(id)
                    || closure.required.contains_key(id)
            })
            .count();
    }

    /// Return the changed entries with their previous direct and required states.
    pub fn tick(
        &mut self,
        catalogue: &Catalogue,
        closure: &mut Closure,
        root: Uuid,
        checked: bool,
    ) -> Vec<(Uuid, bool, bool)> {
        let mut affected = BTreeSet::from([root]);
        let mut pending = vec![self.unit(root)];
        let mut faults_changed = false;
        while let Some(unit) = pending.pop() {
            let support = self.support.entry(unit).or_default();
            if checked {
                *support += 1;
                if *support != 1 {
                    continue;
                }
            } else {
                *support -= 1;
                if *support != 0 {
                    continue;
                }
            }
            for &id in self
                .groups
                .get(&unit)
                .map_or(std::slice::from_ref(&unit), Vec::as_slice)
            {
                if self.invalid.contains(&id) {
                    if checked {
                        self.live_cycles += 1;
                    } else {
                        self.live_cycles -= 1;
                    }
                    faults_changed = true;
                }
                let Some(edges) = self.edges.get(&id) else {
                    continue;
                };
                if !edges.faults.is_empty() {
                    faults_changed = true;
                    if checked {
                        closure.faults.insert(id, edges.faults.clone());
                    } else {
                        closure.faults.remove(&id);
                    }
                }
                for &dep in &edges.targets {
                    affected.insert(dep);
                    let users = closure.users.entry(dep).or_default();
                    if checked {
                        users.insert(id);
                    } else {
                        users.remove(&id);
                        if users.is_empty() && !closure.broken.contains_key(&dep) {
                            closure.users.remove(&dep);
                        }
                    }
                    let target = self.unit(dep);
                    if target != unit {
                        pending.push(target);
                    }
                }
            }
        }
        if faults_changed {
            catalogue.describe_faults(closure, self.live_cycles != 0);
        }
        affected
            .into_iter()
            .map(|id| {
                let direct = closure.direct.contains(&id);
                let required = closure.required.remove(&id).is_some();
                if id == root {
                    if checked {
                        closure.direct.insert(id);
                    } else {
                        closure.direct.remove(&id);
                    }
                }
                if !closure.direct.contains(&id)
                    && let Some(users) = closure.users.get(&id)
                {
                    let mut reasons = closure.broken.get(&id).cloned().unwrap_or_default();
                    reasons.extend(
                        users
                            .iter()
                            .map(|user| catalogue.entries[user].entry.name.clone()),
                    );
                    closure.required.insert(id, reasons);
                }
                (id, direct, required)
            })
            .collect()
    }
}
