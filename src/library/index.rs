//! The Library's lists and its search. A changed note changes only its own words here.
use super::facts::{Fact, Sort};
use super::{Loaded, Note, Owner, Scope, Section};
use crate::design::memo::{Revised, Revision};
use crate::lookup::Origin;
use crate::lookup::filters::Kind;
use crate::matching::asked::Asked;
use crate::matching::shelf::{Answer, Shelf};
use crate::matching::{Postings, Rank, SearchIndex};
use crate::state_context::StateContext;
use splat::content::creature_filter::{Choices, Facet, Facets, FactIndex, Filter};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use uuid::Uuid;

/// A list: its scope and its section.
pub type Place = (Scope, Section);

pub(crate) fn searched_path(path: &str) -> String {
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

/// The line of a note: its name, then its file, its facts, its kind and its source.
fn texts(note: &Note, facets: Option<&Facets>, add: &mut dyn FnMut(&str)) {
    add(&note.name().to_lowercase());
    add(&searched_path(&note.path));
    let label = [note.section().label(), note.owner.source()];
    crate::lookup::fact_words(note.entry.as_ref(), facets, label, add);
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageCount {
    pub chosen: usize,
    pub needed: usize,
    pub total: usize,
}

/// The file of each note is the key of its row. The number of a note ends with its load.
#[derive(Clone, Default)]
pub struct Files {
    keys: imbl::Vector<Arc<str>>,
    notes: imbl::HashMap<Arc<str>, usize>,
}

impl Files {
    fn set(&mut self, at: usize, note: &Note) {
        let key: Arc<str> = format!("{:?}/{}", note.owner.key(), note.path).into();
        match self.keys.get(at) {
            Some(old) if *old == key => return,
            Some(old) => {
                self.notes.remove(old);
                self.keys.set(at, Arc::clone(&key));
            }
            None => self.keys.push_back(Arc::clone(&key)),
        }
        self.notes.insert(key, at);
    }

    pub fn key(&self, at: usize) -> Option<Arc<str>> {
        self.keys.get(at).cloned()
    }

    pub fn note(&self, key: &str) -> Option<usize> {
        self.notes.get(key).copied()
    }
}

#[derive(Clone)]
pub struct LibraryIndex {
    shelf: Shelf,
    files: Files,
    bodies: Arc<crate::body_search::Bodies>,
    // A save while a search runs copies the index, so the long lists share what did not change.
    facets: imbl::Vector<Option<Facets>>,
    sections: imbl::Vector<Section>,
    origins: imbl::Vector<Origin>,
    keys: imbl::Vector<Vec<(String, u64)>>,
    order: Arc<[u32]>,
    /// Where each note stands in `order`. Each list has this order, so a search finds a note in
    /// a list and reads no other row.
    rows: Arc<[u32]>,
    lists: HashMap<Place, Arc<[u32]>>,
    /// The notes of each scope that have a page of their own. Only a search shows them.
    paged: HashMap<Scope, Arc<[u32]>>,
    abouts: HashMap<Uuid, usize>,
    packages: HashMap<Uuid, PackageCount>,
    choices: Arc<Mutex<HashMap<Scope, Arc<Choices>>>>,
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
    /// Each note with its row, in the order of the notes. A search keeps only its matches.
    rows: Vec<(u32, u32)>,
    answer: Option<Answer>,
    /// The notes that have a part of the search only in their text.
    excerpts: HashMap<usize, OnceLock<Option<String>>>,
    typo_from: usize,
    /// How many matches the list leaves out. Other sources count only when its own have no match.
    pub hidden: Option<(HiddenBy, usize)>,
    /// The matches of a search in each kind of these sources.
    kinds: Option<HashMap<Section, usize>>,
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

    /// The matches of a search in one kind.
    pub fn in_kind(&self, kind: Section) -> Option<usize> {
        let kinds = self.kinds.as_ref()?;
        Some(match kind {
            Section::All => kinds.values().sum(),
            kind => kinds.get(&kind).copied().unwrap_or(0),
        })
    }

    /// How many rows are entries.
    pub fn entries(&self) -> usize {
        self.notes.len() - self.headings.len()
    }

    /// The first row that is an entry.
    pub fn first(&self) -> Option<usize> {
        (0..self.len()).find(|&row| self.note(row).is_some())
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

    /// The row after this note's row that the Library reads, or else the one before it.
    pub fn beside(&self, note: usize, reads: impl Fn(usize) -> bool) -> Option<usize> {
        let row = self.row_of(note)?;
        let rows = (row + 1..self.len()).chain((0..row).rev());
        rows.filter_map(|row| self.note(row)).find(|&at| reads(at))
    }

    /// Take the row of a deleted note away, with a heading that has no other row. The next read of
    /// the files makes the list again.
    pub fn remove(&mut self, note: usize) {
        let Some(at) = self.place_of(note) else {
            return;
        };
        let row = self.rows.remove(at).1 as usize;
        let heading = |row: usize| self.notes.get(row).is_none_or(|at| *at == HEADING);
        let alone = row > 0 && heading(row - 1) && heading(row + 1);
        let first = row - usize::from(alone);
        let gone = row + 1 - first;
        let mut notes = self.notes.to_vec();
        notes.drain(first..=row);
        self.notes = notes.into();
        self.headings.retain(|(at, ..)| !alone || *at != first);
        for (_, later) in &mut self.rows {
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
        Some(self.rows[self.place_of(note)?].1 as usize)
    }

    fn place_of(&self, note: usize) -> Option<usize> {
        self.rows
            .binary_search_by_key(&number(note), |(at, _)| *at)
            .ok()
    }

    /// These rows after a load, while the search has no new answer. `files`: those before the load.
    /// A file that is gone has no row. `open`: the open entry before and after. When its file has
    /// another name now, its row stays.
    pub fn after_load(
        &self,
        files: &Files,
        index: &LibraryIndex,
        open: Option<(usize, usize)>,
    ) -> Self {
        let is_new = |at: usize| Some(files.note(&index.files.key(at)?).is_none());
        let open = open.filter(|&(_, new)| is_new(new) == Some(true));
        let now = |at: usize| match open {
            Some((old, new)) if old == at => Some(new),
            _ => index.files.note(&files.key(at)?),
        };
        let kept = |&at: &u32| Some(number(now(at as usize)?));
        let sure = self.notes.iter().take(self.typo_from);
        let typo_from = sure.filter_map(kept).count();
        let notes = self.notes.iter().filter_map(kept).collect();
        let excerpts = self.excerpts.iter();
        let excerpts = excerpts.filter_map(|(at, words)| Some((now(*at)?, words.clone())));
        Self {
            excerpts: excerpts.collect(),
            hidden: self.hidden,
            kinds: self.kinds.clone(),
            revision: self.revision,
            ..index.found(notes, None, typo_from)
        }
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
                let terms = self.answer.as_ref()?.text_words(number(at));
                let reading = entry.reading().ok().flatten();
                let words = crate::lookup::Item::entry_match_line(entry, reading.as_ref(), &terms)?;
                let hit = crate::matching::first_found(&words, &terms)?;
                Some(crate::matching::cut_around(&words, hit.start, 42))
            })
            .as_deref()
    }

    /// The fact that the search found, when the name does not hold the words.
    pub fn matched_fact(&self, loaded: &Loaded, at: usize) -> Option<(&'static str, String)> {
        let terms = self.answer.as_ref()?.words(number(at));
        let found = |text: &str| crate::matching::first_found(text, &terms).is_some();
        if found(loaded.notes[at].name()) {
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

/// What a search asks: the words, the list, its filter and the version of the notes.
type Question = (Revision, Place, String, Filter);

/// The search of a page. With many notes it runs off the frame, one at a time.
#[derive(Default)]
pub struct Search {
    waits: Option<(Arc<Question>, mpsc::Receiver<Option<Found>>)>,
    one_at_a_time: Arc<Mutex<()>>,
    /// Test only: each search runs beside the frame, and its answer waits.
    #[cfg(any(test, feature = "test-support"))]
    pub held: bool,
}

impl Search {
    pub fn busy(&self) -> bool {
        self.waits.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some((_, answer)) = self.waits.as_mut().filter(|_| !self.held) {
            crate::state_context::wait_for_answer(answer);
        }
    }

    fn held(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        return self.held;
        #[cfg(not(any(test, feature = "test-support")))]
        false
    }

    /// The rows for a search. None while the old rows stay (`keep`) until the new ones are there.
    /// Without old rows, the names and facts answer first.
    pub fn find(
        &mut self,
        ctx: Option<&StateContext>,
        index: &Arc<LibraryIndex>,
        place: Place,
        query: &str,
        filter: &Filter,
        keep: bool,
    ) -> Option<Found> {
        let many = index.order.len() > crate::body_search::INLINE_LIMIT
            || index.bodies.has_edits()
            || self.held();
        let Some(ctx) = ctx.filter(|_| many && !query.is_empty()) else {
            self.waits = None;
            return Some(index.find(place, query, filter));
        };
        let asked = (index.revision, place, query.to_owned(), filter.clone());
        if let Some((question, answer)) = &self.waits
            && **question == asked
        {
            let answer = match self.held() {
                true => Err(mpsc::TryRecvError::Empty),
                false => answer.try_recv(),
            };
            if !matches!(answer, Err(mpsc::TryRecvError::Empty)) {
                self.waits = None;
                return answer.ok().flatten();
            }
        } else {
            let question = Arc::new(asked);
            // A search whose words were dropped before its turn does no work.
            let wanted = Arc::downgrade(&question);
            let (index, turn) = (Arc::clone(index), Arc::clone(&self.one_at_a_time));
            let answer = ctx.background(move || {
                let _turn = turn.lock().unwrap();
                let question = wanted.upgrade()?;
                let (_, place, query, filter) = &*question;
                Some(index.find(*place, query, filter))
            });
            self.waits = Some((question, answer));
        }
        (!keep).then(|| index.find_in(place, query, filter, false))
    }
}

fn rows_of(list: &[u32]) -> Vec<(u32, u32)> {
    let rows = list.iter().enumerate().filter(|(_, at)| **at != HEADING);
    let mut rows: Vec<_> = rows.map(|(row, &at)| (at, number(row))).collect();
    rows.sort_unstable();
    rows
}

impl LibraryIndex {
    pub(super) fn new(loaded: &Loaded) -> Self {
        let notes = &loaded.notes;
        let facets: imbl::Vector<_> = notes
            .iter()
            .map(|note| note.entry.as_ref().and_then(Facets::of))
            .collect();
        let bodies = notes
            .iter()
            .enumerate()
            .filter_map(|(at, note)| Some((at, note.owner.root(), note.entry.as_ref()?)));
        let facts = facets.iter().enumerate();
        let mut files = Files::default();
        for (at, note) in notes.iter().enumerate() {
            files.set(at, note);
        }
        let mut index = Self {
            files,
            shelf: Shelf {
                lines: SearchIndex::new(notes.len(), |at, add| {
                    texts(&notes[at], facets[at].as_ref(), add);
                }),
                facts: FactIndex::new(facts.filter_map(|(at, f)| Some((number(at), f.as_ref()?)))),
            },
            bodies: Arc::new(crate::body_search::Bodies::new(bodies)),
            facets,
            sections: notes.iter().map(Note::section).collect(),
            origins: notes.iter().map(origin).collect(),
            keys: notes
                .iter()
                .map(|note| super::natural_key(note.name()))
                .collect(),
            order: Arc::default(),
            rows: Arc::default(),
            lists: HashMap::new(),
            paged: HashMap::new(),
            abouts: HashMap::new(),
            packages: HashMap::new(),
            choices: Arc::default(),
            revision: Revised::new(()).revision(),
        };
        index.list(loaded);
        index
    }

    /// Follow a changed or added note. `moved`: it can be in other lists now, or at another row.
    pub(super) fn follow(&mut self, loaded: &Loaded, at: usize, moved: bool) {
        let note = &loaded.notes[at];
        if at == self.facets.len() {
            self.facets.push_back(None);
            self.sections.push_back(Section::All);
            self.origins.push_back(Origin::Book);
            self.keys.push_back(Vec::new());
        }
        self.files.set(at, note);
        let facets = note.entry.as_ref().and_then(Facets::of);
        let lines = &mut self.shelf.lines;
        lines.replace(at, |add| texts(note, facets.as_ref(), add));
        Arc::make_mut(&mut self.bodies).change(at, note.entry.as_ref());
        let old = self.facets[at].as_ref();
        self.shelf.facts.apply(number(at), old, facets.as_ref());
        self.facets[at] = facets;
        self.origins[at] = origin(note);
        self.choices = Arc::default();
        if moved {
            self.sections[at] = note.section();
            self.keys[at] = super::natural_key(note.name());
            self.list(loaded);
        }
        self.revision = Revised::new(()).revision();
    }

    /// The source of these notes has another name.
    pub(super) fn follow_source(&mut self, notes: &[Note], package: Uuid) {
        for (at, note) in notes.iter().enumerate() {
            if note.owner.package_id() == Some(package) {
                let lines = &mut self.shelf.lines;
                lines.replace(at, |add| texts(note, self.facets[at].as_ref(), add));
            }
        }
        self.revision = Revised::new(()).revision();
    }

    fn list(&mut self, loaded: &Loaded) {
        let keys: Vec<_> = self.keys.iter().collect();
        let mut order = self.order.to_vec();
        order.extend((order.len()..keys.len()).map(number));
        order.sort_by(|&a, &b| (keys[a as usize], a).cmp(&(keys[b as usize], b)));
        let mut rows = vec![0; order.len()];
        for (row, &at) in order.iter().enumerate() {
            rows[at as usize] = number(row);
        }
        (self.order, self.rows) = (order.into(), rows.into());
        let mut lists = HashMap::<Place, Vec<u32>>::new();
        let mut paged = HashMap::<Scope, Vec<u32>>::new();
        self.abouts.clear();
        self.packages.clear();
        for &number in self.order.iter() {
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
                if note.has_own_page() {
                    paged.entry(scope).or_default().push(number);
                    continue;
                }
                for section in [Section::All, section] {
                    lists.entry((scope, section)).or_default().push(number);
                }
            }
        }
        self.lists = lists
            .into_iter()
            .map(|(place, notes)| (place, notes.into()))
            .collect();
        let paged = paged.into_iter();
        self.paged = paged.map(|(scope, notes)| (scope, notes.into())).collect();
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn files(&self) -> Files {
        self.files.clone()
    }

    fn place(&self, place: Place) -> Arc<[u32]> {
        self.lists.get(&place).cloned().unwrap_or_default()
    }

    fn paged(&self, scope: Scope) -> Arc<[u32]> {
        self.paged.get(&scope).cloned().unwrap_or_default()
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
        Found {
            rows: rows_of(&notes),
            notes,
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
        let own = own.iter().copied();
        let own = own.filter(|&at| self.sections[at as usize] != Section::Unreadable);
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
            ..self.found(notes.into(), None, len)
        }
    }

    /// The manifest of a package.
    pub fn about(&self, package: Uuid) -> Option<usize> {
        self.abouts.get(&package).copied()
    }

    pub fn package_count(&self, package: Uuid) -> Option<PackageCount> {
        self.packages.get(&package).copied()
    }

    pub fn find(&self, place: Place, query: &str, filter: &Filter) -> Found {
        self.find_in(place, query, filter, true)
    }

    fn find_in(&self, (scope, section): Place, query: &str, filter: &Filter, text: bool) -> Found {
        let (query, kinds) = Kind::taken(query);
        let asked = Asked::read(&query);
        let words = asked.has_words();
        let by_name = asked.facts.names_facts() || !kinds.is_empty();
        let list = self.place((scope, section));
        if !words && !by_name && filter.is_empty() {
            let len = list.len();
            return self.found(list, None, len);
        }
        let facts = asked.facts.clone();
        let accepts = |list: &[u32], at: usize| {
            let kind = Kind::Entry(self.sections[at]);
            self.row_in(list, at).is_some()
                && kinds.iter().all(|asked| *asked == kind)
                && self.passes(at, filter)
                && facts.accepts_facts(self.facets[at].as_ref())
        };
        let answer = words.then(|| match text {
            true => self.shelf.search(asked, &*self.bodies),
            false => self.shelf.search(asked, &()),
        });
        // Words find the notes of each source. Facts alone read the shortest list, which can be
        // the notes of one source or of one kind.
        let candidates_in = |list: &[u32]| -> Vec<u32> {
            if let Some(answer) = &answer {
                return answer.found().collect();
            }
            let lists = [
                Some(Postings::one(list)),
                self.shelf.facts.filter_candidates(filter),
                self.shelf.facts.term_candidates(&facts),
            ];
            let shortest = Postings::narrowest(lists, |_| None);
            shortest.expect("the list is a source").into_owned()
        };
        let candidates_of = |scope| {
            let section = match kinds.first() {
                Some(Kind::Entry(section)) => *section,
                _ => Section::All,
            };
            candidates_in(&self.place((scope, section)))
        };
        let matches = |list: &[u32], candidates: &[u32]| -> Vec<u32> {
            let candidates = candidates.iter().copied();
            let own = candidates.filter(|&at| accepts(list, at as usize));
            own.collect()
        };
        // The notes with a page of their own are in no section, so only the sum has them.
        let paged = |scope| {
            let paged = self.paged(scope);
            matches(&paged, &candidates_in(&paged))
        };
        let in_kinds = |scope, candidates: &[u32]| {
            let mut counts = HashMap::from([(Section::All, paged(scope).len())]);
            for at in matches(&self.place((scope, Section::All)), candidates) {
                *counts.entry(self.sections[at as usize]).or_default() += 1;
            }
            counts
        };
        let searching = words || by_name;
        let candidates = candidates_of(scope);
        let mut shown = matches(&list, &candidates);
        if searching && section == Section::All {
            shown.extend(paged(scope));
        }
        let ranked = shown.into_iter().map(|note| {
            let at = note as usize;
            let (rank, origin) = match &answer {
                Some(answer) => {
                    let flat = self.sections[at] == Section::Creatures;
                    (self.shelf.rank(answer, note, flat), self.origins[at])
                }
                None => (Rank::typed(0), Origin::Own),
            };
            (rank, origin, self.rows[at], note)
        });
        let mut found: Vec<_> = ranked.collect();
        found.sort_unstable();
        let kinds = searching.then(|| in_kinds(scope, &candidates));
        let hidden = kinds.as_ref().map(|kinds| {
            let others = kinds.values().sum::<usize>() - found.len();
            if found.is_empty() && others == 0 && scope != Scope::All {
                let all = in_kinds(Scope::All, &candidates_of(Scope::All));
                (HiddenBy::Sources, all.values().sum())
            } else {
                (HiddenBy::Kind, others)
            }
        });
        let typo_from = found.iter().position(|(rank, ..)| rank.typo);
        let notes: Arc<[u32]> = found.iter().map(|&(.., at)| at).collect();
        let excerpts = answer.iter().flat_map(|answer| {
            let from_text = notes.iter().filter(|at| answer.from_text(**at));
            from_text.map(|&at| (at as usize, OnceLock::new()))
        });
        Found {
            excerpts: excerpts.collect(),
            hidden: hidden.filter(|(_, count)| *count > 0),
            kinds,
            typo_from: typo_from.unwrap_or(notes.len()),
            ..self.found(notes, answer, 0)
        }
    }

    fn found(&self, notes: Arc<[u32]>, answer: Option<Answer>, typo_from: usize) -> Found {
        Found {
            rows: rows_of(&notes),
            notes,
            headings: Vec::new(),
            answer,
            excerpts: HashMap::new(),
            typo_from,
            hidden: None,
            kinds: None,
            revision: self.revision,
        }
    }

    fn row_in(&self, list: &[u32], at: usize) -> Option<usize> {
        let row = |&at: &u32| self.rows[at as usize];
        list.binary_search_by_key(&self.rows[at], row).ok()
    }

    pub fn passes(&self, at: usize, filter: &Filter) -> bool {
        let facets = self.facets[at].as_ref();
        filter.is_empty() || facets.is_some_and(|facets| filter.matches(facets))
    }
}
