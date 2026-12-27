//! One ranked search over the entries, the headings of notes, session notes and events.
use super::filters::{Kind, Op, Query};
use super::*;
use crate::matching::asked::Asked;
use crate::matching::fts::Vocabulary;
use crate::matching::shelf::{Answer, Form, RoaringBitmap, Texts};
use creature_filter::{Facet, Filter};
use std::{cmp::Reverse, collections::BinaryHeap};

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
    words: std::sync::OnceLock<WrittenWords>,
}

/// Their titles, their text, and which of them are events.
#[derive(Clone)]
struct WrittenWords {
    shelf: Shelf,
    /// The titles of the sessions, in lower case.
    titles: HashSet<String>,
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
                let lines = &mut words.shelf.lines;
                let title = note.title.to_lowercase();
                lines.replace(at, |add| add(&title));
                if matches!(note.place, WrittenIn::Session(_)) {
                    words.titles.remove(&self.notes[at].title.to_lowercase());
                    words.titles.insert(title);
                }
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
            let of = |text: fn(&Written) -> String| {
                matching::SearchIndex::new(self.notes.len(), |at, add| {
                    add(&text(&self.notes[at]).to_lowercase());
                })
            };
            let is_event = |at: &u32| {
                let place = &self.notes[*at as usize].place;
                matches!(place, WrittenIn::Event(_))
            };
            let (events, sessions): (_, RoaringBitmap) =
                (0..number(self.notes.len())).partition(is_event);
            let title = |at| self.notes[at as usize].title.to_lowercase();
            WrittenWords {
                titles: sessions.iter().map(title).collect(),
                events,
                sessions,
                shelf: Shelf {
                    lines: of(|note| note.title.clone()),
                    ..Default::default()
                },
                texts: of(Written::visible_words),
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

fn number(at: usize) -> u32 {
    u32::try_from(at).expect("fewer than 2^32 notes")
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub index: Arc<ContentIndex>,
    pub written: Arc<design::memo::Revised<WrittenNotes>>,
}

pub type Excerpt = (String, Option<world::Passage>);

/// The answer to one query, in the index that it was asked of.
pub(super) struct Matches {
    pub source: Snapshot,
    /// Two World notes have the typed name, so the DM chooses.
    pub ambiguous: bool,
    pub made: u64,
    pub query: String,
    entries: Answer,
    notes: Answer,
    pub hits: Vec<Hit>,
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

        // The same rank: a name comes before a heading, and an entry before a session or an event.
        // The text of a book comes after what the DM wrote.
        let mut found = Vec::new();
        for at in entries.found() {
            let (at, item) = (at as usize, &index.items[at as usize]);
            let place = (item.origin, index.place_in_order(at));
            if item.searched() {
                let rank = index.rank(&entries, at);
                let late = !item.is_private() && !rank.is_near();
                found.push(((rank, false, 2 * u8::from(late), place, 0), Hit::Entry(at)));
            }
            let headings = of.is_none().then(|| item.headings());
            for (n, (heading, _)) in headings.into_iter().flatten().enumerate() {
                let heading = heading.to_lowercase();
                let rank = entries.name_rank(number(at), &heading, false);
                // The note has a row of its own with these words.
                let own =
                    item.note_role() == Some(Role::Session) && words.titles.contains(&heading);
                let rank = rank.filter(|_| !own);
                let hit = Hit::Heading(at, n);
                found.extend(rank.map(|rank| ((rank, true, 0, place, n), hit)));
            }
        }
        let mut new_name = !query.is_empty() && of.is_none() && !index.names_exactly(&query);
        for at in notes.found() {
            let rank = words.shelf.rank(&notes, at, false);
            new_name &= rank != Rank::typed(0);
            let place = (Origin::Own, at);
            found.push(((rank, false, 1, place, 0), Hit::Written(at as usize)));
        }
        found.sort_unstable_by_key(|(key, _)| *key);
        let hits: Vec<_> = found.into_iter().map(|(_, hit)| hit).collect();
        // A heading is a row of its note, so it has no count of its own.
        let kind = |hit: &Hit| match *hit {
            Hit::Entry(at) => Some(Kind::Entry(index.items[at].section)),
            Hit::Heading(..) => None,
            Hit::Written(at) => Some(match self.written.notes[at].place {
                WrittenIn::Session(_) => Kind::Session,
                WrittenIn::Event(_) => Kind::Event,
            }),
        };
        let mut kinds: Vec<_> = Kind::ALL.map(|kind| (kind, 0)).into();
        for kind in hits.iter().filter_map(kind).filter(|_| of.is_none()) {
            let row = kinds.iter_mut().find(|(of, _)| *of == kind);
            row.into_iter().for_each(|(_, count)| *count += 1);
        }
        kinds.retain(|(_, count)| *count > 0);
        if kinds.len() < 2 {
            kinds.clear();
        }
        let named = |hit: &&Hit| {
            matches!(hit, Hit::Entry(at) if index.items[*at].in_world()
                && matches!(index.items[*at].name_match(text), Some((0, _))))
        };
        Matches {
            ambiguous: index.shared_link_name(text) && hits.iter().filter(named).nth(1).is_some(),
            made: next_made(),
            entries,
            notes,
            source: self,
            query,
            hits,
            kinds,
            lines: Default::default(),
            first_lines: Default::default(),
            new_name,
        }
    }
}

impl Matches {
    /// The words of the search in a row, to mark them.
    pub fn terms(&self, row: usize) -> Vec<String> {
        let words = |hit: &Hit| match *hit {
            Hit::Entry(at) | Hit::Heading(at, _) => self.entries.words(number(at)),
            Hit::Written(at) => self.notes.words(number(at)),
        };
        self.hits.get(row).map(words).unwrap_or_default()
    }

    /// The words that the line under the title of a row shows, and that its reader goes to: what the
    /// title does not say.
    pub fn line_words(&self, row: usize) -> Vec<String> {
        let words = |hit: &Hit| match *hit {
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
        self.hits.get(row).map(words).unwrap_or_default()
    }

    pub fn excerpt(&self, row: usize) -> Option<Excerpt> {
        let index = &self.source.index;
        let read = || match *self.hits.get(row)? {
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
        let (mut rows, answer) = self.world_found(words, &Filter::default());
        rows.retain(|&at| self.items[at].is_private());
        match answer {
            Some(answer) => rows.sort_by_cached_key(|&at| {
                let rank = self.rank(&answer, at);
                (rank, self.place_in_order(at))
            }),
            None => self.sort_positions(&mut rows),
        }
        rows
    }

    pub fn compare_items(&self, left: usize, right: usize) -> std::cmp::Ordering {
        self.tables.order[left].cmp(&self.tables.order[right])
    }

    pub fn sort_positions(&self, positions: &mut [usize]) {
        positions.sort_by(|&a, &b| self.compare_items(a, b));
    }

    pub fn filter_options(&self, op: Op) -> &ChoiceList<usize> {
        let lists = &self.world_lists;
        match op {
            Op::In => &lists.in_filter,
            Op::Mentions => &lists.mentions_filter,
            Op::Type => lists.types_filter.get_or_init(|| {
                let types = self.world_choices.get(&Facet::WorldType);
                let types = types.into_iter().flatten().enumerate();
                ChoiceList::new(types.map(|(i, (name, _))| (i, name.clone(), None)))
            }),
        }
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

    /// The campaign's note whose file has this name. Its own name can be another one.
    pub fn note_with_file(&self, name: &str) -> Option<usize> {
        let name = splat::content::links::fold(name);
        let mentions = self.filter_options(Op::Mentions);
        self.named_items(&name).find(|at| {
            let item = &self.items[*at];
            item.is_private() && mentions.place(at).is_some() && item.file_keys()[0] == name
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
            self.filter_options(op).place(at).is_some()
                && (path.is_none() || self.items[*at].entry.path.to_lowercase() == lower)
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
                        Some(Kind::Entry(section)) => self.tables.sections.get(&section).cloned(),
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

    /// The World notes that pass every filter and have each part of the words. A note with only a
    /// close spelling is there when no other note fits.
    pub fn world_found(&self, words: &str, filter: &Filter) -> (Vec<usize>, Option<Answer>) {
        let query = Query::parse(words);
        let asked = Asked::read(&query.text);
        let world = &self.tables.world_set;
        let passing = self.passing(&query, filter, &asked.facts);
        let of = passing.map_or_else(|| world.clone(), |passing| passing & world);
        let positions = |set: &RoaringBitmap| set.iter().map(|at| at as usize).collect();
        if !asked.has_words() {
            return (positions(&of), None);
        }
        let mut answer = self.shelf.look(asked, &self.texts, Some(&of));
        if answer.typed.is_empty() {
            let close = &mut answer;
            self.shelf.look_close(close, &self.texts, Some(&of), true);
            return (positions(&answer.close), Some(answer));
        }
        (positions(&answer.typed), Some(answer))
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
        let found = self.found(asked, &AllTexts(self), of.as_ref(), Item::searched);
        self.first(found, usize::MAX)
    }

    /// The same without the text of rules and creatures.
    pub fn pin_candidates(&self, words: &str) -> Vec<usize> {
        let found = self.found(Asked::read(words), &self.texts, None, Item::searched);
        self.first(found, usize::MAX)
    }

    /// The best few names for a link.
    pub fn search_best(&self, words: &str, best: usize) -> Vec<usize> {
        let wanted = |item: &Item| item.searched() || item.note_role() == Some(Role::Session);
        self.first(
            self.found(Asked::read(words), &self.texts, None, wanted),
            best,
        )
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
    /// fault, in a fact or in the text. The campaign's own come first.
    pub fn written_with(&self, words: &str, named: &[usize]) -> impl Iterator<Item = usize> {
        let wanted = |item: &Item| item.note_role() != Some(Role::Transcript);
        let found = self.found(Asked::read(words), &self.texts, None, wanted);
        let found = found.into_iter().filter(|(.., at)| !named.contains(at));
        let found = found.map(|(rank, origin, at)| {
            let book = !self.items[at].is_private();
            Reverse((book, rank, origin, self.place_in_order(at), at))
        });
        let mut found: BinaryHeap<_> = found.collect();
        std::iter::from_fn(move || found.pop()).map(|Reverse((.., at))| at)
    }

    /// Whether `written_with` has a note.
    pub fn is_written_with(&self, words: &str, named: &[usize]) -> bool {
        let answer = self.shelf.search(Asked::read(words), &self.texts);
        let mut found = answer.found().map(|at| at as usize);
        found.any(|at| self.items[at].note_role() != Some(Role::Transcript) && !named.contains(&at))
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

    fn compare_hits<R: Ord>(
        &self,
        (rank, origin, at): &(R, Origin, usize),
        (other, source, pos): &(R, Origin, usize),
    ) -> std::cmp::Ordering {
        let order = (rank, origin).cmp(&(other, source));
        order.then_with(|| self.compare_items(*at, *pos))
    }

    /// The items that have each part of the words, in no order.
    pub(super) fn found(
        &self,
        asked: Asked,
        texts: &impl Texts,
        of: Option<&RoaringBitmap>,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<(Rank, Origin, usize)> {
        let mut answer = self.shelf.look(asked, texts, of);
        let none = answer.typed.is_empty();
        self.shelf.look_close(&mut answer, texts, of, none);
        let found = answer.found().map(|at| at as usize);
        let found = found.filter(|&at| wanted(&self.items[at]));
        let rank = |at| (self.rank(&answer, at), self.items[at].origin, at);
        found.map(rank).collect()
    }
}
