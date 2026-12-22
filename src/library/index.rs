//! The Library's lists and its search. A changed note changes only its own words here.
use super::{Loaded, Note, Owner, Scope, Section};
use crate::design::memo::{Revised, Revision};
use crate::matching::{Postings, Rank, SearchIndex, Typed};
use crate::state_context::StateContext;
use splat::content::creature_filter::{Choices, Facet, Facets, FactIndex, Filter, Query};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use uuid::Uuid;

/// A list: its scope, its section, and the kind of unreadable note that it is narrowed to.
pub type Place = (Scope, Section, Option<Section>);

pub(super) fn searched_path(path: &str) -> String {
    let lower = path.to_lowercase();
    lower.strip_suffix(".md").unwrap_or(&lower).to_owned()
}

fn number(at: usize) -> u32 {
    u32::try_from(at).expect("fewer than 2^32 notes")
}

fn texts(note: &Note, facets: Option<&Facets>, add: &mut dyn FnMut(&str)) {
    add(&note.name().to_lowercase());
    add(&searched_path(&note.path));
    for value in facets.into_iter().flat_map(Facets::texts) {
        add(&value.to_lowercase());
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageCount {
    pub chosen: usize,
    pub needed: usize,
    pub total: usize,
}

pub struct LibraryIndex {
    words: SearchIndex,
    bodies: Arc<crate::body_search::Bodies>,
    facts: FactIndex,
    facets: Vec<Option<Facets>>,
    sections: Vec<Section>,
    keys: Vec<Vec<(String, u64)>>,
    order: Vec<u32>,
    rank: Vec<u32>,
    lists: HashMap<Place, Arc<[u32]>>,
    abouts: HashMap<Uuid, usize>,
    packages: HashMap<Uuid, PackageCount>,
    choices: Mutex<HashMap<Scope, Arc<Choices>>>,
    revision: Revision,
}

/// The rows of a list or a search.
pub struct Found {
    notes: Arc<[u32]>,
    rows: HashMap<u32, usize>,
    excerpts: HashMap<usize, OnceLock<Option<String>>>,
    terms: Vec<String>,
    typo_from: usize,
    revision: Revision,
}

impl Found {
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn note(&self, row: usize) -> Option<usize> {
        self.notes.get(row).map(|&at| at as usize)
    }

    pub fn row_of(&self, note: usize) -> Option<usize> {
        self.rows.get(&number(note)).copied()
    }

    /// The first row that only a close name brought in.
    pub fn typo_from(&self) -> usize {
        self.typo_from
    }

    pub fn of(&self, index: &LibraryIndex) -> bool {
        self.revision == index.revision
    }

    /// The words of the body that the search found.
    pub fn excerpt(&self, at: usize, note: &Note) -> Option<&str> {
        self.excerpts
            .get(&at)?
            .get_or_init(|| {
                let entry = note.entry.as_ref()?;
                let reading = entry.reading().ok().flatten();
                let words =
                    crate::lookup::Item::entry_match_line(entry, reading.as_ref(), &self.terms)?;
                let hit = crate::matching::first_found(&words, &self.terms)?;
                Some(crate::matching::cut_around(&words, hit.start, 42))
            })
            .as_deref()
    }

    /// The fact that the search found, when the name does not hold the words.
    pub fn matched_fact(&self, loaded: &Loaded, at: usize) -> Option<(&'static str, String)> {
        let found = |text: &str| crate::matching::first_found(text, &self.terms).is_some();
        if self.terms.is_empty() || found(loaded.notes[at].name()) {
            return None;
        }
        let facts = loaded.index().facets[at].as_ref()?;
        Facet::ALL.into_iter().find_map(|facet| {
            let value = facts.values(facet).find(|value| found(value))?;
            Some((facet.label(), value.to_owned()))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn notes(&self) -> Vec<usize> {
        self.notes.iter().map(|&at| at as usize).collect()
    }
}

type BodyHits = HashMap<usize, Rank>;

/// The search of the note bodies, off the frame when there are many.
#[derive(Default)]
pub struct BodySearch {
    current: Option<(Revision, Arc<str>, mpsc::Receiver<BodyHits>)>,
    one_at_a_time: Arc<Mutex<()>>,
}

impl BodySearch {
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some((.., answer)) = &mut self.current {
            crate::state_context::wait_for_answer(answer);
        }
    }

    /// The rows for a search, or none while `keep` holds the rows until the bodies are read.
    pub fn find(
        &mut self,
        ctx: Option<&StateContext>,
        loaded: &Loaded,
        place: Place,
        query: &str,
        filter: &Filter,
        keep: bool,
    ) -> Option<Found> {
        let index = loaded.index();
        let many = index.order.len() > crate::body_search::INLINE_LIMIT || index.bodies.has_edits();
        let Some(ctx) = ctx.filter(|_| many && !query.is_empty()) else {
            self.current = None;
            return Some(index.find(loaded, place, query, filter));
        };
        let hits = self.poll(ctx, index, query);
        if hits.is_none() && keep {
            return None;
        }
        Some(index.find_with_text(loaded, place, query, filter, hits.unwrap_or_default()))
    }

    fn poll(&mut self, ctx: &StateContext, index: &LibraryIndex, query: &str) -> Option<BodyHits> {
        if let Some((revision, words, answer)) = &self.current
            && *revision == index.revision
            && words.as_ref() == query
        {
            let found = match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return None,
                answer => answer.unwrap_or_default(),
            };
            self.current = None;
            return Some(found);
        }
        let bodies = Arc::clone(&index.bodies);
        let words = Arc::<str>::from(query);
        // A search whose words were dropped before its turn does no work.
        let wanted = Arc::downgrade(&words);
        let turn = Arc::clone(&self.one_at_a_time);
        let answer = ctx.background(move || {
            let _turn = turn.lock().unwrap();
            wanted.upgrade().map_or_else(BodyHits::new, |words| {
                bodies.search(&Typed::new(&Query::parse(&words).words))
            })
        });
        self.current = Some((index.revision, words, answer));
        None
    }
}

impl LibraryIndex {
    pub(super) fn new(loaded: &Loaded) -> Self {
        let notes = &loaded.notes;
        let facets: Vec<_> = notes
            .iter()
            .map(|note| note.entry.as_ref().and_then(Facets::of))
            .collect();
        let bodies = notes
            .iter()
            .enumerate()
            .filter_map(|(at, note)| Some((at, note.owner.root(), note.entry.as_ref()?)));
        let facts = facets.iter().enumerate();
        let mut index = Self {
            words: SearchIndex::new(notes.len(), |at, add| {
                texts(&notes[at], facets[at].as_ref(), add);
            }),
            bodies: Arc::new(crate::body_search::Bodies::new(bodies)),
            facts: FactIndex::new(facts.filter_map(|(at, f)| Some((number(at), f.as_ref()?)))),
            facets,
            sections: notes.iter().map(Note::section).collect(),
            keys: notes
                .iter()
                .map(|note| super::natural_key(note.name()))
                .collect(),
            order: (0..notes.len()).map(number).collect(),
            rank: Vec::new(),
            lists: HashMap::new(),
            abouts: HashMap::new(),
            packages: HashMap::new(),
            choices: Mutex::default(),
            revision: Revised::new(()).revision(),
        };
        index.list(loaded);
        index
    }

    /// Follow a changed or added note. `moved`: it can be in other lists now, or at another row.
    pub(super) fn follow(&mut self, loaded: &Loaded, at: usize, moved: bool) {
        let note = &loaded.notes[at];
        if at == self.facets.len() {
            self.facets.push(None);
            self.sections.push(Section::All);
            self.keys.push(Vec::new());
            self.order.push(number(at));
        }
        let facets = note.entry.as_ref().and_then(Facets::of);
        self.words
            .replace(at, |add| texts(note, facets.as_ref(), add));
        Arc::make_mut(&mut self.bodies).change(at, note.entry.as_ref());
        self.facts
            .apply(number(at), self.facets[at].as_ref(), facets.as_ref());
        self.facets[at] = facets;
        self.choices = Mutex::default();
        if moved {
            self.sections[at] = note.section();
            self.keys[at] = super::natural_key(note.name());
            self.list(loaded);
        }
        self.revision = Revised::new(()).revision();
    }

    fn list(&mut self, loaded: &Loaded) {
        let keys = &self.keys;
        self.order
            .sort_by(|&a, &b| (&keys[a as usize], a).cmp(&(&keys[b as usize], b)));
        self.rank = vec![0; self.order.len()];
        let mut lists = HashMap::<Place, Vec<u32>>::new();
        self.abouts.clear();
        self.packages.clear();
        for (row, &number) in self.order.iter().enumerate() {
            let at = number as usize;
            self.rank[at] = u32::try_from(row).expect("as many rows as notes");
            let note = &loaded.notes[at];
            let own = match &note.owner {
                Owner::Builtin => Scope::Builtin,
                Owner::Package(module) => Scope::Package(module.id),
                Owner::Campaign(_) => Scope::Campaign,
            };
            let used = loaded.in_scope(at, Scope::Uses);
            if let Scope::Package(package) = own {
                if note.is_manifest() {
                    self.abouts.entry(package).or_insert(at);
                    continue;
                }
                if let Some(entry) = &note.entry {
                    let count = self.packages.entry(package).or_default();
                    if entry.kind != "reference" {
                        let chosen = loaded.chose(at);
                        count.total += 1;
                        count.chosen += usize::from(chosen);
                        count.needed += usize::from(used && !chosen);
                    }
                }
            }
            let section = self.sections[at];
            let kind = (section == Section::Unreadable).then(|| note.unreadable_kind());
            for scope in [Scope::All, own]
                .into_iter()
                .chain(used.then_some(Scope::Uses))
            {
                lists
                    .entry((scope, Section::All, None))
                    .or_default()
                    .push(number);
                lists
                    .entry((scope, section, None))
                    .or_default()
                    .push(number);
                if kind.is_some() {
                    lists
                        .entry((scope, section, kind))
                        .or_default()
                        .push(number);
                }
            }
        }
        self.lists = lists
            .into_iter()
            .map(|(place, notes)| (place, notes.into()))
            .collect();
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    fn place(&self, place: Place) -> Arc<[u32]> {
        self.lists.get(&place).cloned().unwrap_or_default()
    }

    pub fn count(&self, scope: Scope, section: Section, kind: Option<Section>) -> usize {
        self.lists
            .get(&(scope, section, kind))
            .map_or(0, |notes| notes.len())
    }

    pub fn choices(&self, scope: Scope) -> Arc<Choices> {
        let mut known = self.choices.lock().unwrap();
        let count = || {
            let notes = self.place((scope, Section::All, None));
            let facets = notes
                .iter()
                .filter_map(|&at| self.facets[at as usize].as_ref());
            Arc::new(splat::content::creature_filter::choices(facets))
        };
        Arc::clone(known.entry(scope).or_insert_with(count))
    }

    /// The manifest of a package.
    pub fn about(&self, package: Uuid) -> Option<usize> {
        self.abouts.get(&package).copied()
    }

    pub fn package_count(&self, package: Uuid) -> Option<PackageCount> {
        self.packages.get(&package).copied()
    }

    pub fn find(&self, loaded: &Loaded, place: Place, query: &str, filter: &Filter) -> Found {
        let words = Query::parse(query).words;
        let bodies = match words.is_empty() {
            true => BodyHits::new(),
            false => self.bodies.search(&Typed::new(&words)),
        };
        self.find_with_text(loaded, place, query, filter, bodies)
    }

    fn found(&self, notes: Arc<[u32]>, terms: Vec<String>, typo_from: usize) -> Found {
        Found {
            rows: notes
                .iter()
                .enumerate()
                .map(|(row, &at)| (at, row))
                .collect(),
            notes,
            excerpts: HashMap::new(),
            terms,
            typo_from,
            revision: self.revision,
        }
    }

    fn find_with_text(
        &self,
        loaded: &Loaded,
        (scope, section, kind): Place,
        query: &str,
        filter: &Filter,
        mut bodies: BodyHits,
    ) -> Found {
        let parsed = Query::parse(query);
        let typed = Typed::new(&parsed.words);
        let kind = kind.filter(|_| section == Section::Unreadable);
        let list = self.place((scope, section, kind));
        if parsed.words.is_empty() && !parsed.names_facts() && filter.is_empty() {
            let len = list.len();
            return self.found(list, Vec::new(), len);
        }
        let mut sources = vec![Postings::one(&list)];
        sources.extend(
            (!filter.is_empty())
                .then(|| self.facts.filter_candidates(filter))
                .flatten(),
        );
        sources.extend(self.facts.term_candidates(&parsed));
        let smallest = Postings::narrowest(sources.into_iter().map(Some), |limit| {
            let mut found = self.words.matching(&typed, true, limit)?;
            for &section in Section::GROUPS.iter().flat_map(|(_, sections)| *sections) {
                if section.label().to_lowercase().contains(&parsed.words) {
                    found.extend_from_slice(&self.place((Scope::All, section, None)));
                }
            }
            found.sort_unstable();
            found.dedup();
            (found.len() < limit).then_some(found)
        })
        .expect("the scope is a source");
        let kept = |at: usize| {
            let note = &loaded.notes[at];
            loaded.in_scope(at, scope)
                && (section == Section::All || self.sections[at] == section)
                && (filter.is_empty()
                    || self.facets[at].as_ref().is_some_and(|f| filter.matches(f)))
                && kind.is_none_or(|kind| note.unreadable_kind() == kind)
        };
        let origin = |at: usize| {
            let note = &loaded.notes[at];
            let campaign = matches!(note.owner, Owner::Campaign(_));
            crate::lookup::entry_origin(note.entry.as_ref(), campaign)
        };
        let mut found: Vec<_> = smallest
            .iter()
            .filter_map(|&number| {
                let at = number as usize;
                let facets = self.facets[at].as_ref();
                let rank = loaded.notes[at].search_rank(section, &parsed, &typed, facets)?;
                let rank = bodies.remove(&at).map_or(rank, |body| rank.min(body));
                kept(at).then(|| (rank, origin(at), self.rank[at], number))
            })
            .collect();
        bodies.retain(|&at, _| kept(at) && parsed.accepts_facts(self.facets[at].as_ref()));
        found.extend(
            bodies
                .iter()
                .map(|(&at, &rank)| (rank, origin(at), self.rank[at], number(at))),
        );
        if parsed.words.is_empty() {
            found.sort_unstable_by_key(|&(_, _, row, _)| row);
        } else {
            found.sort_unstable_by(|a, b| (a.0, &a.1, a.2).cmp(&(b.0, &b.1, b.2)));
        }
        let typo_from = found.iter().position(|(rank, ..)| rank.typo);
        let notes: Arc<[u32]> = found.into_iter().map(|(.., at)| at).collect();
        let terms = crate::matching::search_terms(&parsed.words, false);
        let typo_from = typo_from.unwrap_or(notes.len());
        Found {
            excerpts: bodies.into_keys().map(|at| (at, OnceLock::new())).collect(),
            ..self.found(notes, terms, typo_from)
        }
    }
}
