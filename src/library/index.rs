//! The Library's notes as its list reads them, made once for a load (`Loaded::index`) and kept with
//! the notes after
use super::{Loaded, Note, Scope, Section};
use crate::matching::Postings;
use crate::matching::{SearchIndex, Typed};
use splat::content::creature_filter::{Choices, Counts, Facets, FactIndex, Filter, Query};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static PLACES_LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static NOTES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FACTS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static CHOICES_SORTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn read(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NOTES_READ.with(|read| read.set(read.get() + count));
    let _ = count;
}

fn note(loaded: &Loaded, at: u32) -> &Note {
    read(1);
    &loaded.notes[at as usize]
}

pub(super) fn searched_path(path: &str) -> String {
    let lower = path.to_lowercase();
    match lower.strip_suffix(".md") {
        Some(stem) => stem.to_owned(),
        None => lower,
    }
}

fn every_section() -> impl Iterator<Item = Section> {
    Section::GROUPS
        .iter()
        .flat_map(|(_, sections)| sections.iter().copied())
}

struct ScopeNotes {
    notes: Arc<[u32]>,
    by_section: HashMap<Section, Arc<[u32]>>,
    by_unread_kind: HashMap<Section, Arc<[u32]>>,
    counts: Vec<(Section, usize)>,
    unreadable: Vec<(Section, usize)>,
}

#[derive(Default)]
struct ScopeChoices {
    counts: Counts,
    sorted: std::sync::OnceLock<Arc<Choices>>,
}

impl ScopeNotes {
    fn new() -> Self {
        Self {
            notes: Arc::from([]),
            by_section: HashMap::new(),
            by_unread_kind: HashMap::new(),
            counts: every_section().map(|section| (section, 0)).collect(),
            unreadable: every_section().map(|section| (section, 0)).collect(),
        }
    }

    fn count(&mut self, section: Section, unreadable: Option<Section>) {
        for (counted, count) in &mut self.counts {
            if *counted == Section::All || *counted == section {
                *count += 1;
            }
        }
        if let Some(kind) = unreadable
            && let Some((_, count)) = self.unreadable.iter_mut().find(|(k, _)| *k == kind)
        {
            *count += 1;
        }
    }
}

#[derive(Clone, PartialEq)]
struct Place {
    section: Section,
    scopes: Vec<Scope>,
    origin: crate::lookup::Origin,
    unread_kind: Option<Section>,
    unreadable: Option<Section>,
    package: Option<(Uuid, bool, bool)>,
    choice: Option<PackageChoice>,
}

#[derive(Clone, Copy, PartialEq)]
enum PackageChoice {
    Chosen,
    Required,
    Available,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageCount {
    pub chosen: usize,
    pub needed: usize,
    pub total: usize,
}

impl Place {
    fn of(loaded: &Loaded, note: &Note) -> Self {
        let section = note.section();
        let manifest = note.is_manifest();
        let package = match &note.owner {
            super::Owner::Package(module) => Some((
                module.id,
                manifest,
                note.entry
                    .as_ref()
                    .is_some_and(|entry| entry.kind != "package"),
            )),
            _ => None,
        };
        let scopes = if manifest {
            Vec::new()
        } else {
            let mut scopes = vec![
                Scope::All,
                match &note.owner {
                    super::Owner::Builtin => Scope::Builtin,
                    super::Owner::Package(module) => Scope::Package(module.id),
                    super::Owner::Campaign(_) => Scope::Campaign,
                },
            ];
            if loaded.in_scope(note, Scope::Uses) {
                scopes.push(Scope::Uses);
            }
            scopes
        };
        Self {
            section,
            scopes,
            origin: crate::lookup::entry_origin(
                note.entry.as_ref(),
                matches!(note.owner, super::Owner::Campaign(_)),
            ),
            unread_kind: (section == Section::Unreadable).then(|| note.unreadable_kind()),
            unreadable: note.error.is_some().then(|| note.unreadable_kind()),
            package,
            choice: package.and_then(|_| {
                let entry = note.entry.as_ref()?;
                if matches!(entry.kind.as_str(), "package" | "reference") {
                    return None;
                }
                Some(if loaded.chose(note) {
                    PackageChoice::Chosen
                } else if loaded.in_scope(note, Scope::Uses) {
                    PackageChoice::Required
                } else {
                    PackageChoice::Available
                })
            }),
        }
    }
}

type OrderKey = Vec<(String, u64)>;

fn order_key(note: &Note) -> OrderKey {
    super::natural_key(note.name())
}

fn texts(note: &Note, facets: Option<&Facets>, add: &mut dyn FnMut(&str)) {
    add(&note.name().to_lowercase());
    add(&searched_path(&note.path));
    if let Some(facets) = facets {
        for value in facets.texts() {
            add(&value.to_lowercase());
        }
    }
}

pub struct LibraryIndex {
    words: SearchIndex,
    bodies: Arc<crate::body_search::Bodies>,
    facts: FactIndex,
    places: Vec<Place>,
    keys: Vec<OrderKey>,
    order: Vec<u32>,
    rank: Arc<[u32]>,
    scopes: HashMap<Scope, ScopeNotes>,
    sections: HashMap<Section, Vec<u32>>,
    abouts: HashMap<Uuid, usize>,
    filled: HashMap<Uuid, PackageCount>,
    choices: HashMap<Scope, ScopeChoices>,
    revision: crate::design::memo::Revision,
}

pub struct Found {
    notes: Arc<[u32]>,
    excerpts: HashMap<usize, OnceLock<Option<String>>>,
    terms: Vec<String>,
    typo_from: usize,
    rows: Option<Vec<(u32, u32)>>,
    rank: Arc<[u32]>,
    revision: crate::design::memo::Revision,
}

impl Found {
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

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

    pub fn matched_fact<'a>(
        &self,
        note: &Note,
        facts: &'a splat::content::creature_filter::Facets,
    ) -> Option<(&'static str, &'a str)> {
        if self.terms.is_empty() || crate::matching::first_found(note.name(), &self.terms).is_some()
        {
            return None;
        }
        for facet in splat::content::creature_filter::Facet::ALL {
            if let Some(value) = facts
                .values(facet)
                .find(|value| crate::matching::first_found(value, &self.terms).is_some())
            {
                return Some((facet.label(), value));
            }
        }
        None
    }

    pub fn note(&self, row: usize) -> Option<usize> {
        self.notes.get(row).map(|&at| at as usize)
    }

    pub fn row_of(&self, note: usize) -> Option<usize> {
        let note = u32::try_from(note).ok()?;
        match &self.rows {
            None => {
                let rank = *self.rank.get(note as usize)?;
                self.notes
                    .binary_search_by_key(&rank, |&at| self.rank[at as usize])
                    .ok()
            }
            Some(rows) => rows
                .binary_search_by_key(&note, |&(at, _)| at)
                .ok()
                .map(|at| rows[at].1 as usize),
        }
    }

    pub fn typo_from(&self) -> usize {
        self.typo_from
    }

    pub fn of(&self, index: &LibraryIndex) -> bool {
        self.revision == index.revision
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn notes(&self) -> Vec<usize> {
        self.notes.iter().map(|&at| at as usize).collect()
    }
}

fn number(at: usize) -> u32 {
    u32::try_from(at).expect("fewer than 2^32 notes")
}

type BodyHits = HashMap<usize, crate::matching::Rank>;

#[derive(Default)]
pub struct BodySearch {
    current: Option<PendingText>,
    queries: Arc<std::sync::Mutex<()>>,
}

struct PendingText {
    revision: crate::design::memo::Revision,
    words: Arc<str>,
    answer: std::sync::mpsc::Receiver<BodyHits>,
}

impl BodySearch {
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some(job) = &mut self.current {
            crate::state_context::wait_for_answer(&mut job.answer);
        }
    }

    pub fn find(
        &mut self,
        ctx: Option<&crate::state_context::StateContext>,
        loaded: &Loaded,
        place: (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
        keep: bool,
    ) -> Option<Found> {
        let index = loaded.index();
        let Some(ctx) = ctx.filter(|_| {
            !query.is_empty()
                && (index.order.len() > crate::body_search::INLINE_LIMIT
                    || index.bodies.has_edits())
        }) else {
            self.current = None;
            return Some(index.find(loaded, place, query, filter));
        };
        let hits = self.poll(ctx, index, query);
        if hits.is_none() && keep {
            return None;
        }
        Some(index.find_with_text(loaded, place, query, filter, hits.unwrap_or_default()))
    }

    fn poll(
        &mut self,
        ctx: &crate::state_context::StateContext,
        index: &LibraryIndex,
        query: &str,
    ) -> Option<BodyHits> {
        if let Some(job) = &self.current
            && job.revision == index.revision
            && job.words.as_ref() == query
        {
            let answer = match job.answer.try_recv() {
                Ok(found) => found,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => BodyHits::new(),
            };
            self.current = None;
            return Some(answer);
        }
        let bodies = Arc::clone(&index.bodies);
        let words = Arc::<str>::from(query);
        let waiting = Arc::downgrade(&words);
        let queries = Arc::clone(&self.queries);
        self.current = Some(PendingText {
            revision: index.revision,
            words,
            answer: ctx.background(move || {
                let _query = queries.lock().unwrap();
                let Some(words) = waiting.upgrade() else {
                    return BodyHits::new();
                };
                bodies.search(&Typed::new(&Query::parse(&words).words))
            }),
        });
        None
    }
}

impl LibraryIndex {
    pub fn new(loaded: &Loaded) -> Self {
        let notes = &loaded.notes;
        read(notes.len());
        let facets = loaded.facets();
        let words = SearchIndex::new(notes.len(), |at, add| {
            texts(&notes[at], facets[at].as_ref(), add);
        });
        let places: Vec<Place> = notes.iter().map(|note| Place::of(loaded, note)).collect();
        let keys: Vec<OrderKey> = notes.iter().map(order_key).collect();
        let mut order: Vec<u32> = (0..notes.len()).map(number).collect();
        order.sort_by(|a, b| keys[*a as usize].cmp(&keys[*b as usize]).then(a.cmp(b)));
        let facts = FactIndex::new(
            facets
                .iter()
                .enumerate()
                .filter_map(|(at, facets)| Some((number(at), facets.as_ref()?))),
        );
        let mut index = Self {
            words,
            bodies: Arc::new(crate::body_search::Bodies::new(
                notes
                    .iter()
                    .enumerate()
                    .filter_map(|(at, note)| Some((at, note.owner.root(), note.entry.as_ref()?))),
            )),
            facts,
            places,
            keys,
            order,
            rank: Arc::from([]),
            scopes: HashMap::new(),
            sections: HashMap::new(),
            abouts: HashMap::new(),
            filled: HashMap::new(),
            choices: HashMap::new(),
            revision: crate::design::memo::Revised::new(()).revision(),
        };
        for (at, facets) in facets.iter().enumerate() {
            index.count(at, facets.as_ref(), true);
        }
        index.list();
        index
    }

    fn count(&mut self, at: usize, facets: Option<&Facets>, add: bool) {
        let Some(facets) = facets else {
            return;
        };
        for scope in &self.places[at].scopes {
            #[cfg(any(test, feature = "test-support"))]
            FACTS_COUNTED.with(|counted| counted.set(counted.get() + 1));
            let choices = self.choices.entry(*scope).or_default();
            choices.counts.add(facets, add);
            choices.sorted = std::sync::OnceLock::new();
        }
    }

    pub(super) fn apply(
        &mut self,
        loaded: &Loaded,
        at: usize,
        old: Option<(&Note, Option<&Facets>)>,
        also: &[usize],
    ) {
        read(1 + also.len());
        let note = &loaded.notes[at];
        let facets = loaded.facets();
        self.update_search(at, old, Some((note, facets[at].as_ref())));
        let key = order_key(note);
        let place = Place::of(loaded, note);
        if self.keys.get(at) == Some(&key)
            && self.places[at] == place
            && also
                .iter()
                .all(|&other| self.places[other] == Place::of(loaded, &loaded.notes[other]))
        {
            if old.and_then(|(_, f)| f) != facets[at].as_ref() {
                self.count(at, old.and_then(|(_, f)| f), false);
                self.count(at, facets[at].as_ref(), true);
            }
            self.revision = crate::design::memo::Revised::new(()).revision();
            return;
        }
        if at < self.places.len() {
            self.count(at, old.and_then(|(_, facets)| facets), false);
            let row = self.rank[at] as usize;
            self.order.remove(row);
            self.places[at] = place;
            self.keys[at] = key;
        } else {
            self.places.push(place);
            self.keys.push(key);
        }
        self.count(at, facets[at].as_ref(), true);
        self.insert_order(at);
        self.refresh_places(loaded, also);
    }

    pub(super) fn remove(
        &mut self,
        loaded: &Loaded,
        at: usize,
        last: usize,
        (removed, removed_facets): (&Note, Option<&Facets>),
        also: &[usize],
    ) {
        let facets = loaded.facets();
        self.count(at, removed_facets, false);
        if at != last {
            self.count(last, facets[at].as_ref(), false);
        }
        let moved = (at != last).then(|| (&loaded.notes[at], facets[at].as_ref()));
        read(usize::from(moved.is_some()) + also.len());
        self.update_search(at, Some((removed, removed_facets)), moved);
        if moved.is_some() {
            self.update_search(last, moved, None);
        }
        let (one, two) = (self.rank[at] as usize, self.rank[last] as usize);
        self.order.remove(one.max(two));
        if one != two {
            self.order.remove(one.min(two));
        }
        self.places.swap_remove(at);
        self.keys.swap_remove(at);
        if at != last {
            self.places[at] = Place::of(loaded, &loaded.notes[at]);
            self.count(at, facets[at].as_ref(), true);
            self.insert_order(at);
        }
        self.refresh_places(loaded, also);
    }

    pub fn revision(&self) -> crate::design::memo::Revision {
        self.revision
    }

    fn update_search(
        &mut self,
        at: usize,
        old: Option<(&Note, Option<&Facets>)>,
        new: Option<(&Note, Option<&Facets>)>,
    ) {
        if let Some((note, facets)) = new {
            self.words.replace(at, |add| texts(note, facets, add));
        } else {
            self.words.remove_last(at);
        }
        Arc::make_mut(&mut self.bodies).change(at, new.and_then(|(note, _)| note.entry.as_ref()));
        self.facts.apply(
            number(at),
            old.and_then(|(_, facts)| facts),
            new.and_then(|(_, facts)| facts),
        );
    }

    fn insert_order(&mut self, at: usize) {
        let row = self.order.partition_point(|&other| {
            (&self.keys[other as usize], other) < (&self.keys[at], number(at))
        });
        self.order.insert(row, number(at));
    }

    fn refresh_places(&mut self, loaded: &Loaded, also: &[usize]) {
        let facets = loaded.facets();
        for &other in also {
            self.count(other, facets[other].as_ref(), false);
            self.places[other] = Place::of(loaded, &loaded.notes[other]);
            self.count(other, facets[other].as_ref(), true);
        }
        self.list();
    }

    fn list(&mut self) {
        let mut rank = vec![0; self.order.len()];
        for (row, &at) in self.order.iter().enumerate() {
            rank[at as usize] = number(row);
        }
        self.rank = rank.into();
        type Lists = (
            Vec<u32>,
            HashMap<Section, Vec<u32>>,
            HashMap<Section, Vec<u32>>,
        );
        let mut scope_notes: HashMap<Scope, Lists> = HashMap::new();
        let mut scopes: HashMap<Scope, ScopeNotes> = HashMap::new();
        let mut sections: HashMap<Section, Vec<u32>> = HashMap::new();
        let mut abouts = HashMap::new();
        let mut filled = HashMap::<Uuid, PackageCount>::new();
        for &at in &self.order {
            #[cfg(test)]
            PLACES_LISTED.set(PLACES_LISTED.get() + 1);
            let place = &self.places[at as usize];
            sections.entry(place.section).or_default().push(at);
            if let Some((package, manifest, entry)) = place.package {
                if entry {
                    let count = filled.entry(package).or_default();
                    if let Some(choice) = place.choice {
                        count.total += 1;
                        count.chosen += usize::from(choice == PackageChoice::Chosen);
                        count.needed += usize::from(choice == PackageChoice::Required);
                    }
                }
                if manifest {
                    abouts.entry(package).or_insert(at as usize);
                }
            }
            for &scope in &place.scopes {
                let (all, by_section, by_unread_kind) = scope_notes.entry(scope).or_default();
                all.push(at);
                by_section.entry(place.section).or_default().push(at);
                if let Some(kind) = place.unread_kind {
                    by_unread_kind.entry(kind).or_default().push(at);
                }
                scopes
                    .entry(scope)
                    .or_insert_with(ScopeNotes::new)
                    .count(place.section, place.unreadable);
            }
        }
        for (scope, (all, by_section, by_unread_kind)) in scope_notes {
            if let Some(counted) = scopes.get_mut(&scope) {
                counted.notes = all.into();
                counted.by_section = by_section
                    .into_iter()
                    .map(|(section, notes)| (section, notes.into()))
                    .collect();
                counted.by_unread_kind = by_unread_kind
                    .into_iter()
                    .map(|(kind, notes)| (kind, notes.into()))
                    .collect();
            }
        }
        self.scopes = scopes;
        self.sections = sections;
        self.abouts = abouts;
        self.filled = filled;
        self.revision = crate::design::memo::Revised::new(()).revision();
    }

    fn scope(&self, scope: Scope) -> Option<&ScopeNotes> {
        self.scopes.get(&scope)
    }

    pub fn total(&self, scope: Scope) -> usize {
        self.scope(scope).map_or(0, |notes| notes.notes.len())
    }

    pub fn section_counts(&self, scope: Scope) -> Vec<(Section, usize)> {
        self.scope(scope).map_or_else(
            || every_section().map(|section| (section, 0)).collect(),
            |notes| notes.counts.clone(),
        )
    }

    pub fn unreadable_counts(&self, scope: Scope) -> &[(Section, usize)] {
        self.scope(scope).map_or(&[], |notes| &notes.unreadable)
    }

    pub fn choices(&self, scope: Scope) -> Arc<Choices> {
        self.choices
            .get(&scope)
            .map_or_else(Arc::default, |choices| {
                choices
                    .sorted
                    .get_or_init(|| {
                        #[cfg(any(test, feature = "test-support"))]
                        CHOICES_SORTED.with(|sorted| sorted.set(sorted.get() + 1));
                        Arc::new(choices.counts.choices())
                    })
                    .clone()
            })
    }

    pub fn about(&self, package: Uuid) -> Option<usize> {
        self.abouts.get(&package).copied()
    }

    pub fn has_entries(&self, package: Uuid) -> bool {
        self.filled.contains_key(&package)
    }

    pub fn package_count(&self, package: Uuid) -> PackageCount {
        self.filled.get(&package).copied().unwrap_or_default()
    }

    pub fn find(
        &self,
        loaded: &Loaded,
        place: (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
    ) -> Found {
        let words = Query::parse(query).words;
        let bodies = if words.is_empty() {
            BodyHits::new()
        } else {
            self.bodies.search(&Typed::new(&words))
        };
        self.find_with_text(loaded, place, query, filter, bodies)
    }

    fn find_with_text(
        &self,
        loaded: &Loaded,
        (scope, section, unreadable_kind): (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
        mut bodies: BodyHits,
    ) -> Found {
        let filtering = !filter.is_empty();
        let parsed = Query::parse(query);
        let typed = Typed::new(&parsed.words);
        let by_place = parsed.words.is_empty() && !parsed.names_facts();
        let kind = unreadable_kind.filter(|_| section == Section::Unreadable);
        let place = self.place(scope, section, kind);
        if by_place && !filtering {
            return Found {
                typo_from: place.len(),
                notes: place,
                excerpts: HashMap::new(),
                terms: Vec::new(),
                rows: None,
                rank: Arc::clone(&self.rank),
                revision: self.revision,
            };
        }
        let mut sources = vec![Postings::one(&place)];
        if filtering && let Some(facts) = self.facts.filter_candidates(filter) {
            sources.push(facts);
        }
        if let Some(facts) = self.facts.term_candidates(&parsed) {
            sources.push(facts);
        }
        let smallest = Postings::narrowest(sources.into_iter().map(Some), |limit| {
            let mut found = self.words.matching(&typed, true, limit)?;
            for section in every_section() {
                if section.label().to_lowercase().contains(&parsed.words)
                    && let Some(notes) = self.sections.get(&section)
                {
                    if found.len() + notes.len() >= limit {
                        return None;
                    }
                    found.extend_from_slice(notes);
                }
            }
            found.sort_unstable();
            found.dedup();
            Some(found)
        })
        .expect("the scope is a source");
        let facets = loaded.facets();
        let kept = |i: usize| {
            let place = &self.places[i];
            place.scopes.contains(&scope)
                && (section == Section::All || place.section == section)
                && (!filtering || facets[i].as_ref().is_some_and(|f| filter.matches(f)))
                && kind.is_none_or(|kind| place.unread_kind == Some(kind))
        };
        let mut found: Vec<_> = smallest
            .iter()
            .filter_map(|&at| {
                let i = at as usize;
                let rank =
                    note(loaded, at).search_rank(section, &parsed, &typed, facets[i].as_ref())?;
                let rank = bodies.remove(&i).map_or(rank, |body| rank.min(body));
                kept(i).then_some((rank, self.places[i].origin, at))
            })
            .collect();
        let mut excerpts = HashMap::new();
        found.extend(bodies.into_iter().filter_map(|(i, rank)| {
            if !kept(i) || !parsed.accepts_facts(facets[i].as_ref()) {
                return None;
            }
            excerpts.insert(i, OnceLock::new());
            Some((rank, self.places[i].origin, number(i)))
        }));
        let row = |at: u32| self.rank[at as usize];
        if parsed.words.is_empty() {
            found.sort_unstable_by_key(|&(.., at)| row(at));
        } else {
            found.sort_unstable_by(|a, b| (a.0, &a.1, row(a.2)).cmp(&(b.0, &b.1, row(b.2))));
        }
        let typo_from = found
            .iter()
            .position(|(rank, ..)| rank.typo)
            .unwrap_or(found.len());
        let notes: Vec<u32> = found.into_iter().map(|(.., at)| at).collect();
        let mut rows: Vec<(u32, u32)> = notes
            .iter()
            .enumerate()
            .map(|(row, &at)| (at, u32::try_from(row).expect("fewer than 2^32 rows")))
            .collect();
        rows.sort_unstable();
        Found {
            notes: notes.into(),
            excerpts,
            terms: crate::matching::search_terms(&parsed.words, false),
            typo_from,
            rows: Some(rows),
            rank: Arc::clone(&self.rank),
            revision: self.revision,
        }
    }

    fn place(&self, scope: Scope, section: Section, kind: Option<Section>) -> Arc<[u32]> {
        let Some(notes) = self.scope(scope) else {
            return Arc::from([]);
        };
        let posting = match (section, kind) {
            (Section::All, _) => Some(&notes.notes),
            (_, Some(kind)) => notes.by_unread_kind.get(&kind),
            (section, None) => notes.by_section.get(&section),
        };
        posting.cloned().unwrap_or_else(|| Arc::from([]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NoteAt, NoteChange, Owner, Scope, Section};
    use super::*;
    use crate::persistence::{Campaign, Module};
    use splat::content::Entry;
    use splat::content::creature_filter::{Facet, choices};

    fn find_every(
        loaded: &Loaded,
        (scope, section, unreadable_kind): (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
    ) -> (Vec<usize>, usize) {
        let filtering = !filter.is_empty();
        let parsed = Query::parse(query);
        let typed = Typed::new(&parsed.words);
        let facets = loaded.facets();
        let mut found: Vec<(crate::matching::Rank, usize)> = loaded
            .notes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                loaded.in_scope(n, scope)
                    && (!filtering || facets[*i].as_ref().is_some_and(|f| filter.matches(f)))
                    && (section == Section::All || n.section() == section)
                    && (section != Section::Unreadable
                        || unreadable_kind.is_none_or(|kind| n.unreadable_kind() == kind))
            })
            .filter_map(|(i, n)| {
                n.search_rank(section, &parsed, &typed, facets[i].as_ref())
                    .map(|rank| (rank, i))
            })
            .collect();
        if !parsed.words.is_empty() {
            found.sort_by_key(|&(rank, i)| {
                (
                    rank,
                    crate::lookup::entry_origin(
                        loaded.notes[i].entry.as_ref(),
                        matches!(loaded.notes[i].owner, Owner::Campaign(_)),
                    ),
                )
            });
        }
        let typo_from = found
            .iter()
            .position(|(rank, _)| rank.typo)
            .unwrap_or(found.len());
        (found.into_iter().map(|(_, i)| i).collect(), typo_from)
    }

    struct Seed(u64);

    impl Seed {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % below
        }
    }

    fn creature(name: &str, rows: &[(&str, &str)]) -> Entry {
        let mut text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: creature\nsplat_name: {name}\n---\n\n# {name}\n\n## Stat block\n\n| Stat | Value |\n| --- | --- |\n",
            Uuid::new_v4()
        );
        for (row, value) in rows {
            text.push_str(&format!("| {row} | {value} |\n"));
        }
        Entry::parse("Creatures/x.md", &text).expect("a creature parses")
    }

    fn entry(name: &str, kind: &str) -> Entry {
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: {kind}\nsplat_name: {name}\nsplat_{kind}: {{}}\n---\n\n# {name}\n",
            Uuid::new_v4()
        );
        Entry::parse("x.md", &text).expect("an entry parses")
    }

    const FACTS: &[&[(&str, &str)]] = &[
        &[
            ("Size", "Large"),
            ("Type", "Fiend (Devil)"),
            ("Alignment", "Lawful Evil"),
            ("Challenge", "5 (XP 1,800; PB +3)"),
            ("Habitat", "Forest, Planar (Nine Hells)"),
            ("Speed", "30 ft., Fly 60 ft. (hover)"),
            ("Languages", "Common, Infernal; telepathy 120 ft."),
            ("Immunities", "Fire, Poison; Poisoned"),
        ],
        &[
            ("Size", "Small"),
            ("Type", "Humanoid (Goblinoid)"),
            ("Alignment", "Neutral"),
            ("Challenge", "1/4 (XP 50; PB +2)"),
            ("Habitat", "Underdark"),
            ("Senses", "Darkvision 60 ft."),
        ],
        &[
            ("Size", "Huge"),
            ("Type", "Dragon"),
            ("Challenge", "-0"),
            ("Habitat", "Any"),
            ("Speed", "40 ft., Swim 40 ft."),
        ],
        &[
            ("Size", "Medium"),
            ("Type", "Beast"),
            ("Challenge", "0 (XP 10)"),
        ],
    ];

    fn notes(count: usize, seed: &mut Seed) -> (Loaded, Vec<Uuid>) {
        let words = [
            "ash", "wolf", "werewolf", "winter", "lantern", "smuggler", "x-ray", "mill", "dire",
            "ancient", "blue", "the", "of", "goblin", "boss", "wheel",
        ];
        let packages: Vec<Module> = (0..2)
            .map(|at| Module {
                id: Uuid::new_v4(),
                name: format!("Pack {at}"),
                path: format!("/pack{at}").into(),
            })
            .collect();
        let campaign = Campaign::local(Uuid::new_v4(), "Ashen", "/campaign");
        let mut templates: Vec<Entry> = FACTS.iter().map(|facts| creature("x", facts)).collect();
        templates.extend(["spell", "rule", "world", "item"].map(|kind| entry("x", kind)));
        let mut notes = Vec::new();
        for at in 0..count {
            let name: Vec<&str> = (0..1 + seed.next(3))
                .map(|_| words[seed.next(words.len())])
                .collect();
            let name = format!("{} {at}", name.join(" "));
            let owner = match seed.next(4) {
                0 => Owner::Builtin,
                1 => Owner::Campaign(campaign.clone()),
                n => Owner::Package(packages[n - 2].clone()),
            };
            let path = format!(
                "{}/{name}.md",
                ["Creatures", "Spells", "Rules"][seed.next(3)]
            );
            let (entry, error, text) = if seed.next(20) == 0 {
                let kind = ["spell", "creature", "rule", "nothing"][seed.next(4)];
                (
                    None,
                    Some("Cannot be read".to_owned()),
                    format!("splat_kind: {kind}\n"),
                )
            } else {
                let mut entry = templates[seed.next(templates.len())].clone();
                entry.name = name.clone();
                entry.id = Uuid::new_v4();
                entry.key = (seed.next(3) != 0).then(|| format!("key {at}"));
                entry.path = path.clone();
                (Some(entry), None, String::new())
            };
            notes.push(Note {
                path,
                text: crate::design::memo::Revised::new(text.into()),
                entry,
                error,
                fault: None,
                manifest_gone: false,
                owner,
            });
        }
        for package in &packages {
            let text = super::super::note_text(&package.name, "package", Some("pack"));
            let manifest = Entry::parse("Package.md", &text).expect("a manifest parses");
            notes.push(Note::from_entry(
                manifest,
                String::new(),
                Owner::Package(package.clone()),
            ));
        }
        notes.sort_by_cached_key(|note| super::super::natural_key(note.name()));
        let mut loaded = Loaded::fixture(notes);
        loaded.uses = Some(
            loaded
                .notes
                .iter()
                .filter(|note| {
                    matches!(&note.owner, Owner::Builtin) || note.owner.is_package(packages[0].id)
                })
                .filter_map(|note| Some(note.entry.as_ref()?.id))
                .collect(),
        );
        (loaded, packages.iter().map(|package| package.id).collect())
    }

    #[test]
    fn the_index_finds_what_testing_every_note_finds() {
        let mut seed = Seed(11);
        let (loaded, packages) = notes(400, &mut seed);
        let index = loaded.index();
        let queries = [
            "",
            "wolf",
            "wol",
            "olf",
            "werewolf",
            "wlof",
            "winter wolf",
            "wolf winter",
            "the",
            "of the",
            "x-ray",
            "-",
            "- ray",
            "(",
            "creat",
            "spells",
            "cannot",
            "rules/",
            ".md",
            "habitat:forest",
            "env:underdark smug",
            "type:devil",
            "type:goblin",
            "cr:5",
            "cr:1/4-1",
            "cr:-1",
            "cr:0",
            "cr:5+",
            "immune:fire",
            "fire",
            "darkvision",
            "lang:infernal",
            "size:huge ancient",
            "hover",
            "telepathy",
            "zzz",
            "dire 12",
            "lantern 3",
            "smuggler",
        ];
        let mut filters = vec![Filter::default()];
        let mut forest = Filter::default();
        forest.toggle(Facet::Habitat, "Forest");
        filters.push(forest.clone());
        let mut arctic = Filter::default();
        arctic.toggle(Facet::Habitat, "arctic");
        filters.push(arctic);
        let mut two = forest.clone();
        two.toggle(Facet::Size, "large");
        filters.push(two);
        let range = Filter {
            challenge: (Some(0.0), Some(0.25)),
            ..Filter::default()
        };
        filters.push(range);
        let mut huge = Filter::default();
        huge.toggle(Facet::Size, "Huge");
        huge.challenge = (None, Some(0.0));
        filters.push(huge);
        let mut scopes = vec![
            Scope::All,
            Scope::Uses,
            Scope::Builtin,
            Scope::Campaign,
            Scope::Package(Uuid::new_v4()),
        ];
        scopes.extend(packages.iter().map(|&id| Scope::Package(id)));
        let mut asked = 0;
        for &scope in &scopes {
            for (_, sections) in Section::GROUPS {
                for &section in *sections {
                    let kinds: Vec<Option<Section>> = if section == Section::Unreadable {
                        vec![None, Some(Section::Spells), Some(Section::Unreadable)]
                    } else {
                        vec![None]
                    };
                    for kind in kinds {
                        for query in queries {
                            for filter in &filters {
                                let place = (scope, section, kind);
                                let found = index.find(&loaded, place, query, filter);
                                let every = find_every(&loaded, place, query, filter);
                                assert_eq!(
                                    (found.notes(), found.typo_from()),
                                    every,
                                    "{query:?} in {scope:?} {section:?} {kind:?} with {filter:?}"
                                );
                                for (row, &note) in every.0.iter().enumerate() {
                                    assert_eq!(found.row_of(note), Some(row));
                                }
                                asked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(asked > 10_000);
        let all = (Scope::All, Section::All, None);
        let creatures = (Scope::All, Section::Creatures, None);
        for (place, query, filter) in [
            (creatures, "", &filters[1]),
            (creatures, "", &filters[4]),
            (creatures, "", &filters[3]),
            (all, "type:devil", &filters[0]),
            (all, "cr:1/4-1", &filters[0]),
            (all, "wlof", &filters[0]),
            (all, "fire", &filters[0]),
            (all, "x-ray", &filters[0]),
            (all, "creat", &filters[0]),
            (
                (Scope::All, Section::Unreadable, Some(Section::Spells)),
                "",
                &filters[0],
            ),
        ] {
            let found = index.find(&loaded, place, query, filter);
            assert!(!found.is_empty(), "{query:?} with {filter:?} finds notes");
        }
        assert!(index.find(&loaded, all, "wlof", &filters[0]).typo_from() < 20);
        for &scope in &scopes {
            let in_scope = |note: &Note| loaded.in_scope(note, scope);
            assert_eq!(
                index.total(scope),
                loaded.notes.iter().filter(|n| in_scope(n)).count()
            );
            for (section, count) in index.section_counts(scope) {
                let every = loaded
                    .notes
                    .iter()
                    .filter(|n| in_scope(n) && (section == Section::All || n.section() == section))
                    .count();
                assert_eq!(count, every, "{section:?} in {scope:?}");
            }
            for &(kind, count) in index.unreadable_counts(scope) {
                let every = loaded
                    .notes
                    .iter()
                    .filter(|n| n.error.is_some() && in_scope(n) && n.unreadable_kind() == kind)
                    .count();
                assert_eq!(count, every, "unreadable {kind:?} in {scope:?}");
            }
            let creatures = loaded
                .notes
                .iter()
                .zip(loaded.facets())
                .filter(|(note, _)| in_scope(note))
                .filter_map(|(_, facets)| facets.as_ref());
            assert_eq!(*index.choices(scope), choices(creatures));
        }
        for &package in &packages {
            let about = loaded
                .notes
                .iter()
                .position(|n| n.owner.is_package(package) && n.is_manifest());
            assert_eq!(index.about(package), about);
            assert!(about.is_some() && index.has_entries(package));
        }
    }

    #[test]
    fn body_matches_follow_the_note_across_edits_and_swap_remove() {
        let dir = tempfile::tempdir().unwrap();
        let owner = Owner::Campaign(Campaign::local(Uuid::new_v4(), "Ashen", dir.path()));
        let make = |name, text: &str| {
            let mut e = entry(name, "rule");
            e.body = text.into();
            e.path = format!("{name}.md");
            Note::from_entry(e, text.to_owned(), owner.clone())
        };
        let mut loaded = Loaded::fixture(vec![make("One", "Oldword"), make("Two", "Keepword")]);
        let old = Loaded::fixture(loaded.notes.to_vec());
        let find = |l: &Loaded, scope, q| {
            l.index()
                .find(l, (scope, Section::All, None), q, &Filter::default())
                .notes()
        };
        assert_eq!(find(&old, Scope::All, "oldword"), [0]);
        assert_eq!(find(&loaded, Scope::Campaign, "oldword"), [0]);
        assert!(find(&loaded, Scope::Builtin, "oldword").is_empty());
        assert!(find(&loaded, Scope::All, "oldword habitat:forest").is_empty());
        let edited = make("One", "Paramnesia");
        let _ = loaded.apply(NoteChange::Edit(0, edited.clone()));
        let mut job = BodySearch::default();
        let ctx = crate::state_context::StateContext::new();
        let search = |job: &mut BodySearch, loaded: &Loaded, keep| {
            job.find(
                Some(&ctx),
                loaded,
                (Scope::All, Section::All, None),
                "paramneisa",
                &Filter::default(),
                keep,
            )
            .unwrap()
        };
        assert!(
            search(&mut job, &loaded, false).is_empty() && job.busy(),
            "edited text must be searched on a worker"
        );
        job.wait();
        assert_eq!(search(&mut job, &loaded, true).notes(), [0]);
        assert_eq!(find(&loaded, Scope::All, "paramneisa"), [0]);
        assert!(find(&loaded, Scope::All, "oldword").is_empty());
        assert_eq!(find(&old, Scope::All, "oldword"), [0]);
        let _ = loaded.apply(NoteChange::Add(edited));
        assert_eq!(find(&loaded, Scope::All, "paramnesia"), [0, 2]);
        let _ = loaded.apply(NoteChange::Remove(0));
        assert_eq!(find(&loaded, Scope::All, "paramnesia"), [0]);
        let _ = loaded.apply(NoteChange::Remove(0));
        assert_eq!(find(&loaded, Scope::All, "keepword"), [0]);
        assert!(find(&loaded, Scope::All, "paramnesia").is_empty());
    }

    fn same_as_new(
        loaded: &Loaded,
        uses: &Option<std::collections::HashSet<Uuid>>,
        scopes: &[Scope],
        filters: &[Filter],
    ) {
        let mut fresh = Loaded::fixture(loaded.notes.to_vec());
        assert_eq!(&loaded.uses, uses, "a change keeps the campaign's uses");
        fresh.uses = uses.clone();
        fresh.chosen = loaded.chosen.clone();
        fresh.refresh_diagnostics();
        assert_eq!(loaded.facets(), fresh.facets());
        assert_eq!(
            loaded.duplicate_ids(),
            fresh.duplicate_ids(),
            "the duplicate ids follow"
        );
        for at in 0..loaded.notes.len() {
            assert_eq!(loaded.duplicates(at), fresh.duplicates(at), "note {at}");
        }
        assert_eq!(loaded.shared_paths(), fresh.shared_paths());
        let said = |l: &Loaded| {
            l.diagnostics()
                .map(|d| (d.file.clone(), d.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(said(loaded), said(&fresh));
        assert_eq!(
            loaded.subtitles(),
            fresh.subtitles(),
            "subtitles follow each edit"
        );
        let (followed, new) = (loaded.index(), fresh.index());
        for &scope in scopes {
            assert_eq!(followed.total(scope), new.total(scope), "{scope:?} total");
            assert_eq!(
                followed.section_counts(scope),
                new.section_counts(scope),
                "{scope:?} section counts"
            );
            assert_eq!(
                followed.unreadable_counts(scope),
                new.unreadable_counts(scope),
                "{scope:?} unreadable counts"
            );
            assert_eq!(followed.choices(scope), new.choices(scope), "{scope:?}");
            for section in every_section() {
                let kinds: &[Option<Section>] = if section == Section::Unreadable {
                    &[None, Some(Section::Spells), Some(Section::Creatures)]
                } else {
                    &[None]
                };
                for &kind in kinds {
                    for query in [
                        "",
                        "wolf",
                        "wlof",
                        "zephyr",
                        "winter wolf",
                        "spells",
                        "fire",
                    ] {
                        for filter in filters {
                            let place = (scope, section, kind);
                            let a = followed.find(loaded, place, query, filter);
                            let b = new.find(&fresh, place, query, filter);
                            let shown = (a.notes(), a.typo_from());
                            assert_eq!(
                                shown,
                                (b.notes(), b.typo_from()),
                                "{query:?} in {place:?} with {filter:?}"
                            );
                            for note in 0..loaded.notes.len() {
                                assert_eq!(a.row_of(note), b.row_of(note));
                            }
                        }
                    }
                }
            }
        }
        for scope in scopes {
            if let Scope::Package(package) = *scope {
                assert_eq!(followed.about(package), new.about(package));
                assert_eq!(followed.has_entries(package), new.has_entries(package));
            }
        }
    }

    #[test]
    fn a_followed_index_is_a_new_index() {
        let mut seed = Seed(5);
        let (mut loaded, packages) = notes(240, &mut seed);
        let uses = loaded.uses.clone();
        let _ = loaded.index();
        let _ = (loaded.duplicate_ids(), loaded.shared_paths());
        loaded.refresh_diagnostics();
        let mut scopes = vec![Scope::All, Scope::Uses, Scope::Builtin, Scope::Campaign];
        scopes.extend(packages.iter().map(|&id| Scope::Package(id)));
        let mut forest = Filter::default();
        forest.toggle(Facet::Habitat, "Forest");
        let mut huge = Filter::default();
        huge.toggle(Facet::Size, "Huge");
        let filters = [Filter::default(), forest, huge];
        let editable = loaded
            .notes
            .iter()
            .position(|n| n.owner.editable() && n.entry.is_some() && !n.is_manifest())
            .unwrap();
        let _ = loaded.subtitles();
        loaded.edit(editable, |note| {
            let body = "# A different heading\n";
            note.text = crate::design::memo::Revised::new(body.to_owned().into());
            note.entry.as_mut().unwrap().body = body.into();
        });
        same_as_new(&loaded, &uses, &scopes, &filters);
        let mut templates: Vec<Entry> = FACTS.iter().map(|facts| creature("x", facts)).collect();
        templates.extend(["spell", "rule"].map(|kind| entry("x", kind)));
        let words = ["zephyr", "wolf", "winter", "ash", "Wolf"];
        let (mut seen, mut twins) = ([0; 8], 0);
        for step in 0..160 {
            let at = seed.next(loaded.notes.len());
            let file = |note: &Note| (note.owner.key(), note.path.clone());
            let held: Vec<(usize, NoteAt, _)> =
                [seed.next(loaded.notes.len()), loaded.notes.len() - 1]
                    .into_iter()
                    .map(|kept| (kept, loaded.note_at(kept), file(&loaded.notes[kept])))
                    .collect();
            let mut note = loaded.notes[at].clone();
            let name = format!(
                "{} {}",
                words[seed.next(words.len())],
                words[seed.next(words.len())]
            );
            let last = loaded.notes.len() - 1;
            let (at, kind) = match step % 9 {
                0 => (last, 7),
                4 => match loaded.duplicates(last).first() {
                    Some(&twin) => {
                        twins += 1;
                        (twin, 7)
                    }
                    None => (at, seed.next(8)),
                },
                _ => (at, seed.next(8)),
            };
            seen[kind] += 1;
            match kind {
                0 | 1 => {
                    if let Some(entry) = &mut note.entry {
                        entry.name = name.clone();
                    }
                    note.path = format!("Creatures/{name}.md");
                }
                2 => {
                    note.path = if seed.next(2) == 0 {
                        format!("Moved/{}", note.path)
                    } else {
                        loaded.notes[seed.next(loaded.notes.len())].path.clone()
                    }
                }
                3 => {
                    note.entry = None;
                    note.error = Some("Cannot be read".into());
                    note.text = crate::design::memo::Revised::new(
                        format!(
                            "splat_kind: {}\n",
                            ["spell", "creature", "rule"][seed.next(3)]
                        )
                        .into(),
                    );
                }
                4 => {
                    let other = if seed.next(2) == 0 {
                        seed.next(loaded.notes.len())
                    } else {
                        last
                    };
                    let other = loaded.notes[other].entry.as_ref();
                    let same_key = seed.next(2) == 0;
                    if let (Some(entry), Some(other)) = (&mut note.entry, other) {
                        if same_key && other.key.is_some() {
                            entry.key = other.key.clone();
                        } else {
                            entry.id = other.id;
                        }
                    }
                }
                5 => {
                    let mut entry = templates[seed.next(templates.len())].clone();
                    entry.name = name.clone();
                    entry.id = Uuid::new_v4();
                    entry.path = note.path.clone();
                    note.entry = Some(entry);
                    note.error = None;
                }
                _ => {
                    if let Some(entry) = &mut note.entry {
                        entry.name = name.clone();
                        entry.id = Uuid::new_v4();
                    }
                    note.path = format!("New/{name} {step}.md");
                }
            }
            let change = match kind {
                6 => NoteChange::Add(note),
                7 => NoteChange::Remove(at),
                _ => NoteChange::Edit(at, note),
            };
            let applied = loaded.apply(change);
            for (kept, held, held_file) in held {
                let followed = applied.follow(held);
                if kind == 7 {
                    assert_eq!(loaded.at(held), None, "a number a Remove moved is not read");
                }
                if kind == 7 && kept == at {
                    assert_eq!(followed, None, "the open note left");
                } else if kept != at || kind == 6 {
                    let now = followed
                        .and_then(|note| loaded.at(note))
                        .expect("the open note follows the change");
                    assert_eq!(
                        file(&loaded.notes[now]),
                        held_file,
                        "the open note stays its file"
                    );
                }
            }
            if step % 20 == 19 || (kind == 7 && step % 9 == 4) {
                same_as_new(&loaded, &uses, &scopes, &filters);
            }
        }
        assert!(
            seen.iter().all(|&count| count > 5),
            "each change is made: {seen:?}"
        );
        assert!(
            !loaded.duplicate_ids().is_empty(),
            "the run leaves two files with one id"
        );
        assert!(
            twins > 2,
            "a note that shares the last note's id or key leaves: {twins}"
        );
    }

    #[test]
    fn a_search_reads_only_the_notes_its_words_or_facts_can_match() {
        let mut reads = Vec::new();
        for count in [1_000, 100_000] {
            let mut seed = Seed(3);
            let (mut loaded, _) = notes(count, &mut seed);
            let rare = creature(
                "Salt Smugglers' Guard",
                &[
                    ("Size", "Gargantuan"),
                    ("Habitat", "Coastal"),
                    ("Type", "Humanoid (Pirate)"),
                ],
            );
            for at in 0..3 {
                let mut entry = rare.clone();
                entry.name = format!("Saltrunner {at}");
                entry.body =
                    format!("{}\n\n## Actions\n\nThe tidecaller sings.", entry.body).into();
                entry.id = Uuid::new_v4();
                loaded.notes.fixture_mut().push(Note {
                    path: format!("Creatures/Saltrunner {at}.md"),
                    text: crate::design::memo::Revised::new(String::new().into()),
                    entry: Some(entry),
                    error: None,
                    fault: None,
                    manifest_gone: false,
                    owner: Owner::Builtin,
                });
            }
            loaded.uses = None;
            loaded.fixture_changed();
            NOTES_READ.set(0);
            let index = loaded.index();
            let built = NOTES_READ.replace(0);
            assert_eq!(built, loaded.notes.len(), "the index reads each note once");
            let mut gargantuan = Filter::default();
            gargantuan.toggle(Facet::Size, "Gargantuan");
            let mut coastal = Filter::default();
            coastal.toggle(Facet::Habitat, "Coastal");
            let mut asked = Vec::new();
            let all = (Scope::All, Section::All, None);
            let creatures = (Scope::Builtin, Section::Creatures, None);
            let filter = Filter::default();
            for (place, query, filter) in [
                (all, "tidecaller", &filter),
                (all, "tideclaler", &coastal),
                (all, "saltrun", &filter),
                (all, "saltrunner 2", &filter),
                (all, "saltrunnr", &filter),
                (all, "type:pirate", &filter),
                (creatures, "", &gargantuan),
                (all, "salt", &coastal),
                (all, "d", &gargantuan),
                (creatures, "d", &gargantuan),
            ] {
                crate::matching::POSTINGS_READ.set(0);
                let found = index.find(&loaded, place, query, filter);
                let read = NOTES_READ.replace(0);
                let posted = crate::matching::POSTINGS_READ.replace(0);
                assert!(
                    read <= 4 && posted <= 12 && !found.is_empty(),
                    "{query:?}: notes its words and facts do not match cost nothing more \
                     ({read} notes and {posted} postings read at {count})"
                );
                asked.push((read, posted, found.len()));
            }
            for scope in [Scope::All, Scope::Builtin, Scope::Campaign] {
                let found =
                    index.find(&loaded, (scope, Section::All, None), "", &Filter::default());
                assert_eq!(found.len(), index.total(scope));
                let last = found.note(found.len() - 1).expect("the scope has notes");
                assert_eq!(found.row_of(last), Some(found.len() - 1));
            }
            assert_eq!(NOTES_READ.replace(0), 0, "the whole scope reads no note");
            for place in [
                (Scope::Builtin, Section::Creatures, None),
                (Scope::All, Section::Unreadable, Some(Section::Spells)),
            ] {
                let found = index.find(&loaded, place, "", &Filter::default());
                assert!(!found.is_empty(), "{place:?} has notes");
            }
            assert_eq!(
                (
                    NOTES_READ.replace(0),
                    crate::matching::POSTINGS_READ.replace(0),
                ),
                (0, 0),
                "a section reads no note and no posting"
            );
            let _ = index.total(Scope::All);
            let _ = index.section_counts(Scope::Uses);
            let _ = index.unreadable_counts(Scope::Builtin);
            assert_eq!(NOTES_READ.get(), 0, "a count reads no note");
            if count == 100_000 {
                let mut job = BodySearch::default();
                let ctx = crate::state_context::StateContext::new();
                for q in ["neverfound", "tidecaller"] {
                    let interim = job
                        .find(Some(&ctx), &loaded, all, q, &filter, false)
                        .unwrap();
                    assert!(job.busy() && interim.is_empty());
                }
                job.wait();
                let current = job
                    .find(Some(&ctx), &loaded, all, "tidecaller", &filter, true)
                    .unwrap();
                assert_eq!(current.len(), 3);
                assert!(!job.busy());
            }
            use super::super::{LINKS_CHECKED, SUBTITLED, VALIDATED};
            let lookup = Arc::new(crate::lookup::ContentIndex::default());
            let edit = loaded
                .notes
                .iter()
                .position(|note| {
                    note.owner.editable() && note.entry.as_ref().is_some_and(|e| e.kind == "rule")
                })
                .unwrap();
            loaded.refresh_diagnostics();
            let _ = loaded.subtitles();
            let before = loaded.issue_rows(Some(&lookup));
            assert!(before.links.is_empty());
            let visits = || {
                [
                    VALIDATED.replace(0),
                    SUBTITLED.replace(0),
                    LINKS_CHECKED.replace(0),
                    PLACES_LISTED.replace(0),
                ]
            };
            visits();
            loaded.edit(edit, |note| {
                let body = "# A different heading\n\nSee [[No such rule]].";
                note.text = crate::design::memo::Revised::new(body.to_owned().into());
                note.entry.as_mut().unwrap().body = body.into();
            });
            assert!(
                loaded.subtitles()[edit].contains(super::super::HEADING_DIFFERS),
                "the changed heading marks its row"
            );
            assert!(
                loaded.has_problem(&loaded.notes[edit]),
                "the changed heading marks its file"
            );
            let rows = loaded.issue_rows(Some(&lookup));
            assert_eq!(rows.links.notes(), [(edit, 1)]);
            assert_eq!(visits(), [1, 1, 1, 0], "one body edit at {count}");
            let (link, _) = rows.links.iter().next().unwrap();
            assert_eq!(loaded.issue_note(link, Some(&lookup)), Some(edit));
            assert_eq!(visits(), [0; 4]);
            let at = loaded.notes.len() - 1;
            CHOICES_SORTED.set(0);
            for _ in 0..3 {
                let _ = loaded.index().choices(Scope::All);
            }
            assert_eq!(
                CHOICES_SORTED.replace(0),
                1,
                "the filter menu's choices are made once and shared from frame to frame"
            );
            NOTES_READ.set(0);
            FACTS_COUNTED.set(0);
            crate::matching::DOCUMENTS_TOKENISED.set(0);
            loaded.edit(at, |note| {
                note.entry.as_mut().expect("a creature").name = "Zephyr Runner".into();
            });
            let counted = FACTS_COUNTED.replace(0);
            assert!(
                counted <= 8,
                "one change counts that note's facts out and in, in its scopes: {counted}"
            );
            asked.push((counted, 0, 0));
            let found = loaded.index().find(
                &loaded,
                (Scope::All, Section::All, None),
                "zephyr",
                &Filter::default(),
            );
            assert_eq!(found.notes(), [at]);
            let work = (
                NOTES_READ.replace(0),
                crate::matching::DOCUMENTS_TOKENISED.replace(0),
            );
            assert_eq!(
                work,
                (2, 2),
                "one change indexes one row each for metadata and prose, then the search reads it"
            );
            asked.push((work.0, work.1, found.len()));
            let last = loaded.notes.len() - 1;
            let moved = loaded.notes[last].name().to_owned();
            loaded.apply(NoteChange::Remove(0));
            let found = loaded.index().find(
                &loaded,
                (Scope::All, Section::All, None),
                &moved.to_lowercase(),
                &Filter::default(),
            );
            assert_eq!(
                found.note(0),
                Some(0),
                "{moved} is found under the number it took"
            );
            let work = (
                NOTES_READ.replace(0),
                crate::matching::DOCUMENTS_TOKENISED.replace(0),
            );
            assert!(
                work.0 <= 3 && work.1 == 4,
                "a Remove reads the moved note, and the search a few: {work:?} at {count}"
            );
            asked.push((work.0, work.1, found.len()));
            reads.push(asked);

            let _ = loaded.users();
            let linker = loaded
                .notes
                .iter()
                .position(|note| note.owner.root().is_some())
                .unwrap();
            loaded.edit(linker, |note| {
                note.text = crate::design::memo::Revised::new("[[Zephyr Runner]]".into());
            });
            let parsed = crate::link_rename::PARSED.get();
            assert_eq!(loaded.rename_link_count("Zephyr Runner", "Zephyr"), 1);
            assert_eq!(
                crate::link_rename::PARSED.get() - parsed,
                1,
                "only one linker at {count} notes"
            );
        }
        assert_eq!(
            reads[0], reads[1],
            "the same notes and postings read at 1,000 and at 100,000 notes"
        );
    }
}
