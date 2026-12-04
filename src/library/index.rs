//! The Library's notes as its list reads them, made once for each set of notes (`Loaded::index`;
//! `Loaded::invalidate` drops it at a change), so a search, a filter, a count and a frame read
//! postings (sorted note positions) and never walk every note.
//!
//! - the words of each note's name, path and creature facts ([`WordIndex`]), for the search;
//! - each scope's notes, with its section counts and its unreadable counts, worked out in the one
//!   pass that makes the index;
//! - each scope's notes of each section, and its notes that cannot be read by the kind they seem
//!   to be: a list with no search and no filter is one of these postings as it is;
//! - each section's notes, for a search that names a section;
//! - the creatures by their facts ([`FactIndex`]), for the filter and a search's fact terms;
//! - each package's About note, and the packages that have an entry.
//!
//! [`LibraryIndex::find`] is the one search: it compares the sizes of the postings that can hold
//! every match (the scope, the section, the filter's narrowest fact, the search's narrowest fact
//! term, the documents its words can be in) before it reads any, reads only the smallest
//! ([`Postings::read`]), and tests only its notes ([`note`]), with the list's one rule
//! (`Note::search_rank` and the filters), so its matches and their order are the rule's. Its
//! answer, [`Found`], is the only way the page gets the list's notes: a count, a row's note and a
//! note's row. A note's position is its place in the notes, which are sorted by name, so a
//! posting is in the list's order.
use super::{Loaded, Note, Scope, Section};
use crate::matching::Postings;
use crate::matching::{Typed, WordIndex, words};
use splat::content::creature_filter::{Choices, FactIndex, Filter, Query, choices};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many notes a search tested, and how many an index build read: a test counts the
    /// work, not the time. [`note`] is the search's one way to read a note.
    pub static NOTES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count `count` notes read (tests only).
fn read(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    NOTES_READ.with(|read| read.set(read.get() + count));
    let _ = count;
}

/// Note `at` of `loaded`, read by a search: the one way `find` reads a note, so it counts.
fn note(loaded: &Loaded, at: u32) -> &Note {
    read(1);
    &loaded.notes[at as usize]
}

/// A note's path as the search reads it: without its file extension, which every note has, so
/// a search for `d` or `md` does not match every note.
pub(super) fn searched_path(path: &str) -> String {
    let lower = path.to_lowercase();
    match lower.strip_suffix(".md") {
        Some(stem) => stem.to_owned(),
        None => lower,
    }
}

/// Every section, in the sections column's order.
fn every_section() -> impl Iterator<Item = Section> {
    Section::GROUPS
        .iter()
        .flat_map(|(_, sections)| sections.iter().copied())
}

/// One scope's notes, and its counts.
struct ScopeNotes {
    /// Shared with the list's [`Found`] when it shows the whole scope.
    notes: Arc<[u32]>,
    /// The scope's notes of each section, shared the same way.
    by_section: HashMap<Section, Arc<[u32]>>,
    /// The scope's notes that cannot be read, by the kind they seem to be, shared the same way.
    by_unread_kind: HashMap<Section, Arc<[u32]>>,
    /// Each section's count of the scope's notes, in `every_section`'s order (`All`: the scope).
    counts: Vec<(Section, usize)>,
    /// Under Cannot be read: each kind's count of the scope's notes that cannot be read.
    unreadable: Vec<(Section, usize)>,
    /// The filter menu's choices among the scope's creatures, worked out when the menu first
    /// opens on this scope.
    choices: std::sync::OnceLock<Choices>,
}

impl ScopeNotes {
    fn new() -> Self {
        Self {
            notes: Arc::from([]),
            by_section: HashMap::new(),
            by_unread_kind: HashMap::new(),
            counts: every_section().map(|section| (section, 0)).collect(),
            unreadable: every_section().map(|section| (section, 0)).collect(),
            choices: std::sync::OnceLock::new(),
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

/// See the module's words.
pub struct LibraryIndex {
    words: WordIndex,
    scopes: HashMap<Scope, ScopeNotes>,
    /// Each section's notes in every scope: a search for a section's name finds them.
    sections: HashMap<Section, Vec<u32>>,
    facts: FactIndex,
    /// Each package's About: its first manifest note.
    abouts: HashMap<Uuid, usize>,
    /// The packages with an entry that is not their manifest.
    filled: HashSet<Uuid>,
    /// This index's own revision: what the list kept from it is worked out again for a new one.
    revision: crate::design::memo::Revision,
}

/// The list's notes for one search: best first, and where the matches found only with a typo
/// start. Only [`LibraryIndex::find`] makes one.
pub struct Found {
    notes: Arc<[u32]>,
    typo_from: usize,
    /// Each note's row, sorted by note: `row_of` in O(log n). None: the notes are in order.
    rows: Option<Vec<(u32, u32)>>,
    /// The index it was found in.
    revision: crate::design::memo::Revision,
}

impl Found {
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// The note on row `row`.
    pub fn note(&self, row: usize) -> Option<usize> {
        self.notes.get(row).map(|&at| at as usize)
    }

    /// The row of note `note`, if the list has it.
    pub fn row_of(&self, note: usize) -> Option<usize> {
        let note = u32::try_from(note).ok()?;
        match &self.rows {
            None => self.notes.binary_search(&note).ok(),
            Some(rows) => rows
                .binary_search_by_key(&note, |&(at, _)| at)
                .ok()
                .map(|at| rows[at].1 as usize),
        }
    }

    /// Where the matches found only with a typo start (`len` when none is).
    pub fn typo_from(&self) -> usize {
        self.typo_from
    }

    /// Whether these are the matches of `index`.
    pub fn of(&self, index: &LibraryIndex) -> bool {
        self.revision == index.revision
    }

    /// The notes, best first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn notes(&self) -> Vec<usize> {
        self.notes.iter().map(|&at| at as usize).collect()
    }
}

impl LibraryIndex {
    /// The index of `loaded`'s notes: one pass over them.
    pub fn new(loaded: &Loaded) -> Self {
        let notes = &loaded.notes;
        read(notes.len());
        let facets = loaded.facets();
        let number = |at: usize| u32::try_from(at).expect("fewer than 2^32 notes");
        let words = WordIndex::new(notes.len(), |at, add| {
            let note = &notes[at];
            add(&note.name().to_lowercase());
            add(&searched_path(&note.path));
            if let Some(facets) = &facets[at] {
                for value in facets.texts() {
                    add(&value.to_lowercase());
                }
            }
        });
        let mut scopes: HashMap<Scope, ScopeNotes> = HashMap::new();
        // Each scope's notes, its notes of each section, and its unreadable notes by kind.
        type Lists = (
            Vec<u32>,
            HashMap<Section, Vec<u32>>,
            HashMap<Section, Vec<u32>>,
        );
        let mut scope_notes: HashMap<Scope, Lists> = HashMap::new();
        let mut sections: HashMap<Section, Vec<u32>> = HashMap::new();
        let mut abouts = HashMap::new();
        let mut filled = HashSet::new();
        for (at, note) in notes.iter().enumerate() {
            let position = number(at);
            let section = note.section();
            sections.entry(section).or_default().push(position);
            let unread_kind = (section == Section::Unreadable).then(|| note.unreadable_kind());
            if let super::Owner::Package(module) = &note.owner {
                if note
                    .entry
                    .as_ref()
                    .is_some_and(|entry| entry.kind != "package")
                {
                    filled.insert(module.id);
                }
                if note.is_manifest() {
                    abouts.entry(module.id).or_insert(at);
                }
            }
            if note.is_manifest() {
                continue;
            }
            let unreadable = note.error.is_some().then(|| note.unreadable_kind());
            let mut add = |scope: Scope| {
                let (all, by_section, by_unread_kind) = scope_notes.entry(scope).or_default();
                all.push(position);
                by_section.entry(section).or_default().push(position);
                if let Some(kind) = unread_kind {
                    by_unread_kind.entry(kind).or_default().push(position);
                }
                scopes
                    .entry(scope)
                    .or_insert_with(ScopeNotes::new)
                    .count(section, unreadable);
            };
            add(Scope::All);
            add(match &note.owner {
                super::Owner::Builtin => Scope::Builtin,
                super::Owner::Package(module) => Scope::Package(module.id),
                super::Owner::Campaign(_) => Scope::Campaign,
            });
            if loaded.in_scope(note, Scope::Uses) {
                add(Scope::Uses);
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
        let facts = FactIndex::new(
            facets
                .iter()
                .enumerate()
                .filter_map(|(at, facets)| Some((number(at), facets.as_ref()?))),
        );
        Self {
            words,
            scopes,
            sections,
            facts,
            abouts,
            filled,
            revision: crate::design::memo::Revised::new(()).revision(),
        }
    }

    fn scope(&self, scope: Scope) -> Option<&ScopeNotes> {
        self.scopes.get(&scope)
    }

    /// How many notes `scope` shows.
    pub fn total(&self, scope: Scope) -> usize {
        self.scope(scope).map_or(0, |notes| notes.notes.len())
    }

    /// Each section's count of the notes in `scope` (`All` counts the whole scope), in the
    /// sections column's order.
    pub fn section_counts(&self, scope: Scope) -> Vec<(Section, usize)> {
        self.scope(scope).map_or_else(
            || every_section().map(|section| (section, 0)).collect(),
            |notes| notes.counts.clone(),
        )
    }

    /// Under Cannot be read: each kind's count of the notes in `scope` that cannot be read, in
    /// the sections column's order.
    pub fn unreadable_counts(&self, scope: Scope) -> &[(Section, usize)] {
        self.scope(scope).map_or(&[], |notes| &notes.unreadable)
    }

    /// The filter menu's choices: each fact's values among the creatures in `scope`, with how
    /// many have each. Worked out the first time a menu asks for them on this scope.
    pub fn choices(&self, loaded: &Loaded, scope: Scope) -> Choices {
        self.scope(scope).map_or_else(Choices::default, |notes| {
            notes
                .choices
                .get_or_init(|| {
                    let facets = loaded.facets();
                    choices(
                        notes
                            .notes
                            .iter()
                            .filter_map(|&at| facets[at as usize].as_ref()),
                    )
                })
                .clone()
        })
    }

    /// Package `package`'s About note.
    pub fn about(&self, package: Uuid) -> Option<usize> {
        self.abouts.get(&package).copied()
    }

    /// Whether package `package` has an entry that is not its manifest.
    pub fn has_entries(&self, package: Uuid) -> bool {
        self.filled.contains(&package)
    }

    /// The notes the list shows for `query` (lower case, trimmed) in `scope`'s `section` (an
    /// unreadable `kind` in the Cannot be read section) with `filter`, best first. A query
    /// always searches the whole scope.
    pub fn find(
        &self,
        loaded: &Loaded,
        (scope, section, unreadable_kind): (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
    ) -> Found {
        let filtering = (section == Section::Creatures || !query.is_empty()) && !filter.is_empty();
        let parsed = Query::parse(query);
        let typed = Typed::new(&parsed.words);
        // With no words and no facts, the rule keeps the section's notes (an unreadable kind's,
        // when nothing is typed): one of the scope's postings.
        let by_place = parsed.words.is_empty() && !parsed.names_facts();
        let kind = unreadable_kind.filter(|_| query.is_empty() && section == Section::Unreadable);
        let place = self.place(scope, section, kind);
        if by_place && !filtering {
            // The list is that posting as it is: in the list's order, read by no one.
            return Found {
                typo_from: place.len(),
                notes: place,
                rows: None,
                revision: self.revision,
            };
        }
        let mut sources = vec![Postings::one(
            self.scope(scope).map_or(&[][..], |notes| &notes.notes[..]),
        )];
        if by_place {
            sources.push(Postings::one(&place));
        }
        if filtering && let Some(facts) = self.facts.filter_candidates(filter) {
            sources.push(facts);
        }
        if let Some(facts) = self.facts.term_candidates(&parsed) {
            sources.push(facts);
        }
        if let Some(words) = self.word_candidates(&parsed.words, &typed) {
            sources.push(words);
        }
        let smallest = sources
            .into_iter()
            .min_by_key(Postings::bound)
            .expect("the scope is a source");
        let facets = loaded.facets();
        let mut found: Vec<(crate::matching::Rank, crate::lookup::Origin, u32)> = smallest
            .read()
            .iter()
            .filter_map(|&at| {
                let (i, n) = (at as usize, note(loaded, at));
                let kept = loaded.in_scope(n, scope)
                    && (!filtering || facets[i].as_ref().is_some_and(|f| filter.matches(f)))
                    && kind.is_none_or(|kind| n.unreadable_kind() == kind);
                let rank = n.search_rank(section, &parsed, &typed, facets[i].as_ref());
                let origin = crate::lookup::entry_origin(
                    n.entry.as_ref(),
                    matches!(n.owner, super::Owner::Campaign(_)),
                );
                Some((rank.filter(|_| kept)?, origin, at))
            })
            .collect();
        if !parsed.words.is_empty() {
            // Best first: the exact name, then a prefix, then a whole word, then each word in any
            // order (a creature's whole word and a word that only holds the search are one tier,
            // M3). A path, section or fact match comes next, and a typo comes last. The sort is
            // stable, so the list's order (by name) stays inside each rank and origin.
            found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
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
            typo_from,
            rows: Some(rows),
            revision: self.revision,
        }
    }

    /// The scope's notes of `section` (an unreadable `kind`'s, when one is given): the list with
    /// no search and no filter.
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

    /// The postings of the notes whose name, path, section or facts plain `words` can match
    /// (`search_rank`), not read yet: those the words can match in the name, path and facts
    /// ([`WordIndex::candidate_postings`]; for words of marks only, the notes with those marks,
    /// as each word is looked for on its own), and the sections whose label holds the words.
    /// None with no words.
    fn word_candidates<'a>(&'a self, phrase: &str, typed: &Typed) -> Option<Postings<'a>> {
        let mut found = self.words.candidate_postings(typed)?;
        if words(phrase).next().is_none() {
            let marks: String = phrase.chars().filter(|c| !c.is_whitespace()).collect();
            if let Some(holding) = self.words.phrase_postings(&marks) {
                found = found.and(holding);
            }
        }
        for section in every_section() {
            if section.label().to_lowercase().contains(phrase)
                && let Some(notes) = self.sections.get(&section)
            {
                found = found.and(Postings::one(notes));
            }
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Owner, Scope, Section};
    use super::*;
    use crate::persistence::{Campaign, Module};
    use splat::content::Entry;
    use splat::content::creature_filter::Facet;

    /// The list's search as it was before the index: every note of the catalogue tested with the
    /// one rule. The oracle the index's answer is held to.
    fn find_every(
        loaded: &Loaded,
        (scope, section, unreadable_kind): (Scope, Section, Option<Section>),
        query: &str,
        filter: &Filter,
    ) -> (Vec<usize>, usize) {
        let filtering = (section == Section::Creatures || !query.is_empty()) && !filter.is_empty();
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
                    && (!query.is_empty()
                        || section != Section::Unreadable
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

    /// A small generator, so the notes are the same on each run.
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

    /// A creature entry with these Stat block rows.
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

    /// The creatures' facts the generated notes take turns with.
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

    /// `count` notes over five owners, in name order as a load sorts them: creatures, spells
    /// and rules, notes that cannot be read, and each package's manifest.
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
        let campaign = Campaign {
            id: Uuid::new_v4(),
            name: "Ashen".into(),
            path: "/campaign".into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        };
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
                entry.path = path.clone();
                (Some(entry), None, String::new())
            };
            notes.push(Note {
                path,
                text: crate::design::memo::Revised::new(text),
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
            notes.push(Note {
                path: "Package.md".into(),
                text: crate::design::memo::Revised::new(String::new()),
                entry: Some(manifest),
                error: None,
                fault: None,
                manifest_gone: false,
                owner: Owner::Package(package.clone()),
            });
        }
        notes.sort_by_cached_key(|note| note.name().to_lowercase());
        let mut loaded = Loaded::fixture(notes);
        // The campaign can use what one package gives and every builtin entry.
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
        // The generated notes have what the cases look for, so no case passes on an empty list.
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
        // The counts and the About rows, against a count of every note.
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
            assert_eq!(index.choices(&loaded, scope), choices(creatures));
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
    fn a_search_reads_only_the_notes_its_words_or_facts_can_match() {
        // At the design size (100,000 Library notes) and at 1,000: the same search, filter and
        // count read the same notes, and only the notes of their narrowest posting.
        let mut reads = Vec::new();
        for count in [1_000, 100_000] {
            let mut seed = Seed(3);
            let (mut loaded, _) = notes(count, &mut seed);
            // Three rare creatures, found by their name, their fact and their habitat.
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
                entry.id = Uuid::new_v4();
                loaded.notes.push(Note {
                    path: format!("Creatures/Saltrunner {at}.md"),
                    text: crate::design::memo::Revised::new(String::new()),
                    entry: Some(entry),
                    error: None,
                    fault: None,
                    manifest_gone: false,
                    owner: Owner::Builtin,
                });
            }
            loaded.uses = None;
            NOTES_READ.with(|read| read.set(0));
            let index = loaded.index();
            let built = NOTES_READ.with(|read| read.replace(0));
            assert_eq!(built, loaded.notes.len(), "the index reads each note once");
            // Gargantuan: only the three are. Coastal: the three and every creature of any
            // habitat, so the filter alone reads many, and the words are the narrowest.
            let mut gargantuan = Filter::default();
            gargantuan.toggle(Facet::Size, "Gargantuan");
            let mut coastal = Filter::default();
            coastal.toggle(Facet::Habitat, "Coastal");
            let mut asked = Vec::new();
            for (place, query, filter) in [
                (
                    (Scope::All, Section::All, None),
                    "saltrun",
                    Filter::default(),
                ),
                (
                    (Scope::All, Section::All, None),
                    "saltrunner 2",
                    Filter::default(),
                ),
                (
                    (Scope::All, Section::All, None),
                    "saltrunnr",
                    Filter::default(),
                ),
                (
                    (Scope::All, Section::All, None),
                    "type:pirate",
                    Filter::default(),
                ),
                (
                    (Scope::Builtin, Section::Creatures, None),
                    "",
                    gargantuan.clone(),
                ),
                ((Scope::All, Section::All, None), "salt", coastal.clone()),
                // One letter is in most notes' words; the filter's posting is the smallest, so
                // the search starts there and reads three notes.
                ((Scope::All, Section::All, None), "d", gargantuan.clone()),
                (
                    (Scope::Builtin, Section::Creatures, None),
                    "d",
                    gargantuan.clone(),
                ),
            ] {
                crate::matching::POSTINGS_READ.with(|read| read.set(0));
                let found = index.find(&loaded, place, query, &filter);
                let read = NOTES_READ.with(|read| read.replace(0));
                let posted = crate::matching::POSTINGS_READ.with(|read| read.replace(0));
                assert!(
                    read <= 4 && posted <= 12 && !found.is_empty(),
                    "{query:?}: notes its words and facts do not match cost nothing more \
                     ({read} notes and {posted} postings read at {count})"
                );
                asked.push((read, posted, found.len()));
            }
            // The list's first view, the whole scope with no search, is its posting: it reads
            // no note, and a row and a note's row are each one step.
            for scope in [Scope::All, Scope::Builtin, Scope::Campaign] {
                let found =
                    index.find(&loaded, (scope, Section::All, None), "", &Filter::default());
                assert_eq!(found.len(), index.total(scope));
                let last = found.note(found.len() - 1).expect("the scope has notes");
                assert_eq!(found.row_of(last), Some(found.len() - 1));
            }
            assert_eq!(
                NOTES_READ.with(|read| read.replace(0)),
                0,
                "the whole scope reads no note"
            );
            // A section, and an unreadable kind with nothing typed, are their own postings too.
            for place in [
                (Scope::Builtin, Section::Creatures, None),
                (Scope::All, Section::Unreadable, Some(Section::Spells)),
            ] {
                let found = index.find(&loaded, place, "", &Filter::default());
                assert!(!found.is_empty(), "{place:?} has notes");
            }
            assert_eq!(
                (
                    NOTES_READ.with(|read| read.replace(0)),
                    crate::matching::POSTINGS_READ.with(|read| read.replace(0)),
                ),
                (0, 0),
                "a section reads no note and no posting"
            );
            // A count, an About row and the filter menu's choices read no note.
            let _ = index.total(Scope::All);
            let _ = index.section_counts(Scope::Uses);
            let _ = index.unreadable_counts(Scope::Builtin);
            assert_eq!(
                NOTES_READ.with(std::cell::Cell::get),
                0,
                "a count reads no note"
            );
            reads.push(asked);
        }
        assert_eq!(
            reads[0], reads[1],
            "the same notes and postings read at 1,000 and at 100,000 notes"
        );
    }
}
