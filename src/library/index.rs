//! The Library's lists and its search. A changed note changes only its own words here.
use super::facts::{Fact, Sort};
use super::{Loaded, Note, Owner, Scope, Section};
use crate::design::memo::{Revised, Revision};
use crate::lookup::Origin;
use crate::lookup::filters::Kind;
use crate::matching::SearchIndex;
use crate::matching::asked::Asked;
use crate::matching::order::{Order, Ordered};
use crate::matching::shelf::{Answer, RoaringBitmap, Shelf};
use crate::state_context::StateContext;
use splat::content::creature_filter::{Choices, Facet, Facets, FactIndex, Filter};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, mpsc};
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
    origins: BTreeMap<Origin, RoaringBitmap>,
    groups: Arc<Groups>,
    keys: imbl::Vector<Vec<(String, u64)>>,
    order: Arc<[u32]>,
    /// Where each note stands in `order`. Each list has this order, so a search finds a note in
    /// a list and reads no other row.
    rows: Arc<[u32]>,
    lists: HashMap<Place, Arc<[u32]>>,
    abouts: HashMap<Uuid, usize>,
    packages: HashMap<Uuid, PackageCount>,
    choices: Arc<Mutex<HashMap<Scope, Arc<Choices>>>>,
    revision: Revision,
}

/// The sets a search intersects to count a scope or kind, kept with the list.
#[derive(Default)]
struct Groups {
    names: Order,
    scopes: HashMap<Scope, RoaringBitmap>,
    kinds: HashMap<Section, RoaringBitmap>,
    /// Notes with a page of their own only appear in a search of all kinds.
    paged: RoaringBitmap,
}

/// The number of a row that is a heading.
const HEADING: u32 = u32::MAX;

type Excerpts = HashMap<usize, Option<(String, std::ops::Range<usize>)>>;

/// A search reads the note contents. The unfiltered All list reads only the
/// groups and their order, which `LibraryIndex::list` replaces together.
#[derive(Clone)]
enum Basis {
    Search(Revision),
    Grouped(Arc<Groups>),
}

/// The rows of a list or a search.
#[derive(Clone)]
pub struct Found {
    rows: Rows,
    /// The rows that are headings, with their words and what the rows under them have in common.
    headings: Vec<(usize, &'static str, Place)>,
    answer: Option<Answer>,
    /// The notes that have a part of the search only in their text.
    excerpts: Arc<Mutex<Excerpts>>,
    typo_from: usize,
    /// How many matches the list leaves out. Other sources count only when its own have no match.
    pub hidden: Option<(HiddenBy, usize)>,
    /// The matches of a search in each kind of these sources.
    kinds: Option<HashMap<Section, usize>>,
    basis: Basis,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HiddenBy {
    Kind,
    Sources,
}

impl Found {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
        self.len() - self.headings.len()
    }

    /// The first row that is an entry.
    pub fn first(&self) -> Option<usize> {
        (0..self.len()).find(|&row| self.note(row).is_some())
    }

    pub fn note(&self, row: usize) -> Option<usize> {
        let at = self.rows.get(row)?;
        (at != HEADING).then_some(at as usize)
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
        let Some(row) = self.row_of(note) else { return };
        if let Rows::Search { groups, shown } = &mut self.rows {
            // A retained copy still has the old row numbers.
            *shown = Arc::default();
            for group in groups {
                group.remove(number(note));
            }
            self.typo_from -= usize::from(row < self.typo_from);
            return;
        }
        let alone = row > 0 && self.note(row - 1).is_none() && self.note(row + 1).is_none();
        let first = row - usize::from(alone);
        let gone = row + 1 - first;
        let keep = (0..first).chain(row + 1..self.len());
        self.rows = Rows::list(keep.filter_map(|row| self.rows.get(row)).collect());
        self.headings.retain(|(at, ..)| !alone || *at != first);
        for (later, ..) in &mut self.headings {
            *later -= if *later > row { gone } else { 0 };
        }
        self.typo_from -= if self.typo_from > row { gone } else { 0 };
    }

    pub fn row_of(&self, note: usize) -> Option<usize> {
        self.rows.row_of(number(note))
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
        // An insertion or deletion shifts a run of files together. Check the key at
        // that offset before looking it up again in the map.
        let mut shift = 0;
        let mut now = |at: usize| match open {
            Some((old, new)) if old == at => Some(new),
            _ => {
                let key = files.keys.get(at)?;
                let guess = at.checked_add_signed(shift);
                let same = guess.filter(|&n| index.files.keys.get(n) == Some(key));
                let new = same.or_else(|| index.files.note(key))?;
                shift = new as isize - at as isize;
                Some(new)
            }
        };
        let mut typo_from = 0;
        let kept = |(row, at): (usize, u32)| {
            let new = now(at as usize)?;
            typo_from += usize::from(row < self.typo_from);
            Some(number(new))
        };
        let notes = self.rows.entries().enumerate().filter_map(kept).collect();
        let excerpts = self.excerpts.lock().unwrap();
        let excerpts = excerpts
            .iter()
            .filter_map(|(at, words)| Some((now(*at)?, words.clone())));
        Self {
            excerpts: Arc::new(Mutex::new(excerpts.collect())),
            hidden: self.hidden,
            kinds: self.kinds.clone(),
            basis: self.basis.clone(),
            ..index.found(Rows::list(notes), None, typo_from)
        }
    }

    /// The first row that only a close name brought in.
    pub fn typo_from(&self) -> usize {
        self.typo_from
    }

    pub fn of(&self, index: &LibraryIndex) -> bool {
        match &self.basis {
            Basis::Search(revision) => *revision == index.revision,
            Basis::Grouped(groups) => Arc::ptr_eq(groups, &index.groups),
        }
    }

    /// The words of the body that the search found. Only the rows that
    /// have been on screen can keep an excerpt.
    pub fn excerpt(&self, at: usize, note: &Note) -> Option<(String, std::ops::Range<usize>)> {
        let mut excerpts = self.excerpts.lock().unwrap();
        let Some(answer) = &self.answer else {
            return excerpts.get(&at)?.clone();
        };
        if !answer.from_text(number(at)) {
            return None;
        }
        let read = || {
            let entry = note.entry.as_ref()?;
            let terms = answer.text_words(number(at));
            let reading = entry.reading().ok().flatten();
            let words = crate::lookup::Item::entry_match_line(entry, reading.as_ref(), &terms)?;
            let hit = crate::matching::first_found(&words, &terms)?;
            Some((words, hit))
        };
        excerpts.entry(at).or_insert_with(read).clone()
    }

    /// The fact that the search found, when the name does not hold the words.
    pub fn matched_fact(
        &self,
        loaded: &Loaded,
        at: usize,
    ) -> Option<(&'static str, String, std::ops::Range<usize>)> {
        let terms = self.answer.as_ref()?.words(number(at));
        let found = |text: &str| crate::matching::first_found(text, &terms);
        if found(loaded.notes[at].name()).is_some() {
            return None;
        }
        let facts = loaded.index().facets[at].as_ref()?;
        Facet::ALL.into_iter().find_map(|facet| {
            facts.values(facet).find_map(|value| {
                let hit = found(value)?;
                Some((facet.label(), value.to_owned(), hit))
            })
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
            let answer = ctx.background_search(move || {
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

#[derive(Clone)]
enum Rows {
    List {
        notes: Arc<[u32]>,
        rows: Vec<(u32, u32)>,
    },
    Search {
        groups: Vec<Ordered>,
        /// The list, keyboard and reader can ask for the same row many times.
        shown: Arc<Mutex<HashMap<usize, u32>>>,
    },
}

impl Rows {
    fn list(notes: Arc<[u32]>) -> Self {
        let rows = notes.iter().enumerate().filter(|(_, at)| **at != HEADING);
        let mut rows: Vec<_> = rows
            .map(|(row, &at)| {
                #[cfg(any(test, feature = "test-support"))]
                crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
                (at, number(row))
            })
            .collect();
        rows.sort_unstable();
        Self::List { notes, rows }
    }

    fn len(&self) -> usize {
        match self {
            Self::List { notes, .. } => notes.len(),
            Self::Search { groups, .. } => groups.iter().map(Ordered::len).sum(),
        }
    }

    /// A sort or a reload reads every entry in order. Only a visible row needs the cache.
    fn entries(&self) -> impl Iterator<Item = u32> {
        let (list, groups): (&[u32], &[Ordered]) = match self {
            Self::List { notes, .. } => (notes, &[]),
            Self::Search { groups, .. } => (&[], groups),
        };
        let listed = list.iter().copied().filter(|&at| at != HEADING);
        listed.chain(groups.iter().flat_map(Ordered::numbers))
    }

    fn get(&self, row: usize) -> Option<u32> {
        match self {
            Self::List { notes, .. } => notes.get(row).copied(),
            Self::Search { groups, shown } => {
                let mut shown = shown.lock().unwrap();
                if let Some(&at) = shown.get(&row) {
                    return Some(at);
                }
                let mut offset = row;
                for group in groups {
                    if offset < group.len() {
                        let at = group.get(offset)?;
                        // More than two full 4K windows of the shortest rows.
                        if shown.len() >= 256 {
                            shown.clear();
                        }
                        shown.insert(row, at);
                        return Some(at);
                    }
                    offset -= group.len();
                }
                None
            }
        }
    }

    fn row_of(&self, note: u32) -> Option<usize> {
        match self {
            Self::List { rows, .. } => {
                let at = rows.binary_search_by_key(&note, |(at, _)| *at).ok()?;
                Some(rows[at].1 as usize)
            }
            Self::Search { groups, .. } => {
                let mut before = 0;
                for group in groups {
                    if let Some(row) = group.row_of(note) {
                        return Some(before + row);
                    }
                    before += group.len();
                }
                None
            }
        }
    }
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
                lines: SearchIndex::for_lines(notes.len(), |at, add| {
                    texts(&notes[at], facets[at].as_ref(), add);
                }),
                facts: FactIndex::new(facts.filter_map(|(at, f)| Some((number(at), f.as_ref()?)))),
            },
            bodies: Arc::new(crate::body_search::Bodies::new(bodies)),
            facets,
            sections: notes.iter().map(Note::section).collect(),
            origins: BTreeMap::new(),
            groups: Arc::default(),
            keys: notes
                .iter()
                .map(|note| super::natural_key(note.name()))
                .collect(),
            order: Arc::default(),
            rows: Arc::default(),
            lists: HashMap::new(),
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
            self.keys.push_back(Vec::new());
        }
        self.files.set(at, note);
        let facets = note.entry.as_ref().and_then(Facets::of);
        let lines = &mut self.shelf.lines;
        lines.replace(at, |add| texts(note, facets.as_ref(), add));
        Arc::make_mut(&mut self.bodies).change(at, note.entry.as_ref());
        let old = self.facets[at].as_ref();
        if moved || old != facets.as_ref() {
            self.choices = Arc::default();
        }
        self.shelf.facts.apply(number(at), old, facets.as_ref());
        self.facets[at] = facets;
        for places in self.origins.values_mut() {
            places.remove(number(at));
        }
        self.origins
            .entry(origin(note))
            .or_default()
            .insert(number(at));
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
        let mut groups = Groups {
            names: Order::of(order.iter().copied()),
            ..Default::default()
        };
        (self.order, self.rows) = (order.into(), rows.into());
        let mut lists = HashMap::<Place, Vec<u32>>::new();
        self.origins.clear();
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
            self.origins.entry(origin(note)).or_default().insert(number);
            groups.kinds.entry(section).or_default().insert(number);
            for scope in [Scope::All, own]
                .into_iter()
                .chain(used.then_some(Scope::Uses))
            {
                groups.scopes.entry(scope).or_default().insert(number);
                if note.has_own_page() {
                    groups.paged.insert(number);
                    continue;
                }
                for section in [Section::All, section] {
                    lists.entry((scope, section)).or_default().push(number);
                }
            }
        }
        self.groups = Arc::new(groups);
        self.lists = lists
            .into_iter()
            .map(|(place, notes)| (place, notes.into()))
            .collect();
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
    pub fn cells(&self, loaded: &Loaded, at: usize, columns: &[Fact]) -> Vec<Option<String>> {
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
        let rows = found.rows.entries().map(|number| {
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
            rows: Rows::list(notes),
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
            basis: Basis::Grouped(self.groups.clone()),
            ..self.found(Rows::list(notes.into()), None, len)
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
        let restriction = self.shelf.facts.matching(filter, &asked.facts);
        let answer = words.then(|| match text {
            true => self.shelf.search(asked, &*self.bodies),
            false => self.shelf.search(asked, &()),
        });
        let groups = &self.groups;
        let empty = RoaringBitmap::new();
        let in_scope = |scope| groups.scopes.get(&scope).unwrap_or(&empty);
        let in_kind = |section| groups.kinds.get(&section).unwrap_or(&empty);
        let mut matches = match &answer {
            Some(answer) => &answer.typed | &answer.close,
            None => in_scope(Scope::All).clone(),
        };
        for kind in kinds {
            match kind {
                Kind::Entry(section) => matches &= in_kind(section),
                _ => matches.clear(),
            }
        }
        if let Some(restriction) = restriction {
            matches &= restriction;
        }
        // The notes with their own page count in the total only. They
        // appear in a search of all kinds and not in a plain list.
        let searching = words || by_name;
        let mut shown = &matches & in_scope(scope);
        let kinds = searching.then(|| {
            let mut counts =
                HashMap::from([(Section::All, shown.intersection_len(&groups.paged) as usize)]);
            let listed = &shown - &groups.paged;
            for (&section, of) in &groups.kinds {
                counts.insert(section, listed.intersection_len(of) as usize);
            }
            counts
        });
        if section != Section::All || !searching {
            shown -= &groups.paged;
        }
        if section != Section::All {
            shown &= in_kind(section);
        }
        let hidden = kinds.as_ref().map(|kinds| {
            let others = kinds.values().sum::<usize>() - shown.len() as usize;
            if shown.is_empty() && others == 0 && scope != Scope::All {
                let all = matches.intersection_len(in_scope(Scope::All));
                (HiddenBy::Sources, all as usize)
            } else {
                (HiddenBy::Kind, others)
            }
        });
        let mut typo_from = shown.len() as usize;
        let mut rows = Vec::new();
        if let Some(answer) = &answer {
            let flat = in_kind(Section::Creatures);
            typo_from = shown.intersection_len(&answer.typed) as usize;
            for group in self.shelf.ranks(answer, shown, flat).into_values() {
                for origin in self.origins.values() {
                    let same = &group & origin;
                    if !same.is_empty() {
                        rows.push(groups.names.select(same));
                    }
                }
            }
        } else {
            rows.push(groups.names.select(shown));
        }
        let rows = Rows::Search {
            groups: rows,
            shown: Arc::default(),
        };
        Found {
            hidden: hidden.filter(|(_, count)| *count > 0),
            kinds,
            ..self.found(rows, answer, typo_from)
        }
    }

    fn found(&self, rows: Rows, answer: Option<Answer>, typo_from: usize) -> Found {
        Found {
            rows,
            headings: Vec::new(),
            answer,
            excerpts: Arc::default(),
            typo_from,
            hidden: None,
            kinds: None,
            basis: Basis::Search(self.revision),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::matching::POSTINGS_READ;

    #[test]
    fn a_common_name_needs_only_the_shown_rows_in_the_library() {
        let costs = [25_000, 100_000].map(|size| {
            let notes = (0..size).map(|at| {
                let name = format!("Mimic meeting {at}");
                let mut entry =
                    crate::world::note_entry(&format!("{name}.md"), &name, String::new());
                entry.kind = "rule".to_owned();
                Note::from_entry(entry, String::new(), Owner::Builtin)
            });
            let loaded = Loaded::new(notes.collect());
            let index = loaded.index();
            index.find((Scope::All, Section::All), "dragon", &Filter::default());
            [
                "m",
                "mi",
                "mimic",
                "mimic m",
                "mimic me",
                "meeting mi",
                "mimci",
                "mimci m",
                "meetign mi",
            ]
            .map(|words| {
                POSTINGS_READ.set(0);
                let before = entry_work_done();
                let started = std::time::Instant::now();
                let found = index.find((Scope::All, Section::All), words, &Filter::default());
                assert_eq!(found.len(), size);
                let typo = words.starts_with("mimci") || words.starts_with("meetign");
                assert_eq!(found.typo_from(), if typo { 0 } else { size });
                assert_eq!(found.entries(), size);
                assert_eq!(found.in_kind(Section::All), Some(size));
                assert_eq!(found.hidden.map(|(_, count)| count), None);
                for row in (0..8).chain(size - 8..size) {
                    assert_eq!(found.note(row), Some(row));
                    assert_eq!(found.row_of(row), Some(row));
                }
                let elapsed = started.elapsed();
                let selected = entry_work_done()[EntryWork::SearchRow as usize];
                for row in (0..8).chain(size - 8..size) {
                    assert_eq!(found.note(row), Some(row));
                }
                assert_eq!(
                    entry_work_done()[EntryWork::SearchRow as usize],
                    selected,
                    "drawing the same Library rows again must reuse the selected notes"
                );
                let work =
                    |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
                let cost = (
                    work(EntryWork::Rank),
                    work(EntryWork::SearchRow),
                    POSTINGS_READ.get(),
                );
                eprintln!("Library {size} {words}: {cost:?} in {elapsed:?}");
                cost
            })
        });
        assert!(
            costs
                .iter()
                .flatten()
                .all(|&(ranks, rows, places)| ranks <= 32
                    && (1..=32).contains(&rows)
                    && places <= 64),
            "ranks, rows and visits at 25,000 and 100,000 notes: {costs:?}"
        );
    }

    #[test]
    fn searches_keep_the_order_of_names_paths_facts_and_other_forms_after_a_move() {
        let make = |at: usize, name: &str| {
            let path = format!("Mimic/{at}.md");
            let mut entry = crate::world::note_entry(&path, name, String::new());
            entry.kind = if at.is_multiple_of(3) {
                "creature"
            } else {
                "rule"
            }
            .to_owned();
            Note::from_entry(entry, "", Owner::Builtin)
        };
        let names = [
            "Mimic",
            "Mimics",
            "New mimic",
            "The mimics",
            "Amimic",
            "Mimicry",
            "Míra",
            "Émimic",
            "Crow",
            "Ogre",
        ];
        let mut loaded = Loaded::new(
            (0..100)
                .rev()
                .map(|at| make(at, names[at % names.len()]))
                .collect(),
        );
        let check = |loaded: &Loaded, words: &str| {
            let index = loaded.index();
            let answer = index.shelf.search(Asked::read(words), &());
            let mut expected: Vec<_> = answer
                .found()
                .map(|at| {
                    let flat = index.sections[at as usize] == Section::Creatures;
                    (
                        index.shelf.rank(&answer, at, flat),
                        index.rows[at as usize],
                        at as usize,
                    )
                })
                .collect();
            expected.sort_unstable();
            let found = index.find((Scope::All, Section::All), words, &Filter::default());
            assert_eq!(found.len(), expected.len(), "{words}");
            for (row, (_, _, at)) in expected.into_iter().enumerate() {
                assert_eq!(found.note(row), Some(at), "{words} row {row}");
                assert_eq!(found.row_of(at), Some(row), "{words} note {at}");
            }
            found
        };
        let old = check(&loaded, "m");
        let old_rows = old.notes();
        assert!(old_rows.contains(&3));
        let mut shorter = old.clone();
        shorter.remove(old_rows[0]);
        assert_eq!(shorter.notes(), old_rows[1..]);
        assert_eq!(old.notes(), old_rows);
        loaded.set(3, make(96, "Aardvark"));
        loaded.push(make(100, "Mimic army"));
        assert_eq!(old.notes(), old_rows);
        for words in [
            "m",
            "mi",
            "mimic",
            "mimics",
            "ogres",
            "creature",
            "rule",
            "mimic m",
            "mimic rule",
            "creature mimic",
            "mimci",
            "mimci m",
            "mimci rule",
        ] {
            check(&loaded, words);
        }

        let close = crate::world::note_entry("Mimci.md", "Mimci", String::new());
        loaded.push(Note::from_entry(close, "", Owner::Builtin));
        let index = loaded.index();
        let reads = || entry_work_done()[EntryWork::SearchRow as usize];
        let creatures = || index.find((Scope::All, Section::Creatures), "", &Filter::default());
        let mut descending = creatures().notes();
        assert!(descending.len() > 32);
        descending.reverse();
        let before = reads();
        let sorted = index.sorted(&loaded, creatures(), Sort::default().press(None));
        let sorting = reads() - before;
        assert_eq!(sorted.notes(), descending);

        let prior = check(&loaded, "mimic");
        let typed = prior.typo_from();
        assert!(typed > 32 && typed < prior.len());
        let gone = prior.note(0).unwrap();
        let mut notes = loaded.notes.clone();
        notes.remove(gone);
        let next = Loaded::new(notes);
        let next = next.index();
        let found = index.find((Scope::All, Section::All), "mimic", &Filter::default());
        let before = reads();
        let kept = found.after_load(&index.files(), next, None);
        let reloading = reads() - before;
        let expected: Vec<_> = prior
            .notes()
            .into_iter()
            .skip(1)
            .map(|at| at - usize::from(at > gone))
            .collect();
        assert_eq!(kept.notes(), expected);
        assert_eq!(kept.typo_from(), typed - 1);
        // A second reload can finish before the next search does.
        let again = kept.after_load(&next.files(), index, None);
        assert_eq!(again.notes(), prior.notes()[1..]);
        assert_eq!(again.typo_from(), typed - 1);
        assert_eq!(
            (sorting, reloading),
            (sorted.len(), kept.len()),
            "sorting and reloading should build the new rows without selecting each old row"
        );
    }
}
