//! What the chosen entries need, kept current through one choice at a time.
use super::{Catalogue, Closure, Edges};
use petgraph::{algo::kosaraju_scc, graphmap::DiGraphMap};
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

pub(super) fn cycles(graph: &DiGraphMap<Uuid, ()>) -> impl Iterator<Item = Vec<Uuid>> + '_ {
    kosaraju_scc(graph)
        .into_iter()
        .filter(|group| group.len() > 1 || graph.contains_edge(group[0], group[0]))
}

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
        let mut edges = DiGraphMap::new();
        let mut rules = DiGraphMap::new();
        for (&id, entry) in &catalogue.entries {
            let outgoing = catalogue.edges(id);
            if entry.entry.kind == "rule_group" {
                rules.extend(outgoing.groups(catalogue).map(|target| (id, target)));
            }
            edges.extend(outgoing.targets.iter().map(|&target| (id, target)));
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
        index.invalid = cycles(&rules).flatten().collect();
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
                    reasons.extend(users.iter().map(|user| {
                        #[cfg(any(test, feature = "test-support"))]
                        splat::content::work::entry_work(splat::content::work::EntryWork::User);
                        catalogue.entries[user].entry.name.clone()
                    }));
                    closure.required.insert(id, reasons);
                }
                (id, direct, required)
            })
            .collect()
    }
}
