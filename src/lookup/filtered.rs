//! A filtered search returns World notes. The same query can run in Lookup,
//! the World list or Add note. Use the same Place and mentions as the reader.

use super::{
    ChoiceList, ContentIndex,
    filters::{Op, Query},
};
use crate::{matching::Postings, world};
use splat::content::creature_filter::{Facet, Filter};

/// A body edit can change what a note mentions, but not the choices. Keep
/// these name indexes with the other World pickers across such edits.
#[derive(Clone, Default)]
pub(super) struct Options {
    places: ChoiceList<usize>,
    types: ChoiceList<usize>,
    notes: ChoiceList<usize>,
}

impl Options {
    fn words(index: &ContentIndex, at: usize) -> String {
        let entry = &index.items[at].entry;
        let mut words = entry.name.clone();
        for alias in world::aliases(entry)
            .into_iter()
            .chain([entry.path.as_str()])
        {
            words.push('\n');
            words.push_str(alias);
        }
        words
    }

    pub(super) fn put(&mut self, index: &ContentIndex, at: usize) {
        let words = Self::words(index, at);
        if index.items[at].entry.kind == "world" {
            self.places
                .put_by(at, words.clone(), None, index.choice_order(true));
        }
        self.notes
            .put_by(at, words, None, index.choice_order(false));
        let types = index.world_choices.get(&Facet::WorldType);
        if self.types.len() != types.map_or(0, Vec::len) {
            self.types = ChoiceList::new(
                types
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, (name, _))| (i, name.clone(), None)),
            );
        }
    }

    pub(super) fn follow(before: Option<&Self>, index: &ContentIndex, places: &[usize]) -> Self {
        let row = |&at: &usize| (at, Self::words(index, at), None);
        let keep = |before: Option<&ChoiceList<usize>>, rows: Vec<_>| match before {
            Some(list) => ChoiceList::follow(list, rows),
            None => ChoiceList::new(rows),
        };
        let types = index
            .world_choices
            .get(&Facet::WorldType)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, (name, _))| (i, name.clone(), None));
        Self {
            places: keep(before.map(|b| &b.places), places.iter().map(row).collect()),
            notes: keep(
                before.map(|b| &b.notes),
                index.world.iter().map(row).collect(),
            ),
            types: keep(before.map(|b| &b.types), types.collect()),
        }
    }
}

impl ContentIndex {
    pub fn filter_options(&self, op: Op) -> &ChoiceList<usize> {
        let lists = &self.world_lists.filter;
        match op {
            Op::In => &lists.places,
            Op::Type => &lists.types,
            Op::Mentions => &lists.notes,
        }
    }

    /// The key of a single choice. A file path distinguishes two notes with
    /// the same name. A sync conflict with one shared ID is still ambiguous.
    pub fn filter_target(&self, op: Op, value: &str) -> Option<usize> {
        if op == Op::Type {
            let name = world::type_label(&world::WorldType::from_words(value));
            return self
                .world_choices
                .get(&Facet::WorldType)?
                .binary_search_by(|(label, _)| label.cmp(&name))
                .ok();
        }
        let lower = value.trim().to_lowercase();
        let path = lower.strip_suffix(".md");
        let options = self.filter_options(op);
        let mut candidates = self
            .link_names
            .get(path.unwrap_or(&lower))?
            .iter()
            .copied()
            .filter(|at| options.place(at).is_some())
            .filter(|&at| path.is_none() || self.items[at].entry.path.to_lowercase() == lower);
        let at = candidates.next()?;
        (candidates.next().is_none() && self.files_with_id(self.items[at].entry.id).len() == 1)
            .then_some(at)
    }

    /// Restrict the search to the narrowest available list. The World text
    /// and fact indexes count positions in `world`, while the reader's
    /// relationships use item positions and may include session notes.
    pub(super) fn filtered_notes(&self, query: &Query, filter: &Filter) -> Vec<usize> {
        let mut kind = Filter::default();
        let mut scopes = Vec::new();
        for clause in &query.filters {
            if !clause.complete() {
                return Vec::new();
            }
            let Some(at) = self.filter_target(clause.op, &clause.value) else {
                return Vec::new();
            };
            if clause.op == Op::Type {
                let label = &self.world_choices[&Facet::WorldType][at].0;
                if kind.is_empty() {
                    kind.toggle(Facet::WorldType, label);
                } else if !kind.is_chosen(Facet::WorldType, label) {
                    return Vec::new();
                }
                continue;
            }
            let id = self.items[at].entry.id;
            let places = if clause.op == Op::In {
                self.contents(id, true).into_iter().collect()
            } else {
                self.mentions_of(id)
            };
            let mut docs: Vec<u32> = places
                .into_iter()
                .filter_map(|at| self.world.binary_search(&at).ok().map(|doc| doc as u32))
                .collect();
            if docs.is_empty() {
                return Vec::new();
            }
            docs.sort_unstable();
            scopes.push(docs);
        }
        let facts = [
            self.world_facts.filter_candidates(filter),
            self.world_facts.filter_candidates(&kind),
        ];
        let candidates = facts
            .into_iter()
            .chain(scopes.iter().map(|docs| Some(Postings::one(docs))));
        let search = query.text.trim().to_lowercase();
        let Some(docs) = Postings::narrowest(candidates, |limit| {
            self.world_words.containing([search.as_str()], limit)
        }) else {
            return Vec::new();
        };
        #[cfg(any(test, feature = "test-support"))]
        super::RANKED.with(|ranked| ranked.set(ranked.get() + docs.len()));
        docs.iter()
            .copied()
            .filter(|doc| scopes.iter().all(|scope| scope.binary_search(doc).is_ok()))
            .map(|doc| doc as usize)
            .filter(|&doc| kind.matches(&self.world_facets[doc]))
            .filter_map(|doc| self.matching_note(doc, &search, filter))
            .collect()
    }
}
