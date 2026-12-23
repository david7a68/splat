//! The Library's lists and its search. A changed note changes only its own words here.
use super::facts::{Fact, Sort};
use super::{Loaded, Note, Owner, Scope, Section};
use crate::design::memo::{Revised, Revision};
use crate::lookup::Origin;
use crate::matching::{Postings, Rank, SearchIndex, Typed};
use crate::state_context::StateContext;
use splat::content::creature_filter::{Choices, Facet, Facets, FactIndex, Filter, Query};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use uuid::Uuid;

/// A list: its scope and its section.
pub type Place = (Scope, Section);

pub(super) fn searched_path(path: &str) -> String {
    let lower = path.to_lowercase();
    lower.strip_suffix(".md").unwrap_or(&lower).to_owned()
}

fn number(at: usize) -> u32 {
    u32::try_from(at).expect("fewer than 2^32 notes")
}

fn origin(note: &Note) -> Origin {
    let campaign = matches!(note.owner, Owner::Campaign(_));
    crate::lookup::entry_origin(note.entry.as_ref(), campaign)
}

fn texts(note: &Note, facets: Option<&Facets>, add: &mut dyn FnMut(&str)) {
    add(&note.name().to_lowercase());
    add(&searched_path(&note.path));
    for value in facets.into_iter().flat_map(Facets::texts) {
        add(&value.to_lowercase());
    }
}

/// The kinds whose name holds the words. All their notes match.
fn kinds_named(words: &str) -> impl Iterator<Item = Section> {
    let kinds = Section::GROUPS.iter().flat_map(|(_, kinds)| *kinds);
    let kinds = kinds.copied().filter(|kind| *kind != Section::All);
    kinds.filter(move |kind| kind.label().to_lowercase().contains(words))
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
    origins: Vec<Origin>,
    keys: Vec<Vec<(String, u64)>>,
    order: Vec<u32>,
    /// Where each note stands in `order`. Each list has this order, so a search finds a note in
    /// a list and reads no other row.
    rows: Vec<u32>,
    lists: HashMap<Place, Arc<[u32]>>,
    abouts: HashMap<Uuid, usize>,
    packages: HashMap<Uuid, PackageCount>,
    choices: Mutex<HashMap<Scope, Arc<Choices>>>,
    revision: Revision,
}

/// The number of a row that is a heading.
const HEADING: u32 = u32::MAX;

/// The rows of a list or a search.
#[derive(Clone)]
pub struct Found {
    notes: Arc<[u32]>,
    /// The rows that are headings, with their words and what the rows under them have in common.
    headings: Vec<(usize, &'static str, Place)>,
    rows: Vec<Option<u32>>,
    excerpts: HashMap<usize, OnceLock<Option<String>>>,
    terms: Vec<String>,
    typo_from: usize,
    /// How many matches the list leaves out. Other sources count only when its own have no match.
    pub hidden: Option<(HiddenBy, usize)>,
    revision: Revision,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HiddenBy {
    Kind,
    Sources,
}

impl Found {
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn note(&self, row: usize) -> Option<usize> {
        let at = self.notes.get(row).filter(|at| **at != HEADING)?;
        Some(*at as usize)
    }

    pub fn heading(&self, row: usize) -> Option<&'static str> {
        let heading = self.headings.iter().find(|(at, ..)| *at == row);
        heading.map(|(_, words, _)| *words)
    }

    /// The sources and the kind that the heading over this row says.
    pub fn group(&self, row: usize) -> Option<Place> {
        let group = self.headings.iter().rfind(|(at, ..)| *at < row);
        group.map(|(.., place)| *place)
    }

    /// The row after this note's row, or else the one before it.
    pub fn beside(&self, note: usize) -> Option<usize> {
        let row = self.row_of(note)?;
        let mut rows = (row + 1..self.len()).chain((0..row).rev());
        rows.find_map(|row| self.note(row))
    }

    /// Take the row of a deleted note away, with a heading that has no other row. The next read of
    /// the files makes the list again.
    pub fn remove(&mut self, note: usize) {
        let Some(row) = self.row_of(note) else { return };
        let heading = |row: usize| self.notes.get(row).is_none_or(|at| *at == HEADING);
        let alone = row > 0 && heading(row - 1) && heading(row + 1);
        let first = row - usize::from(alone);
        let gone = row + 1 - first;
        let mut notes = self.notes.to_vec();
        notes.drain(first..=row);
        self.notes = notes.into();
        self.rows[note] = None;
        self.headings.retain(|(at, ..)| !alone || *at != first);
        for later in self.rows.iter_mut().flatten() {
            *later -= if *later as usize > row {
                number(gone)
            } else {
                0
            };
        }
        for (later, ..) in &mut self.headings {
            *later -= if *later > row { gone } else { 0 };
        }
        self.typo_from -= if self.typo_from > row { gone } else { 0 };
    }

    pub fn row_of(&self, note: usize) -> Option<usize> {
        self.rows.get(note)?.map(|row| row as usize)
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
        (0..self.len()).filter_map(|row| self.note(row)).collect()
    }
}

type BodyHits = HashMap<usize, Rank>;

/// A match: its rank, its origin, its row in the list and its note.
type Match = (Rank, Origin, u32, u32);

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
            origins: notes.iter().map(origin).collect(),
            keys: notes
                .iter()
                .map(|note| super::natural_key(note.name()))
                .collect(),
            order: (0..notes.len()).map(number).collect(),
            rows: Vec::new(),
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
            self.origins.push(Origin::Book);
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
        self.origins[at] = origin(note);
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
        self.rows.resize(self.order.len(), 0);
        for (row, &at) in self.order.iter().enumerate() {
            self.rows[at as usize] = number(row);
        }
        let mut lists = HashMap::<Place, Vec<u32>>::new();
        self.abouts.clear();
        self.packages.clear();
        for &number in &self.order {
            let at = number as usize;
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
            for scope in [Scope::All, own]
                .into_iter()
                .chain(used.then_some(Scope::Uses))
            {
                for section in [Section::All, section] {
                    lists.entry((scope, section)).or_default().push(number);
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

    pub fn count(&self, scope: Scope, section: Section) -> usize {
        self.lists
            .get(&(scope, section))
            .map_or(0, |notes| notes.len())
    }

    pub fn choices(&self, scope: Scope) -> Arc<Choices> {
        let mut known = self.choices.lock().unwrap();
        let count = || {
            let notes = self.place((scope, Section::All));
            let facets = notes
                .iter()
                .filter_map(|&at| self.facets[at as usize].as_ref());
            Arc::new(splat::content::creature_filter::choices(facets))
        };
        Arc::clone(known.entry(scope).or_insert_with(count))
    }

    pub(super) fn facets(&self, at: usize) -> Option<&Facets> {
        self.facets[at].as_ref()
    }

    /// The value of a note in each column.
    pub fn cells(&self, loaded: &Loaded, at: usize, columns: &[Fact]) -> Vec<String> {
        let entry = loaded.notes[at].entry.as_ref();
        let cell = |entry| {
            let fact = move |fact: &Fact| fact.cell(entry, self.facets(at));
            columns.iter().map(fact).collect()
        };
        entry.map(cell).unwrap_or_default()
    }

    /// The same rows in another order. A note without the fact comes last in both directions.
    pub fn sorted(&self, loaded: &Loaded, found: Found, sort: Sort) -> Found {
        if sort == Sort::default() {
            return found;
        }
        let rank = |at: usize| match sort.by {
            None => Some((self.rows[at] as usize, String::new())),
            Some(fact) => fact.rank(loaded.notes[at].entry.as_ref()?, self.facets(at)?),
        };
        let rows = found.notes.iter().map(|&number| {
            let at = number as usize;
            (rank(at), self.rows[at], number)
        });
        let mut rows: Vec<_> = rows.collect();
        rows.sort_unstable_by(|(a, a_row, _), (b, b_row, _)| {
            let order = match (a, b) {
                (Some(a), Some(b)) if sort.down => b.cmp(a),
                (Some(a), Some(b)) => a.cmp(b),
                _ => b.is_some().cmp(&a.is_some()),
            };
            order.then(a_row.cmp(b_row))
        });
        let notes: Arc<[u32]> = rows.into_iter().map(|(.., number)| number).collect();
        let rows = self.rows_of(&notes);
        Found {
            notes,
            rows,
            ..found
        }
    }

    /// The list of all kinds in groups: what the DM opened last, what the campaign made, then the
    /// kinds. Each note has one row.
    pub fn grouped(&self, scope: Scope, recent: impl Iterator<Item = usize>) -> Found {
        let all = self.place((scope, Section::All));
        let recent = recent.filter(|&at| self.row_in(&all, at).is_some());
        let own = match scope {
            Scope::Uses | Scope::All => self.place((Scope::Campaign, Section::All)),
            _ => Arc::default(),
        };
        // World and Encounters have a page of their own.
        let other = [Section::World, Section::Encounters, Section::Unreadable];
        let own = own.iter().copied();
        let own = own.filter(|&at| !other.contains(&self.sections[at as usize]));
        let mut groups = vec![
            (
                "Recent",
                (scope, Section::All),
                recent.map(number).collect(),
            ),
            (
                super::MADE_HERE,
                (Scope::Campaign, Section::All),
                own.collect::<Vec<_>>(),
            ),
        ];
        let kinds = Section::GROUPS.iter().flat_map(|(_, kinds)| *kinds);
        for &kind in kinds.filter(|kind| **kind != Section::All) {
            let place = (scope, kind);
            groups.push((kind.label(), place, self.place(place).to_vec()));
        }
        let mut listed = vec![false; self.order.len()];
        let (mut notes, mut headings) = (Vec::new(), Vec::new());
        for (words, place, mut group) in groups {
            group.retain(|&at| !std::mem::replace(&mut listed[at as usize], true));
            if !group.is_empty() {
                headings.push((notes.len(), words, place));
                notes.push(HEADING);
                notes.extend(group);
            }
        }
        let len = notes.len();
        Found {
            headings,
            ..self.found(notes.into(), Vec::new(), len)
        }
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

    /// The row of each note in a list.
    fn rows_of(&self, list: &[u32]) -> Vec<Option<u32>> {
        let mut rows = vec![None; self.order.len()];
        let notes = list.iter().enumerate().filter(|(_, at)| **at != HEADING);
        for (row, &at) in notes {
            rows[at as usize] = Some(number(row));
        }
        rows
    }

    fn found(&self, notes: Arc<[u32]>, terms: Vec<String>, typo_from: usize) -> Found {
        Found {
            rows: self.rows_of(&notes),
            notes,
            headings: Vec::new(),
            excerpts: HashMap::new(),
            terms,
            typo_from,
            hidden: None,
            revision: self.revision,
        }
    }

    fn find_with_text(
        &self,
        loaded: &Loaded,
        place @ (scope, section): Place,
        query: &str,
        filter: &Filter,
        bodies: BodyHits,
    ) -> Found {
        let parsed = Query::parse(query);
        let searching = !parsed.words.is_empty() || parsed.names_facts();
        if !searching && filter.is_empty() {
            let list = self.place((scope, section));
            let len = list.len();
            return self.found(list, Vec::new(), len);
        }
        let (mut found, texts) = self.matches(loaded, place, &parsed, filter, bodies.clone());
        let hidden = searching.then(|| {
            let count = |place| self.count_others(loaded, place, &parsed, filter, &bodies);
            let kinds = match section {
                Section::All => 0,
                own => count((scope, Some(own))),
            };
            if found.is_empty() && kinds == 0 && scope != Scope::All {
                (HiddenBy::Sources, count((Scope::All, None)))
            } else {
                (HiddenBy::Kind, kinds)
            }
        });
        if parsed.words.is_empty() {
            found.sort_unstable_by_key(|&(_, _, row, _)| row);
        } else {
            found.sort_unstable();
        }
        let typo_from = found.iter().position(|(rank, ..)| rank.typo);
        let notes: Arc<[u32]> = found.into_iter().map(|(.., at)| at).collect();
        let terms = crate::matching::search_terms(&parsed.words, false);
        let typo_from = typo_from.unwrap_or(notes.len());
        Found {
            excerpts: texts.into_keys().map(|at| (at, OnceLock::new())).collect(),
            hidden: hidden.filter(|(_, count)| *count > 0),
            ..self.found(notes, terms, typo_from)
        }
    }

    fn row_in(&self, list: &[u32], at: usize) -> Option<usize> {
        let row = |&at: &u32| self.rows[at as usize];
        list.binary_search_by_key(&self.rows[at], row).ok()
    }

    fn accepts(&self, at: usize, parsed: &Query, filter: &Filter) -> bool {
        self.passes(at, filter) && parsed.accepts_facts(self.facets[at].as_ref())
    }

    pub fn passes(&self, at: usize, filter: &Filter) -> bool {
        let facets = self.facets[at].as_ref();
        filter.is_empty() || facets.is_some_and(|facets| filter.matches(facets))
    }

    /// The lists of the facts that the filter and the words ask for.
    fn fact_lists(&self, parsed: &Query, filter: &Filter) -> impl Iterator<Item = Postings<'_>> {
        let chosen = (!filter.is_empty()).then(|| self.facts.filter_candidates(filter));
        let named = self.facts.term_candidates(parsed);
        chosen.flatten().into_iter().chain(named)
    }

    /// How many notes match outside a kind. The lists and the indexes answer: a note is read only
    /// when it has the words apart from each other, or a word that is close to one of them.
    fn count_others(
        &self,
        loaded: &Loaded,
        (scope, own): (Scope, Option<Section>),
        parsed: &Query,
        filter: &Filter,
        bodies: &BodyHits,
    ) -> usize {
        let words = parsed.words.as_str();
        let kinds: Vec<_> = kinds_named(words).collect();
        let list = self.place((scope, Section::All));
        let counts = |&number: &u32, named: bool| {
            let at = number as usize;
            let kind = self.sections[at];
            Some(kind) != own
                && kinds.contains(&kind) == named
                && self.row_in(&list, at).is_some()
                && self.accepts(at, parsed, filter)
        };
        let facts = self.fact_lists(parsed, filter);
        let of_kinds = match facts.min_by_key(Postings::bound) {
            Some(facts) => facts.read().iter().filter(|at| counts(at, true)).count(),
            None => {
                let others = kinds.iter().filter(|kind| Some(**kind) != own);
                others.map(|&kind| self.count(scope, kind)).sum()
            }
        };
        if words.is_empty() {
            return of_kinds;
        }
        let together = self.words.containing([words], usize::MAX);
        let mut sure = together.unwrap_or_default();
        sure.extend(bodies.keys().map(|&at| number(at)));
        sure.sort_unstable();
        sure.dedup();
        let typed = Typed::new(words);
        let near = self.words.matching(&typed, true, usize::MAX);
        let mut near = near.unwrap_or_default();
        near.retain(|at| {
            let facets = self.facets[*at as usize].as_ref();
            let rank = || loaded.notes[*at as usize].search_rank(parsed, &typed, facets);
            sure.binary_search(at).is_err() && counts(at, false) && rank().is_some()
        });
        of_kinds + sure.iter().filter(|at| counts(at, false)).count() + near.len()
    }

    /// The matches in a list, in no order, and the ones that only the text of the note holds.
    fn matches(
        &self,
        loaded: &Loaded,
        place: Place,
        parsed: &Query,
        filter: &Filter,
        mut bodies: BodyHits,
    ) -> (Vec<Match>, BodyHits) {
        let typed = Typed::new(&parsed.words);
        let list = self.place(place);
        let mut sources = vec![Postings::one(&list)];
        sources.extend(self.fact_lists(parsed, filter));
        let smallest = Postings::narrowest(sources.into_iter().map(Some), |limit| {
            let mut found = self.words.matching(&typed, true, limit)?;
            for kind in kinds_named(&parsed.words) {
                if [Section::All, kind].contains(&place.1) {
                    found.extend_from_slice(&self.place((place.0, kind)));
                }
            }
            found.sort_unstable();
            found.dedup();
            (found.len() < limit).then_some(found)
        })
        .expect("the list is a source");
        let row = |at: usize| {
            let row = self.row_in(&list, at)?;
            self.accepts(at, parsed, filter).then(|| number(row))
        };
        let mut found: Vec<_> = smallest
            .iter()
            .filter_map(|&number| {
                let at = number as usize;
                let (row, facets) = (row(at)?, self.facets[at].as_ref());
                let rank = loaded.notes[at].search_rank(parsed, &typed, facets)?;
                let rank = bodies.remove(&at).map_or(rank, |body| rank.min(body));
                Some((rank, self.origins[at], row, number))
            })
            .collect();
        bodies.retain(|&at, rank| {
            let row = row(at);
            found.extend(row.map(|row| (*rank, self.origins[at], row, number(at))));
            row.is_some()
        });
        (found, bodies)
    }
}
