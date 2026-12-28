//! One ranked search over the entries, the headings of notes, session notes and events.
use super::filters::{Kind, Op, Query};
use super::*;
use crate::matching::asked::Asked;
use crate::matching::fts::Vocabulary;
use crate::matching::order::{Order, Ordered};
use crate::matching::shelf::{Answer, Form, MultiOps, RoaringBitmap, Texts};
use creature_filter::{Facet, Filter};

/// What the glossary adds to a name: `Prone [Condition]`.
pub(super) const KIND_TAGS: [&str; 5] = [
    " [action]",
    " [area of effect]",
    " [attitude]",
    " [condition]",
    " [hazard]",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Hit {
    Entry(usize),
    Heading(usize, usize),
    Written(usize),
}

/// The session notes and the timeline.
#[derive(Clone, Default)]
pub(super) struct WrittenNotes {
    pub notes: imbl::Vector<Written>,
    pub at: Arc<HashMap<WrittenIn, usize>>,
    /// How many sessions have each title, in lower case.
    titles: imbl::OrdMap<String, usize>,
    words: std::sync::OnceLock<WrittenWords>,
}

/// Their titles, their text, and which of them are events.
#[derive(Clone)]
struct WrittenWords {
    shelf: Shelf,
    texts: matching::SearchIndex,
    events: RoaringBitmap,
    sessions: RoaringBitmap,
}

impl WrittenWords {
    /// The notes that pass the filters. No session and no event has a fact, a place or a note type.
    fn passing(&self, query: &Query, facts: &creature_filter::Query) -> RoaringBitmap {
        let of = |clause: &filters::Clause| {
            let kind = Kind::named(&clause.value).filter(|_| clause.op == Op::Type);
            match kind.filter(|_| clause.complete())? {
                Kind::Session => Some(self.sessions.clone()),
                Kind::Event => Some(self.events.clone()),
                Kind::Entry(_) => None,
            }
        };
        let all: Option<Vec<_>> = query.filters.iter().map(of).collect();
        let all = all.filter(|_| !facts.names_facts()).unwrap_or_default();
        all.into_iter().reduce(|a, b| a & b).unwrap_or_default()
    }
}

impl WrittenNotes {
    pub fn new(notes: Vec<Written>) -> Self {
        let mut titles = imbl::OrdMap::new();
        let mut places = HashMap::with_capacity(notes.len());
        for (at, note) in notes.iter().enumerate() {
            places.insert(note.place.clone(), at);
            if matches!(note.place, WrittenIn::Session(_)) {
                *titles.entry(note.title.to_lowercase()).or_default() += 1;
            }
        }
        Self {
            at: Arc::new(places),
            titles,
            notes: notes.into(),
            words: Default::default(),
        }
    }

    pub fn replace(&mut self, at: usize, note: Written) -> bool {
        let changed = self.notes[at] != note;
        if changed {
            if matches!(note.place, WrittenIn::Session(_)) && self.notes[at].title != note.title {
                let old = self.notes[at].title.to_lowercase();
                self.titles[&old] -= 1;
                if self.titles[&old] == 0 {
                    self.titles.remove(&old);
                }
                *self.titles.entry(note.title.to_lowercase()).or_default() += 1;
            }
            if let Some(words) = self.words.get_mut() {
                let lines = &mut words.shelf.lines;
                let title = note.title.to_lowercase();
                lines.replace(at, |add| add(&title));
                let text = note.visible_words().to_lowercase();
                words.texts.replace(at, |add| add(&text));
            }
            self.notes.set(at, note);
        }
        changed
    }

    pub fn prepare(&self) {
        self.words();
    }

    fn words(&self) -> &WrittenWords {
        self.words.get_or_init(|| {
            let is_event = |at: &u32| {
                let place = &self.notes[*at as usize].place;
                matches!(place, WrittenIn::Event(_))
            };
            let (events, sessions): (_, RoaringBitmap) =
                (0..number(self.notes.len())).partition(is_event);
            WrittenWords {
                events,
                sessions,
                shelf: Shelf {
                    lines: matching::SearchIndex::for_lines(self.notes.len(), |at, add| {
                        add(&self.notes[at].title.to_lowercase());
                    }),
                    ..Default::default()
                },
                texts: matching::SearchIndex::new(self.notes.len(), |at, add| {
                    add(&self.notes[at].visible_words().to_lowercase());
                }),
            }
        })
    }
}

/// The text of every note and entry.
struct AllTexts<'a>(&'a ContentIndex);

impl Texts for AllTexts<'_> {
    fn holding(&self, forms: &[Form], of: Option<&RoaringBitmap>) -> RoaringBitmap {
        self.0.texts.holding(forms, of) | self.0.bodies.holding(forms, of)
    }

    fn vocabulary(&self, read: &mut dyn FnMut(&Vocabulary)) {
        self.0.texts.vocabulary(read);
        self.0.bodies.vocabulary(read);
    }
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub index: Arc<ContentIndex>,
    pub written: Arc<design::memo::Revised<WrittenNotes>>,
    pub repeated: Arc<Slots>,
}

pub type Excerpt = (String, Option<world::Passage>);

/// The notes with a given heading, grouped by its position inside the note.
type Slots = HashMap<usize, RoaringBitmap>;
type SessionHeadings = imbl::OrdMap<String, Arc<Slots>>;

/// A session heading with a written session title already has a row.
/// Either source can change first. Keep the intersection with this Lookup.
#[derive(Default)]
pub(super) struct RepeatedTitles {
    headings: SessionHeadings,
    titles: imbl::OrdMap<String, usize>,
    pub rows: Arc<Slots>,
}

impl RepeatedTitles {
    pub fn follow(&mut self, index: &ContentIndex, written: &WrittenNotes) {
        use imbl::ordmap::DiffItem::{Add, Remove, Update};
        // Only changed keys take part. Each slot has one heading, so losing
        // one matching title and gaining another toggles the same bit twice.
        let mut changed = Vec::<&Slots>::new();
        let next = &index.headings.sessions;
        // Follow file edits with the previous titles, then apply title changes
        // to the new files. The first load needs only the second step.
        if !self.titles.is_empty() {
            for change in self.headings.diff(next) {
                match change {
                    Add(key, slots) | Remove(key, slots) if self.titles.contains_key(key) => {
                        changed.push(slots)
                    }
                    Update {
                        old: (key, old),
                        new: (_, new),
                    } if self.titles.contains_key(key) => {
                        changed.push(old);
                        changed.push(new);
                    }
                    _ => {}
                }
            }
        }
        for change in self.titles.diff(&written.titles) {
            if let Add(key, _) | Remove(key, _) = change
                && let Some(slots) = next.get(key)
            {
                changed.push(slots);
            }
        }
        // Combine all changes to a slot at once. On load, adding each title
        // separately would copy the growing set of notes for each addition.
        let mut by_slot = HashMap::<_, Vec<_>>::new();
        for (&n, notes) in changed.into_iter().flatten() {
            by_slot.entry(n).or_default().push(notes);
        }
        for (n, masks) in by_slot {
            let rows = Arc::make_mut(&mut self.rows);
            let hidden = rows.get(&n).into_iter().chain(masks).symmetric_difference();
            if hidden.is_empty() {
                rows.remove(&n);
            } else {
                rows.insert(n, hidden);
            }
        }
        self.headings = next.clone();
        self.titles = written.titles.clone();
    }
}

/// The first heading in each note, then the second in each note and so
/// on. This keeps the same note numbers as the index of names and facts.
#[derive(Default, Clone)]
pub(super) struct Headings {
    names: imbl::Vector<matching::shelf::HeadingNames>,
    sessions: SessionHeadings,
}

impl Headings {
    pub fn replace(&mut self, at: usize, old: Option<&Item>, new: &Item) {
        let was_session = old.is_some_and(|item| item.note_role() == Some(Role::Session));
        let session = new.note_role() == Some(Role::Session);
        let old = old.map_or(&[][..], Item::headings);
        let new = new.headings();
        for n in 0..old.len().max(new.len()) {
            let old = old.get(n).map_or("", |(s, _)| s.as_str());
            let new = new.get(n).map_or("", |(s, _)| s.as_str());
            if n == self.names.len() {
                self.names.push_back(Default::default());
            }
            if old != new {
                self.names[n].replace(at, old, new);
            }
            let old = if was_session { old } else { "" };
            let new = if session { new } else { "" };
            if old == new {
                continue;
            }
            if !old.is_empty() {
                let title = old.to_lowercase();
                let slots = Arc::make_mut(&mut self.sessions[&title]);
                let rows = slots.get_mut(&n).expect("indexed session heading");
                rows.remove(number(at));
                if rows.is_empty() {
                    slots.remove(&n);
                }
                if slots.is_empty() {
                    self.sessions.remove(&title);
                }
            }
            if !new.is_empty() {
                let slots = self.sessions.entry(new.to_lowercase()).or_default();
                Arc::make_mut(slots)
                    .entry(n)
                    .or_default()
                    .insert(number(at));
            }
        }
    }

    fn ranked(
        &self,
        index: &ContentIndex,
        entries: &Answer,
        repeated: &Slots,
    ) -> BTreeMap<(Rank, Origin), HeadingRows> {
        let tables = &index.tables;
        let mut result = BTreeMap::new();
        for (n, names) in self.names.iter().enumerate() {
            let title = |at: u32| index.items[at as usize].headings()[n].0.to_lowercase();
            for (rank, mut notes) in names.ranks(entries, title) {
                if let Some(titles) = repeated.get(&n) {
                    notes -= titles;
                }
                for (&origin, places) in &tables.origins {
                    let found = &notes & places.as_ref();
                    if found.is_empty() {
                        continue;
                    }
                    let rows = result.entry((rank, origin)).or_insert_with(|| HeadingRows {
                        by_name: tables.by_name.clone(),
                        slots: Vec::new(),
                        len: 0,
                    });
                    rows.len += found.len() as usize;
                    rows.slots.push((n, found));
                }
            }
        }
        result
    }
}

/// Order headings by their parent note first, then by their position
/// inside the note. A note can have more than one matching heading.
struct HeadingRows {
    by_name: Order,
    slots: Vec<(usize, RoaringBitmap)>,
    len: usize,
}

impl HeadingRows {
    fn count(&self, range: std::ops::Range<u32>) -> usize {
        self.slots
            .iter()
            .map(|(_, found)| found.range_cardinality(range.clone()) as usize)
            .sum()
    }

    fn in_note(&self, at: u32) -> impl Iterator<Item = usize> {
        self.slots
            .iter()
            .filter_map(move |(n, found)| found.contains(at).then_some(*n))
    }

    fn get(&self, mut row: usize) -> Option<Hit> {
        for mut range in self.by_name.runs() {
            let len = self.count(range.clone());
            if row >= len {
                row -= len;
                continue;
            }
            while range.len() > 1 {
                let mid = range.start.midpoint(range.end);
                let len = self.count(range.start..mid);
                if row < len {
                    range.end = mid;
                } else {
                    range.start = mid;
                    row -= len;
                }
            }
            #[cfg(any(test, feature = "test-support"))]
            crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
            let n = self.in_note(range.start).nth(row)?;
            return Some(Hit::Heading(range.start as usize, n));
        }
        None
    }

    fn row_of(&self, at: u32, n: usize) -> Option<usize> {
        let mut row = self.in_note(at).position(|pos| pos == n)?;
        for range in self.by_name.runs() {
            if range.contains(&at) {
                return Some(row + self.count(range.start..at));
            }
            row += self.count(range);
        }
        None
    }
}

/// A rank can have entries from several sources, then headings in note
/// order. The count and both directions of navigation read these groups.
#[derive(Default)]
pub(super) struct Hits(Vec<Group>);

enum Group {
    Entries(Ordered),
    Written(Ordered),
    Headings(HeadingRows),
}

impl Group {
    fn len(&self) -> usize {
        match self {
            Self::Entries(rows) | Self::Written(rows) => rows.len(),
            Self::Headings(rows) => rows.len,
        }
    }

    fn get(&self, row: usize) -> Option<Hit> {
        Some(match self {
            Self::Entries(rows) => Hit::Entry(rows.get(row)? as usize),
            Self::Written(rows) => Hit::Written(rows.get(row)? as usize),
            Self::Headings(rows) => rows.get(row)?,
        })
    }

    fn row_of(&self, hit: Hit) -> Option<usize> {
        match (self, hit) {
            (Self::Entries(rows), Hit::Entry(at)) | (Self::Written(rows), Hit::Written(at)) => {
                rows.row_of(number(at))
            }
            (Self::Headings(rows), Hit::Heading(at, n)) => rows.row_of(number(at), n),
            _ => None,
        }
    }
}

impl Hits {
    pub fn len(&self) -> usize {
        self.0.iter().map(Group::len).sum()
    }

    fn get(&self, mut row: usize) -> Option<Hit> {
        for group in &self.0 {
            if row < group.len() {
                return group.get(row);
            }
            row -= group.len();
        }
        None
    }

    pub fn row_of(&self, hit: Hit) -> Option<usize> {
        let mut before = 0;
        for group in &self.0 {
            if let Some(row) = group.row_of(hit) {
                return Some(before + row);
            }
            before += group.len();
        }
        None
    }
}

/// Indexed rows of an entry picker. The caller can count matches and
/// navigate in both directions without walking earlier rows.
#[derive(Default)]
pub struct EntryRows {
    hits: Hits,
}

impl EntryRows {
    fn new(groups: impl IntoIterator<Item = Ordered>) -> Self {
        Self {
            hits: Hits(groups.into_iter().map(Group::Entries).collect()),
        }
    }

    pub fn len(&self) -> usize {
        self.hits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, row: usize) -> Option<usize> {
        match self.hits.get(row)? {
            Hit::Entry(at) => Some(at),
            _ => unreachable!("entry picker"),
        }
    }

    pub fn row_of(&self, at: usize) -> Option<usize> {
        self.hits.row_of(Hit::Entry(at))
    }

    pub fn positions(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.len()).filter_map(|row| self.get(row))
    }

    pub fn position(&self, index: &ContentIndex, id: Uuid) -> Option<usize> {
        index
            .files_with_id(id)
            .iter()
            .filter_map(|&at| self.row_of(at))
            .min()
    }

    fn has_any(&self, of: &RoaringBitmap) -> bool {
        self.hits
            .0
            .iter()
            .any(|group| matches!(group, Group::Entries(entries) if entries.first_in(of).is_some()))
    }
}

/// What has exactly the typed name, as its name or an alias.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum ExactChoice {
    /// Nothing, so a new note can have it.
    #[default]
    Nothing,
    Row,
    /// A note that is no choice.
    Note(usize),
}

/// The answer to one query, in the index that it was asked of.
pub(super) struct Matches {
    pub source: Snapshot,
    /// Two World notes have the typed name, so the DM chooses.
    pub ambiguous: bool,
    pub made: u64,
    pub query: String,
    entries: Answer,
    notes: Answer,
    pub hits: Hits,
    shown_hits: std::cell::RefCell<HashMap<usize, Hit>>,
    /// How many results each kind has, when more than one has some.
    pub kinds: Vec<(Kind, usize)>,
    lines: std::cell::RefCell<HashMap<usize, Option<Excerpt>>>,
    first_lines: std::cell::RefCell<HashMap<usize, String>>,
    pub new_name: bool,
}

impl Snapshot {
    pub fn len(&self) -> usize {
        self.index.items.len() + self.written.notes.len()
    }

    pub fn find(self, query: String) -> Matches {
        let (index, words) = (&self.index, self.written.words());
        let parsed = Query::parse(&query);
        let text = parsed.text.trim();
        let asked = Asked::read(text);
        let passing = index.passing(&parsed, &Filter::default(), &asked.facts);
        let of = passing.as_ref();
        let notes_of = of.map(|_| words.passing(&parsed, &asked.facts));
        let notes_of = notes_of.as_ref();
        let texts = AllTexts(index);
        let mut entries = index.shelf.look(asked.clone(), &texts, of);
        let mut notes = words.shelf.look(asked, &words.texts, notes_of);
        let none = entries.typed.is_empty() && notes.typed.is_empty();
        index.shelf.look_close(&mut entries, &texts, of, none);
        let texts = &words.texts;
        words.shelf.look_close(&mut notes, texts, notes_of, none);

        let tables = &index.tables;
        let order = &tables.by_name;
        let shown = (&entries.typed | &entries.close) & &tables.searched;
        let written = &notes.typed | &notes.close;

        // Count the kinds before splitting by rank. A heading belongs to
        // its note and does not add to that count.
        let mut kinds = Vec::new();
        if of.is_none() {
            for kind in Kind::ALL {
                let count = match kind {
                    Kind::Entry(section) => tables
                        .sections
                        .get(&section)
                        .map_or(0, |of| shown.intersection_len(of)),
                    Kind::Session => written.intersection_len(&words.sessions),
                    Kind::Event => written.intersection_len(&words.events),
                };
                if count != 0 {
                    kinds.push((kind, count as usize));
                }
            }
            if kinds.len() < 2 {
                kinds.clear();
            }
        }
        let named = |&at: &usize| {
            shown.contains(number(at))
                && index.items[at].in_world()
                && matches!(index.items[at].name_match(text), Some((0, _)))
        };
        let ambiguous =
            index.shared_link_name(text) && index.named_items(text).filter(named).nth(1).is_some();

        // At the same rank entries come first. A far match in a book
        // follows the DM's own words, and a heading comes last.
        let mut result = BTreeMap::new();
        for (rank, source, group) in index.ranked(&entries, shown) {
            let mut add = |priority, positions: RoaringBitmap| {
                if !positions.is_empty() {
                    result.insert(
                        (rank, priority, source),
                        Group::Entries(order.select(positions)),
                    );
                }
            };
            if rank.is_near() {
                add(0, group);
            } else {
                add(0, &group & &tables.private);
                add(2, group - &tables.private);
            }
        }
        let mut new_name = !query.is_empty() && of.is_none() && !index.names_exactly(&query);
        let empty = RoaringBitmap::new();
        for (rank, positions) in words.shelf.ranks(&notes, written, &empty) {
            new_name &= rank != Rank::typed(0);
            let rows = Order::default().select(positions);
            result.insert((rank, 1, Origin::Own), Group::Written(rows));
        }
        if of.is_none() {
            for ((rank, origin), headings) in index.headings.ranked(index, &entries, &self.repeated)
            {
                result.insert((rank, 3, origin), Group::Headings(headings));
            }
        }
        let hits = Hits(result.into_values().collect());
        Matches {
            ambiguous,
            made: next_made(),
            entries,
            notes,
            source: self,
            query,
            hits,
            shown_hits: Default::default(),
            kinds,
            lines: Default::default(),
            first_lines: Default::default(),
            new_name,
        }
    }
}

impl Matches {
    /// The title, excerpt and commands of a row all use the same hit. Keep a
    /// few pages with this search so a still frame can reuse those hits.
    pub fn hit(&self, row: usize) -> Option<Hit> {
        let mut shown = self.shown_hits.borrow_mut();
        if let Some(&hit) = shown.get(&row) {
            return Some(hit);
        }
        let hit = self.hits.get(row)?;
        if shown.len() >= 4 * panel_view::RESULTS_LISTED {
            shown.clear();
        }
        shown.insert(row, hit);
        Some(hit)
    }

    /// The words of the search in a row, to mark them.
    pub fn terms(&self, row: usize) -> Vec<String> {
        let words = |hit: Hit| match hit {
            Hit::Entry(at) | Hit::Heading(at, _) => self.entries.words(number(at)),
            Hit::Written(at) => self.notes.words(number(at)),
        };
        self.hit(row).map(words).unwrap_or_default()
    }

    /// The words that the line under the title of a row shows, and that its reader goes to: what the
    /// title does not say.
    pub fn line_words(&self, row: usize) -> Vec<String> {
        let words = |hit: Hit| match hit {
            Hit::Entry(at) => {
                let name = &self.source.index.items[at].lower;
                self.entries.words_beside(number(at), name)
            }
            Hit::Heading(..) => Vec::new(),
            Hit::Written(at) => {
                let title = self.source.written.notes[at].title.to_lowercase();
                self.notes.words_beside(number(at), &title)
            }
        };
        self.hit(row).map(words).unwrap_or_default()
    }

    pub fn excerpt(&self, row: usize) -> Option<Excerpt> {
        let index = &self.source.index;
        let read = || match self.hit(row)? {
            Hit::Entry(at) => index.excerpt(&self.entries, at, ""),
            Hit::Heading(..) => None,
            Hit::Written(at) => {
                let note = &self.source.written.notes[at];
                let (words, terms) = (note.visible_words(), self.line_words(row));
                let (.., line, hit) = note.found_lines(&words, &terms).next()?;
                let shown = matching::cut_around(line, hit.start, matching::MATCH_LINE_WIDTH);
                Some((shown.trim().to_owned(), None))
            }
        };
        let mut lines = self.lines.borrow_mut();
        lines.entry(row).or_insert_with(read).clone()
    }

    /// The line under the title of a row: its words with a match, else its facts or its first words.
    pub fn second_line(&self, row: usize) -> Option<String> {
        if let Some((words, _)) = self.excerpt(row) {
            return Some(words);
        }
        let hit = self.hit(row)?;
        let read = || match hit {
            Hit::Entry(at) => super::card::result_line(&self.source.index.items[at]),
            Hit::Heading(at, n) => {
                super::card::line_under(&self.source.index.items[at], n).unwrap_or_default()
            }
            Hit::Written(at) => super::card::written_line(&self.source.written.notes[at]),
        };
        let mut lines = self.first_lines.borrow_mut();
        let line = lines.entry(row).or_insert_with(read).clone();
        Some(line).filter(|line| !line.is_empty())
    }
}

impl ContentIndex {
    /// Name-order groups for each rank and origin.
    fn ranked(
        &self,
        answer: &Answer,
        shown: RoaringBitmap,
    ) -> impl Iterator<Item = (Rank, Origin, RoaringBitmap)> + '_ {
        let by_rank = self.shelf.ranks(answer, shown, &self.tables.creature_set);
        by_rank.into_iter().flat_map(|(rank, positions)| {
            self.tables
                .origins
                .iter()
                .filter_map(move |(&origin, mask)| {
                    let group = &positions & mask.as_ref();
                    (!group.is_empty()).then_some((rank, origin, group))
                })
        })
    }

    /// The campaign's World notes that the words find, for a file picker.
    pub fn world_files(&self, words: &str) -> EntryRows {
        let (rows, answer) = self.world_found(words, &Filter::default());
        let rows = rows & &self.tables.private;
        let ranks = match answer {
            Some(answer) => self.shelf.ranks(&answer, rows, &self.tables.creature_set),
            None => BTreeMap::from([(Rank::LAST, rows)]),
        };
        EntryRows::new(
            ranks
                .into_values()
                .map(|rows| self.tables.by_name.select(rows)),
        )
    }

    fn without(&self, mut shown: RoaringBitmap, leave_out: &[Uuid]) -> RoaringBitmap {
        for &id in leave_out {
            for &at in self.files_with_id(id) {
                shown.remove(number(at));
            }
        }
        shown
    }

    pub fn creatures_matching(&self, words: &str, leave_out: &[Uuid]) -> EntryRows {
        let answer = self.shelf.search(Asked::read(words), &());
        let shown = (&answer.typed | &answer.close) & self.tables.creature_set.as_ref();
        let shown = self.without(shown, leave_out);
        EntryRows::new(self.ordered_groups(&answer, shown, false))
    }

    /// Keep the preferred kind first and use the best title or alias in
    /// each section. Do not admit file-only matches.
    pub fn value_matches(
        &self,
        list: &ItemChoices,
        words: &str,
        leave_out: &[Uuid],
    ) -> (EntryRows, usize, ExactChoice) {
        let ranks = self.name_words.ranks(words);
        let mut groups = Vec::new();
        let mut first = 0;
        for (part, of) in [&*list.first, &*list.other].into_iter().enumerate() {
            if of.is_empty() {
                continue;
            }
            let mask = self.without(of.clone(), leave_out);
            for rank in &ranks {
                let rows = &mask & rank;
                if !rows.is_empty() {
                    if part == 0 {
                        first += rows.len() as usize;
                    }
                    groups.push(self.tables.by_name.select(rows));
                }
            }
        }
        let rows = EntryRows::new(groups);
        let named = if ranks[0].is_empty() {
            ExactChoice::Nothing
        } else if rows.has_any(&ranks[0]) {
            ExactChoice::Row
        } else {
            self.exact_notes(&ranks[0])
                .max()
                .map_or(ExactChoice::Nothing, |at| ExactChoice::Note(at as usize))
        };
        (rows, first, named)
    }

    /// Enter must not quietly choose between notes that share a name.
    pub fn also_named(&self, rows: &EntryRows, at: usize) -> bool {
        let mut names = Self::location_names(&self.items[at].entry);
        names.any(|name| {
            let mut same = self.notes_named(name);
            same.remove(number(at));
            rows.has_any(&same)
        })
    }

    pub fn compare_items(&self, left: usize, right: usize) -> std::cmp::Ordering {
        let ranks = &self.tables.order;
        match (ranks.get(left), ranks.get(right)) {
            (Some(a), Some(b)) => a.cmp(b),
            _ => self.items[left]
                .name_order()
                .cmp(&self.items[right].name_order())
                .then(left.cmp(&right)),
        }
    }

    pub fn sort_positions(&self, positions: &mut [usize]) {
        positions.sort_by(|&a, &b| self.compare_items(a, b));
    }

    pub fn filter_options(&self, op: Op, words: &str) -> filters::Found {
        match op {
            Op::In => filters::Found::Places(self.world_lists.in_filter.find(words, &[])),
            Op::Mentions => filters::Found::Mentions(self.mention_options(words)),
            Op::Type => filters::Found::Types(self.filter_types().find(words, &[])),
        }
    }

    pub(super) fn filter_types(&self) -> &ChoiceList<usize> {
        self.world_lists.types_filter.get_or_init(|| {
            let types = self.world_choices.get(&Facet::WorldType);
            let types = types.into_iter().flatten().enumerate();
            ChoiceList::new(types.map(|(i, (name, _))| (i, name.clone(), None)))
        })
    }

    /// The campaign's notes that have this name or alias.
    fn exact_notes(&self, exact: &RoaringBitmap) -> RoaringBitmap {
        exact & &self.tables.private & &self.tables.world_set
    }

    fn notes_named(&self, name: &str) -> RoaringBitmap {
        self.exact_notes(&self.name_words.exact(&name.trim().to_lowercase()))
    }

    pub fn first_note_named(&self, name: &str) -> Option<usize> {
        self.notes_named(name).min().map(|at| at as usize)
    }

    /// The campaign's note whose file has this name. Its own name can be another one.
    pub fn note_with_file(&self, name: &str) -> Option<usize> {
        let name = splat::content::links::fold(name);
        self.named_items(&name).find(|at| {
            let item = &self.items[*at];
            item.is_private() && item.in_world() && item.file_keys()[0] == name
        })
    }

    /// The campaign's file with this name that Splat cannot read. What it holds is not known.
    pub fn unread_with_file(&self, name: &str) -> Option<&str> {
        let name = splat::content::links::fold(name);
        let mut unread = self.broken_world.iter().map(|(path, _)| path.as_str());
        unread.find(|path| super::file_keys(path)[0] == name)
    }

    /// Whether a filter can take this value: a note, or for `type:` also a kind and a creature type.
    pub fn takes_filter(&self, op: Op, value: &str) -> bool {
        let typed =
            || Kind::named(value).is_some() || creature_filter::creature_type(value).is_some();
        self.filter_target(op, value).is_some() || op == Op::Type && typed()
    }

    pub(super) fn type_option(&self, kind: &world::WorldType) -> Option<(usize, usize)> {
        let name = world::type_label(kind);
        let types = self.world_choices.get(&Facet::WorldType)?;
        let at = types.binary_search_by(|(label, _)| label.cmp(&name)).ok()?;
        Some((at, types[at].1))
    }

    /// The one choice that a filter's value names.
    pub fn filter_target(&self, op: Op, value: &str) -> Option<usize> {
        if op == Op::Type {
            return self
                .type_option(&world::WorldType::from_words(value))
                .map(|(at, _)| at);
        }
        let lower = value.trim().to_lowercase();
        let path = lower.strip_suffix(".md");
        let mut found = self.named_items(path.unwrap_or(&lower)).filter(|at| {
            let listed = if op == Op::Mentions {
                self.items[*at].in_world()
            } else {
                self.world_lists.in_filter.place(at).is_some()
            };
            listed && (path.is_none() || self.items[*at].entry.path.to_lowercase() == lower)
        });
        let at = found.next()?;
        let one = found.next().is_none() && self.files_with_id(self.items[at].entry.id).len() == 1;
        one.then_some(at)
    }

    /// The items that pass each filter and have each fact asked for by name. None: nothing hides
    /// an item.
    fn passing(
        &self,
        query: &Query,
        filter: &Filter,
        facts: &creature_filter::Query,
    ) -> Option<RoaringBitmap> {
        let all = &self.shelf.facts;
        let facets = |at: &u32| self.facets[*at as usize].as_ref();
        let with = |filter: &Filter| {
            let fits = |at: &u32| facets(at).is_some_and(|facets| filter.matches(facets));
            let found = all.filter_candidates(filter)?.read();
            Some(found.iter().copied().filter(fits).collect())
        };
        let mut passing: Vec<RoaringBitmap> = with(filter).into_iter().collect();
        if facts.names_facts() {
            let found = all.term_candidates(facts).unwrap_or_default().read();
            let fits = |at: &u32| facts.accepts_facts(facets(at));
            passing.push(found.iter().copied().filter(fits).collect());
        }
        for clause in &query.filters {
            let value = &clause.value;
            let target = self.filter_target(clause.op, value);
            let target = target.filter(|_| clause.complete());
            let id = |at: usize| self.items[at].entry.id;
            let notes: Option<RoaringBitmap> = match clause.op {
                Op::Type => {
                    let note = target.map(|at| {
                        let types = &self.world_choices[&Facet::WorldType];
                        (Facet::WorldType, &*types[at].0)
                    });
                    let creature = creature_filter::creature_type(value);
                    let creature = creature.map(|label| (Facet::Type, label));
                    let facts = note
                        .into_iter()
                        .chain(creature)
                        .filter_map(|(facet, label)| {
                            let mut kind = Filter::default();
                            kind.toggle(facet, label);
                            with(&kind)
                        });
                    let section = match Kind::named(value) {
                        Some(Kind::Entry(section)) => self
                            .tables
                            .sections
                            .get(&section)
                            .map(|mask| mask.as_ref().clone()),
                        _ => None,
                    };
                    let all = facts.chain(section).reduce(|a, b| a | b);
                    all.filter(|_| clause.complete())
                }
                Op::In => target.map(|at| {
                    let notes = self.contents(id(at), true).into_iter();
                    notes.map(number).collect()
                }),
                Op::Mentions => target.map(|at| {
                    let notes = self.mentions_of(id(at)).into_iter();
                    notes.map(number).collect()
                }),
            };
            let world = &self.tables.world_set;
            passing.push(match clause.op {
                Op::Type => notes.unwrap_or_default(),
                Op::In | Op::Mentions => notes.unwrap_or_default() & world,
            });
        }
        passing.into_iter().reduce(|a, b| a & b)
    }

    /// The visible notes with a best rank. When two names are exact the
    /// DM chooses. The first visible file is still an option with no notes.
    pub fn world_best(
        &self,
        answer: Option<&Answer>,
        found: RoaringBitmap,
    ) -> Option<RoaringBitmap> {
        let Some(answer) = answer.filter(|_| !found.is_empty()) else {
            return Some(found);
        };
        let ranks = self.shelf.ranks(answer, found, &self.tables.creature_set);
        let (rank, notes) = ranks.into_iter().next()?;
        (rank != Rank::typed(0) || notes.len() == 1).then_some(notes)
    }

    pub fn world_named(&self, of: &RoaringBitmap, words: &str) -> bool {
        self.shelf.lines.name_contains(words, of)
    }

    /// The World notes that pass every filter and have each part of the words. A note with only a
    /// close spelling is there when no other note fits.
    pub fn world_found(&self, words: &str, filter: &Filter) -> (RoaringBitmap, Option<Answer>) {
        let query = Query::parse(words);
        let asked = Asked::read(&query.text);
        let world = &self.tables.world_set;
        let passing = self.passing(&query, filter, &asked.facts);
        let of = passing.map_or_else(|| world.clone(), |passing| passing & world);
        if !asked.has_words() {
            return (of, None);
        }
        let mut answer = self.shelf.look(asked, &self.texts, Some(&of));
        if answer.typed.is_empty() {
            let close = &mut answer;
            self.shelf.look_close(close, &self.texts, Some(&of), true);
            return (answer.close.clone(), Some(answer));
        }
        (answer.typed.clone(), Some(answer))
    }

    /// How well an item that a search found fits.
    pub fn rank(&self, answer: &Answer, at: usize) -> Rank {
        let creature = self.items[at].entry.kind == "creature";
        self.shelf.rank(answer, number(at), creature)
    }

    pub(crate) fn names_exactly(&self, query: &str) -> bool {
        let named = |at: usize| matches!(self.items[at].name_match(query), Some((0, _)));
        let tagged = |tag| self.titled(&format!("{query}{tag}")).next().is_some();
        self.named_items(query).any(named) || KIND_TAGS.into_iter().any(tagged)
    }

    /// The words that this search looks for in a text: each word and its other forms.
    pub fn search_words(&self, query: &str) -> Vec<String> {
        let asked = Asked::read(&Query::parse(query).text);
        let none = RoaringBitmap::new();
        let answer = self.shelf.look(asked, &AllTexts(self), Some(&none));
        answer.words(0)
    }

    /// The entries and notes that a search finds, the best first.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = Query::parse(query);
        let asked = Asked::read(&query.text);
        let of = self.passing(&query, &Filter::default(), &asked.facts);
        let texts = AllTexts(self);
        let mut answer = self.shelf.look(asked, &texts, of.as_ref());
        let none = answer.typed.is_empty();
        self.shelf
            .look_close(&mut answer, &texts, of.as_ref(), none);
        self.best(&answer, &self.tables.searched).collect()
    }

    /// The same without the text of rules and creatures.
    pub fn pin_candidates(&self, words: &str) -> impl Iterator<Item = usize> + use<> {
        let answer = self.shelf.search(Asked::read(words), &self.texts);
        self.best(&answer, &self.tables.searched)
    }

    /// The best few names for a link.
    pub fn search_best(&self, words: &str, best: usize) -> Vec<usize> {
        let answer = self.shelf.search(Asked::read(words), &self.texts);
        self.best(&answer, &self.tables.linkable)
            .take(best)
            .collect()
    }

    /// The first link names. Rank groups before taking rows. An exact book
    /// name beats a partial campaign name, then the campaign wins each tie.
    pub fn named_with(&self, words: &str, near: &[usize], best: usize) -> Vec<usize> {
        let mut ranks = BTreeMap::new();
        for (fit, mut rows) in self.name_words.fits(words) {
            let own = &rows & &self.tables.private;
            rows -= &own;
            for (book, group) in [(false, own), (true, rows)] {
                if !group.is_empty() {
                    ranks.insert((fit.0 != 0, book, fit), group);
                }
            }
        }
        let groups = ranks.into_values().flat_map(|mut rows| {
            let world = &rows & &self.tables.world_set;
            rows -= &world;
            [world, rows]
        });
        // The notes of tonight keep their order before the other ties.
        let ordered = |mut group: RoaringBitmap| {
            let first = near.iter().copied().filter(|&at| group.remove(number(at)));
            let first: Vec<_> = first.take(best).collect();
            let others = self.tables.by_name.select(group);
            first.into_iter().chain(others.positions())
        };
        groups
            .filter(|group| !group.is_empty())
            .flat_map(ordered)
            .take(best)
            .collect()
    }

    /// The notes that have the words in another way, the best first: in another order, with a typing
    /// fault, in a fact or in the text. The campaign's own come first.
    pub fn written_with(&self, words: &str, named: &[usize]) -> impl Iterator<Item = usize> {
        let (answer, shown) = self.other_links(words, named);
        self.ordered(&answer, shown, true)
    }

    /// Whether `written_with` has a note.
    pub fn is_written_with(&self, words: &str, named: &[usize]) -> bool {
        !self.other_links(words, named).1.is_empty()
    }

    fn other_links(&self, words: &str, named: &[usize]) -> (Answer, RoaringBitmap) {
        let answer = self.shelf.search(Asked::read(words), &self.texts);
        let mut shown = (&answer.typed | &answer.close) & &self.tables.linkable;
        for &at in named {
            shown.remove(number(at));
        }
        (answer, shown)
    }

    pub fn place_in_order(&self, at: usize) -> u32 {
        if self.items.len() == self.tables.order.len() {
            return self.tables.order[at];
        }
        number(
            self.tables
                .by_name
                .rank(|other| self.compare_items(other as usize, at)),
        )
    }

    pub(super) fn best(
        &self,
        answer: &Answer,
        of: &RoaringBitmap,
    ) -> impl Iterator<Item = usize> + use<> {
        self.ordered(answer, (&answer.typed | &answer.close) & of, false)
    }

    /// The first few suggestions should not read the rest. Links put
    /// every campaign result before the first result in a book.
    pub(super) fn ordered(
        &self,
        answer: &Answer,
        shown: RoaringBitmap,
        own_first: bool,
    ) -> impl Iterator<Item = usize> + use<> {
        self.ordered_groups(answer, shown, own_first)
            .flat_map(Ordered::positions)
    }

    fn ordered_groups(
        &self,
        answer: &Answer,
        shown: RoaringBitmap,
        own_first: bool,
    ) -> impl Iterator<Item = Ordered> + use<> {
        let order = &self.tables.by_name;
        let mut first = Vec::new();
        let mut later = Vec::new();
        for (_, _, mut group) in self.ranked(answer, shown) {
            if own_first {
                let books = &group - &self.tables.private;
                if !books.is_empty() {
                    group -= &books;
                    later.push(order.select(books));
                }
            }
            if !group.is_empty() {
                first.push(order.select(group));
            }
        }
        first.into_iter().chain(later)
    }
}
