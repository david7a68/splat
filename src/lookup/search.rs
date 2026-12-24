//! One ranked search over the entries, the headings of notes, session notes and events.
use super::filters::{Op, Query};
use super::*;
use creature_filter::{Facet, Filter};
use matching::Postings;
use std::{cmp::Reverse, collections::BinaryHeap};

const KIND_TAGS: [&str; 5] = [
    " [action]",
    " [area of effect]",
    " [attitude]",
    " [condition]",
    " [hazard]",
];

/// One Latin letter is in almost every text, so it finds names. Another script can have a word
/// of one character.
fn one_letter(words: &str) -> bool {
    words.len() == 1
}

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
    first_lines: std::cell::RefCell<HashMap<usize, String>>,
    pub new_name: bool,
}

impl Snapshot {
    pub fn len(&self) -> usize {
        self.index.items.len() + self.written.notes.len()
    }

    pub fn find(self, query: String) -> Matches {
        let parsed = Query::parse(&query);
        let (index, text) = (&self.index, parsed.text.trim());
        let mut new_name = false;
        let hits = if parsed.filtered() {
            let notes = index.filtered_hits(&parsed);
            notes.into_iter().map(Hit::Entry).collect()
        } else if query.is_empty() {
            Vec::new()
        } else {
            let entries = index.ranked(&query, !one_letter(&query));
            let notes = self.written.ranks(&Typed::new(&query));
            let title = notes.first().map(|(rank, _)| *rank);
            new_name = title != Some(Rank::typed(0)) && !index.names_exactly(&query);
            let entries = entries
                .into_iter()
                .map(|(rank, _, at)| (rank, Hit::Entry(at)));
            let notes = notes.into_iter().map(|(rank, at)| (rank, Hit::Written(at)));
            let mut found: Vec<_> = entries.chain(notes).collect();
            found.sort_by_key(|(rank, _)| *rank);
            index.with_headings(found, &query)
        };
        let named = |hit: &&Hit| {
            matches!(hit, Hit::Entry(at) if index.items[*at].in_world()
                && matches!(index.items[*at].name_match(text), Some((0, _))))
        };
        Matches {
            ambiguous: index.shared_link_name(text) && hits.iter().filter(named).nth(1).is_some(),
            made: next_made(),
            terms: matching::search_terms(text, false),
            source: self,
            query,
            hits,
            lines: Default::default(),
            first_lines: Default::default(),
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
                let note = &self.source.written.notes[at];
                let words = note.visible_words();
                let lines = words.lines().filter(|line| !note.says(line));
                Some((matching::match_line(lines, &self.terms)?, None))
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
        let hit = *self.hits.get(row)?;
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
    /// The campaign's World notes that the words find, for a file picker.
    pub fn world_files(&self, words: &str) -> Vec<usize> {
        let query = Query::parse(words);
        let name = query.text.trim().to_lowercase();
        let mut rows = if !query.filtered() && one_letter(&name) {
            self.first(self.names_starting(&name), usize::MAX)
        } else {
            self.filtered_hits(&query)
        };
        rows.retain(|&at| self.items[at].in_world() && self.items[at].is_private());
        rows
    }

    pub fn compare_items(&self, left: usize, right: usize) -> std::cmp::Ordering {
        self.tables.order[left].cmp(&self.tables.order[right])
    }

    pub fn sort_positions(&self, positions: &mut [usize]) {
        positions.sort_by(|&a, &b| self.compare_items(a, b));
    }

    pub fn filter_options(&self, op: Op) -> &ChoiceList<usize> {
        &self.world_lists.filters[op as usize]
    }

    /// The campaign's notes that have this name or alias.
    pub fn notes_named(&self, name: &str) -> Vec<usize> {
        let name = name.trim().to_lowercase();
        let mentions = self.filter_options(Op::Mentions);
        let has_name = |&at: &usize| {
            let item = &self.items[at];
            let exact = || item.name_match(&name).is_some_and(|(tier, _)| tier == 0);
            item.is_private() && mentions.place(&at).is_some() && exact()
        };
        self.named_items(&name).filter(has_name).collect()
    }

    /// The one choice that a filter's value names.
    pub fn filter_target(&self, op: Op, value: &str) -> Option<usize> {
        if op == Op::Type {
            let name = world::type_label(&world::WorldType::from_words(value));
            let types = self.world_choices.get(&Facet::WorldType)?;
            return types.binary_search_by(|(label, _)| label.cmp(&name)).ok();
        }
        let lower = value.trim().to_lowercase();
        let path = lower.strip_suffix(".md");
        let mut found = self.named_items(path.unwrap_or(&lower)).filter(|at| {
            self.filter_options(op).place(at).is_some()
                && (path.is_none() || self.items[*at].entry.path.to_lowercase() == lower)
        });
        let at = found.next()?;
        let one = found.next().is_none() && self.files_with_id(self.items[at].entry.id).len() == 1;
        one.then_some(at)
    }

    /// The World notes that have the words and pass every filter.
    pub(super) fn filtered_notes(&self, query: &Query, filter: &Filter) -> Vec<usize> {
        let mut kind = Filter::default();
        let mut scopes: Vec<Vec<u32>> = Vec::new();
        for clause in &query.filters {
            let target = self.filter_target(clause.op, &clause.value);
            let Some(at) = target.filter(|_| clause.complete()) else {
                return Vec::new();
            };
            let found: Vec<usize> = match clause.op {
                Op::Type => {
                    let label = &self.world_choices[&Facet::WorldType][at].0;
                    if kind.is_empty() {
                        kind.toggle(Facet::WorldType, label);
                    } else if !kind.is_chosen(Facet::WorldType, label) {
                        return Vec::new();
                    }
                    continue;
                }
                Op::In => self
                    .contents(self.items[at].entry.id, true)
                    .into_iter()
                    .collect(),
                Op::Mentions => self.mentions_of(self.items[at].entry.id),
            };
            let world = &self.tables.world;
            let docs = found.iter().filter_map(|at| world.binary_search(at).ok());
            let mut docs: Vec<u32> = docs.map(|doc| doc as u32).collect();
            docs.sort_unstable();
            scopes.push(docs);
        }
        let facts = [filter, &kind].map(|filter| self.world_facts.filter_candidates(filter));
        let scoped = scopes.iter().map(|docs| Some(Postings::one(docs)));
        let text = query.text.trim().to_lowercase();
        let docs = Postings::narrowest(facts.into_iter().chain(scoped), |limit| {
            self.world_words.containing([text.as_str()], limit)
        });
        let docs = match docs {
            Some(docs) => docs.into_owned(),
            None => (0..self.tables.world.len() as u32).collect(),
        };
        let mut found = Vec::new();
        for doc in docs {
            let at = self.tables.world[doc as usize];
            let (item, facets) = (&self.items[at], &self.world_facets[doc as usize]);
            let mut holds = false;
            world_words(item, &mut |words| holds |= words.contains(&text));
            let scoped = scopes.iter().all(|scope| scope.binary_search(&doc).is_ok());
            if holds && scoped && kind.matches(facets) && filter.matches(facets) {
                found.push(at);
            }
        }
        found
    }

    fn filtered_hits(&self, query: &Query) -> Vec<usize> {
        let mut notes = self.filtered_notes(query, &Filter::default());
        self.sort_positions(&mut notes);
        let words = query.text.trim().to_lowercase();
        if !words.is_empty() {
            let tier = |&at: &usize| self.items[at].name_match(&words).map(|(tier, _)| tier);
            notes.sort_by_cached_key(|at| tier(at).unwrap_or(u8::MAX));
        }
        notes
    }

    /// A heading ranks as a name, after the entries with a name that fits as well.
    fn with_headings(&self, found: Vec<(Rank, Hit)>, query: &str) -> Vec<Hit> {
        let typed = Typed::new(query);
        let mut hits = Vec::new();
        for (rank, hit) in found {
            let Hit::Entry(at) = hit else {
                hits.push((rank, false, hit));
                continue;
            };
            let item = &self.items[at];
            for (n, (heading, _)) in item.headings().iter().enumerate() {
                let rank = typed.name(&heading.to_lowercase());
                hits.extend(rank.map(|rank| (rank, true, Hit::Heading(at, n))));
            }
            if item.searched() {
                hits.push((rank, false, hit));
            }
        }
        hits.sort_by_key(|&(rank, heading, _)| (rank, heading));
        hits.into_iter().map(|(.., hit)| hit).collect()
    }

    pub(crate) fn names_exactly(&self, query: &str) -> bool {
        let named = |at: usize| matches!(self.items[at].name_match(query), Some((0, _)));
        let tagged = |tag| self.titled(&format!("{query}{tag}")).next().is_some();
        self.named_items(query).any(named) || KIND_TAGS.into_iter().any(tagged)
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let parsed = Query::parse(query);
        if parsed.filtered() {
            return self.filtered_hits(&parsed);
        }
        let query = query.trim().to_lowercase();
        self.searched(self.ranked(&query, !one_letter(&query)))
    }

    /// The search by names and World words only.
    pub fn pin_candidates(&self, query: &str) -> Vec<usize> {
        self.searched(self.ranked(query, false))
    }

    fn searched(&self, found: Vec<(Rank, Origin, usize)>) -> Vec<usize> {
        let found = found.into_iter().map(|(.., at)| at);
        found.filter(|&at| self.items[at].searched()).collect()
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

    /// The items with a name that the words can be in. When `best` different names start with the
    /// words, only the campaign's own can have them later in the name.
    pub fn named_with(&self, words: &str, best: usize) -> Vec<usize> {
        let own = |at: &usize| self.items[*at].is_private();
        let starts = self.name_words.holding_phrase(&format!("\n{words}"));
        let enough = |campaign: bool| {
            let mut names = HashSet::new();
            let mut starts = starts.iter().filter(|at| !campaign || own(at));
            starts.any(|&at| names.insert(&self.items[at].lower) && names.len() >= best)
        };
        if enough(true) {
            return starts;
        }
        let mut found = self.name_words.holding_phrase(words);
        if enough(false) {
            found.retain(|at| own(at) || starts.binary_search(at).is_ok());
        }
        found
    }

    /// The notes that have the words in another way, the best first: in another order, with a typing
    /// fault, in a heading or in the text. The campaign's own come first.
    pub fn written_with(&self, words: &str, named: &[usize]) -> impl Iterator<Item = usize> {
        let wanted = |item: &Item| item.note_role() != Some(Role::Transcript);
        let found = match one_letter(words) {
            true => Vec::new(),
            false => self.rank(&Typed::new(words), words, wanted),
        };
        let found = found.into_iter().filter(|(.., at)| !named.contains(at));
        let found = found.map(|(rank, origin, at)| {
            let book = !self.items[at].is_private();
            Reverse((book, rank, origin, self.place_in_order(at), at))
        });
        let mut found: BinaryHeap<_> = found.collect();
        std::iter::from_fn(move || found.pop()).map(|Reverse((.., at))| at)
    }

    pub fn place_in_order(&self, at: usize) -> u32 {
        self.tables.order[at]
    }

    pub(super) fn first<R: Ord>(
        &self,
        mut found: Vec<(R, Origin, usize)>,
        best: usize,
    ) -> Vec<usize> {
        if found.len() > best {
            found.select_nth_unstable_by(best, |a, b| self.compare_hits(a, b));
            found.truncate(best);
        }
        found.sort_unstable_by(|a, b| self.compare_hits(a, b));
        found.into_iter().map(|(.., at)| at).collect()
    }

    /// The items with a name or alias that starts with `prefix`. An exact name is `false`.
    fn names_starting(&self, prefix: &str) -> Vec<(bool, Origin, usize)> {
        let names = self.tables.names.range(prefix.to_owned()..);
        let names = names.take_while(|(name, _)| name.starts_with(prefix));
        let mut found = BTreeMap::new();
        for (name, &at) in names.flat_map(|(name, rows)| rows.iter().map(move |at| (name, at))) {
            let item = &self.items[at];
            let aliases = || world::aliases(&item.entry).into_iter();
            if item.note_role() != Some(Role::Transcript)
                && (item.lower == *name
                    || item.in_world() && aliases().any(|alias| alias.to_lowercase() == *name))
            {
                let partial = found.entry(at).or_insert(true);
                *partial &= name != prefix;
            }
        }
        let found = found.into_iter();
        found
            .map(|(at, partial)| (partial, self.items[at].origin, at))
            .collect()
    }

    /// Every item with the words in its name, its World words or, when `deep`, its body.
    fn ranked(&self, query: &str, deep: bool) -> Vec<(Rank, Origin, usize)> {
        let typed = Typed::new(query);
        let mut found = self.rank(&typed, query, |_| true);
        if deep {
            let mut bodies = self.bodies.search(&typed);
            for (rank, _, at) in &mut found {
                *rank = bodies.remove(at).map_or(*rank, |body| body.min(*rank));
            }
            let bodies = bodies.into_iter();
            found.extend(bodies.map(|(at, rank)| (rank, self.items[at].origin, at)));
        }
        found.sort_unstable_by(|a, b| self.compare_hits(a, b));
        found
    }

    fn compare_hits<R: Ord>(
        &self,
        (rank, origin, at): &(R, Origin, usize),
        (other, source, pos): &(R, Origin, usize),
    ) -> std::cmp::Ordering {
        let order = (rank, origin).cmp(&(other, source));
        order.then_with(|| self.compare_items(*at, *pos))
    }

    pub(super) fn rank(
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
        let found = candidates.into_iter().filter(|&at| wanted(&self.items[at]));
        let found = found.filter_map(|at| {
            let item = &self.items[at];
            let name = item.name_rank(typed);
            let section = || item.section.label().to_lowercase() == query;
            let name = matching::with_other(name, name.is_none_or(|r| r.typo) && section());
            Some((typed.with_text(name, &item.lower_body, 7)?, item.origin, at))
        });
        found.collect()
    }
}
