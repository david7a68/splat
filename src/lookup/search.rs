//! One ranked search over the entries, the headings of World notes, session notes and events.
use super::*;

const KIND_TAGS: [&str; 5] = [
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

/// The words of the session notes and the timeline.
#[derive(Clone, Default)]
pub(super) struct WrittenNotes {
    pub notes: imbl::Vector<Written>,
    pub at: Arc<HashMap<WrittenIn, usize>>,
    words: std::sync::OnceLock<WrittenWords>,
}

#[derive(Clone)]
struct WrittenWords {
    lower: imbl::Vector<[String; 2]>,
    index: matching::SearchIndex,
}

fn lower_words(note: &Written) -> [String; 2] {
    [
        note.title.to_lowercase(),
        note.visible_words().to_lowercase(),
    ]
}

impl WrittenNotes {
    pub fn new(notes: Vec<Written>) -> Self {
        let places = notes.iter().map(|note| note.place.clone());
        Self {
            at: Arc::new(places.zip(0..).collect()),
            notes: notes.into(),
            words: Default::default(),
        }
    }

    pub fn replace(&mut self, at: usize, note: Written) -> bool {
        let changed = self.notes[at] != note;
        if changed {
            if let Some(words) = self.words.get_mut() {
                let lower = lower_words(&note);
                words
                    .index
                    .replace(at, |add| lower.iter().for_each(|words| add(words)));
                words.lower.set(at, lower);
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
            let lower: imbl::Vector<_> = self.notes.iter().map(lower_words).collect();
            let index = matching::SearchIndex::new(lower.len(), |at, add| {
                lower[at].iter().for_each(|words| add(words));
            });
            WrittenWords { lower, index }
        })
    }

    pub(super) fn ranks(&self, typed: &Typed) -> Vec<(Rank, usize)> {
        let words = self.words();
        let mut found: Vec<_> = words
            .index
            .candidates(typed)
            .into_iter()
            .filter_map(|at| {
                let [title, text] = &words.lower[at];
                Some((typed.with_text(typed.name(title), text, 6)?, at))
            })
            .collect();
        found.sort_unstable();
        found
    }
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub index: Arc<ContentIndex>,
    pub written: Arc<design::memo::Revised<WrittenNotes>>,
}

pub(super) type Excerpt = (String, Option<world::Passage>);

/// The answer to one query, in the index that it was asked of.
pub(super) struct Matches {
    pub source: Snapshot,
    /// Two World notes have the typed name, so the DM chooses.
    pub ambiguous: bool,
    pub made: u64,
    pub query: String,
    pub terms: Vec<String>,
    pub hits: Vec<Hit>,
    lines: std::cell::RefCell<HashMap<usize, Option<Excerpt>>>,
    pub new_name: bool,
}

impl Snapshot {
    pub fn len(&self) -> usize {
        self.index.items.len() + self.written.notes.len()
    }

    pub fn find(self, query: String) -> Matches {
        let parsed = filters::Query::parse(&query);
        let (index, text) = (&self.index, parsed.text.trim());
        let mut new_name = false;
        let hits = if parsed.filtered() {
            let notes = index.filtered_hits(&parsed);
            notes.into_iter().map(Hit::Entry).collect()
        } else if query.is_empty() {
            Vec::new()
        } else {
            let entries = index.search_ranks(&query);
            let notes = self.written.ranks(&Typed::new(&query));
            let title = notes
                .first()
                .is_some_and(|(rank, _)| *rank == Rank::typed(0));
            new_name = !title && !index.names_exactly(&query);
            let entries = entries.into_iter().map(|(at, rank)| (rank, Hit::Entry(at)));
            let notes = notes.into_iter().map(|(rank, at)| (rank, Hit::Written(at)));
            let mut found: Vec<_> = entries.chain(notes).collect();
            found.sort_by_key(|(rank, _)| *rank);
            index.with_headings(&found, &query)
        };
        let named = |hit: &&Hit| {
            matches!(hit, Hit::Entry(at) if index.items[*at].in_world()
                && matches!(index.items[*at].name_match(text), Some((0, _))))
        };
        Matches {
            ambiguous: index.shared_link_name(text)
                && hits.iter().take(2).filter(named).count() == 2,
            made: next_made(),
            terms: matching::search_terms(text, false),
            source: self,
            query,
            hits,
            lines: Default::default(),
            new_name,
        }
    }
}

impl Matches {
    pub fn excerpt(&self, row: usize) -> Option<Excerpt> {
        let index = &self.source.index;
        let read = || match *self.hits.get(row)? {
            Hit::Entry(at) if index.items[at].in_world() => {
                index.world_excerpt(at, &self.terms, "")
            }
            Hit::Entry(at) => index.match_excerpt(at, &self.terms),
            Hit::Heading(..) => None,
            Hit::Written(at) => {
                let words = self.source.written.notes[at].visible_words();
                Some((matching::match_line(words.lines(), &self.terms)?, None))
            }
        };
        let mut lines = self.lines.borrow_mut();
        lines.entry(row).or_insert_with(read).clone()
    }
}

/// The World notes that a file picker lists.
pub struct FileRows {
    rows: Vec<usize>,
    name: String,
}

impl FileRows {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn at(&self, row: usize) -> usize {
        self.rows[row]
    }
    pub fn path(&self, index: &ContentIndex, row: usize) -> Option<String> {
        let at = *self.rows.get(row)?;
        Some(index.items[at].entry.path.clone())
    }
    pub fn position(&self, _: &ContentIndex, at: usize) -> Option<usize> {
        self.rows.iter().position(|&row| row == at)
    }
    pub fn unique(&self, index: &ContentIndex) -> bool {
        index.unique_first(&self.rows, &self.name)
    }
}

impl ContentIndex {
    pub fn world_files(&self, words: &str) -> FileRows {
        let query = filters::Query::parse(words);
        let name = query.text.trim().to_lowercase();
        let mut rows: Vec<usize> = if query.filtered() {
            self.filtered_hits(&query)
        } else if name.chars().count() == 1 {
            let mut named = self.names_starting(&name);
            named.sort_unstable_by(|a, b| self.compare_hits(a, b));
            named.into_iter().map(|(.., at)| at).collect()
        } else if name.is_empty() {
            let mut all: Vec<_> = self.world_pages().iter().copied().collect();
            self.sort_positions(&mut all);
            all
        } else {
            self.filtered_hits(&query)
        };
        rows.retain(|&at| self.items[at].in_world() && self.items[at].is_campaign_file());
        FileRows { rows, name }
    }

    pub fn compare_items(&self, left: usize, right: usize) -> std::cmp::Ordering {
        match &self.tables.order {
            Some(ranks) => ranks[left].cmp(&ranks[right]),
            None => left.cmp(&right),
        }
    }

    pub fn sort_positions(&self, positions: &mut [usize]) {
        positions.sort_by(|&a, &b| self.compare_items(a, b));
    }

    fn filtered_hits(&self, query: &filters::Query) -> Vec<usize> {
        let mut notes = self.filtered_notes(query, &Default::default());
        self.sort_positions(&mut notes);
        let words = query.text.trim().to_lowercase();
        if !words.is_empty() {
            notes.sort_by_cached_key(|&at| {
                let name = self.items[at].name_match(&words);
                name.map_or(u8::MAX, |(tier, _)| tier)
            });
        }
        notes
    }

    /// The headings that match come before their note, and after every exact name.
    fn with_headings(&self, found: &[(Rank, Hit)], query: &str) -> Vec<Hit> {
        let typed = Typed::new(query);
        let exact = found.partition_point(|(rank, _)| *rank == Rank::typed(0));
        let mut hits: Vec<Hit> = found[..exact].iter().map(|(_, hit)| *hit).collect();
        for (row, &(_, hit)) in found.iter().enumerate() {
            if let Hit::Entry(at) = hit {
                for (n, heading) in self.items[at].searchable_headings().iter().enumerate() {
                    let rank = typed.name(&heading.to_lowercase());
                    if rank.is_some_and(|rank| !rank.typo) {
                        hits.push(Hit::Heading(at, n));
                    }
                }
            }
            if row >= exact {
                hits.push(hit);
            }
        }
        hits
    }

    pub(crate) fn names_exactly(&self, query: &str) -> bool {
        let named = |name: &str, fits: &dyn Fn(&Item) -> bool| {
            let rows = self.tables.by_lower.get(name).into_iter().flatten();
            let rows = rows.chain(self.tables.link_names.get(name).into_iter().flatten());
            rows.into_iter().any(|&at| fits(&self.items[at]))
        };
        named(query, &|item| {
            !item.is_heading()
                && (item.lower == query || matches!(item.name_match(query), Some((0, _))))
        }) || KIND_TAGS
            .iter()
            .any(|tag| named(&format!("{query}{tag}"), &|item| !item.is_heading()))
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let parsed = filters::Query::parse(query);
        if parsed.filtered() {
            return self.filtered_hits(&parsed);
        }
        let found = self.search_ranks(&query.trim().to_lowercase());
        found.into_iter().map(|(at, _)| at).collect()
    }

    pub(super) fn search_ranks(&self, query: &str) -> Vec<(usize, Rank)> {
        let typed = Typed::new(query);
        // One letter is in almost every text. It finds names and the World's own words.
        let bodies = match query.chars().nth(1) {
            Some(_) => self.bodies.search(&typed),
            None => HashMap::new(),
        };
        self.ranked(&typed, query, bodies)
    }

    pub fn pin_candidates(&self, query: &str) -> Vec<usize> {
        let found = self.ranked(&Typed::new(query), query, HashMap::new());
        found.into_iter().map(|(at, _)| at).collect()
    }

    /// The best few names for a link, and how many notes match.
    pub fn search_best(&self, query: &str, best: usize) -> (Vec<usize>, usize) {
        if !self.tables.sections.contains_key(query)
            && let Some(total) = self.words.short_word_count(query)
        {
            let named = self.names_starting(query);
            if named.len() >= best {
                return (self.first(named, best), total);
            }
        }
        let found = self.rank(&Typed::new(query), query, |item| {
            item.searched() || item.note_role() == Some(Role::Session)
        });
        let total = found.len();
        (self.first(found, best), total)
    }

    fn first<R: Ord>(&self, mut found: Vec<(R, Origin, usize)>, best: usize) -> Vec<usize> {
        if found.len() > best {
            found.select_nth_unstable_by(best, |a, b| self.compare_hits(a, b));
            found.truncate(best);
        }
        found.sort_unstable_by(|a, b| self.compare_hits(a, b));
        found.into_iter().map(|(.., at)| at).collect()
    }

    /// The items with a name or alias that starts with `prefix`. An exact name is `false`.
    fn names_starting(&self, prefix: &str) -> Vec<(bool, Origin, usize)> {
        let starts = &self.tables.starts;
        let from = starts.partition_point(|(name, _)| name.as_str() < prefix);
        let rows = starts[from..].iter();
        let mut found: Vec<_> = rows
            .take_while(|(name, _)| name.starts_with(prefix))
            .map(|(name, at)| (*at, name != prefix))
            .collect();
        found.sort_unstable();
        found.dedup_by_key(|(at, _)| *at);
        found
            .into_iter()
            .map(|(at, partial)| (partial, self.items[at].origin(), at))
            .collect()
    }

    fn ranked(
        &self,
        typed: &Typed,
        query: &str,
        mut bodies: HashMap<usize, Rank>,
    ) -> Vec<(usize, Rank)> {
        let mut found = self.rank(typed, query, Item::searched);
        for (rank, _, at) in &mut found {
            if let Some(body) = bodies.remove(at) {
                *rank = (*rank).min(body);
            }
        }
        let bodies = bodies.into_iter();
        found.extend(bodies.map(|(at, rank)| (rank, self.items[at].origin(), at)));
        found.sort_unstable_by(|a, b| self.compare_hits(a, b));
        found.into_iter().map(|(rank, _, at)| (at, rank)).collect()
    }

    fn compare_hits<R: Ord>(
        &self,
        (rank, origin, at): &(R, Origin, usize),
        (other, source, pos): &(R, Origin, usize),
    ) -> std::cmp::Ordering {
        let order = (rank, origin).cmp(&(other, source));
        order.then_with(|| self.compare_items(*at, *pos))
    }

    fn rank(
        &self,
        typed: &Typed,
        query: &str,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<(Rank, Origin, usize)> {
        let mut candidates = self.words.candidates(typed);
        if let Some(section) = self.tables.sections.get(typed.phrase()) {
            candidates.extend(section);
            candidates.sort_unstable();
            candidates.dedup();
        }
        candidates
            .into_iter()
            .filter_map(|at| {
                let item = &self.items[at];
                if !wanted(item) {
                    return None;
                }
                let name = item.name_rank(typed);
                let section = || item.section.label().to_lowercase() == query;
                let name = matching::with_other(name, name.is_none_or(|r| r.typo) && section());
                let rank = if item.searched() || item.lower_body.contains(query) {
                    typed.with_text(name, &item.lower_body, 7)?
                } else {
                    name?
                };
                Some((rank, item.origin(), at))
            })
            .collect()
    }
}
