//! Lookup: search and read any entry beside the current page, without navigating.
//! It covers built-in, package and campaign-owned entries in one index (T2.3), and the
//! campaign's plain notes, with each heading as its own result.
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use self::panel_view::Showing;
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, DuplicateCopy, IndexedEntry},
    design::{self, icons},
    history::{Step, Trail},
    library::{BuiltinName, presentation, view},
    persistence::{Campaign, Module},
    world::{self, Go, Nav, Reader, Role, lines::Line},
};
use splat::content::{Entry, Reference, creature_filter};
use splat_content::matching::choices::ChoiceList;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, mpsc},
};
use uuid::Uuid;

use crate::matching::{self, Rank, Typed, names_lower_word};

#[path = "lookup/filtered.rs"]
mod filtered;
#[path = "lookup/filters.rs"]
pub mod filters;
#[path = "lookup/incremental.rs"]
mod incremental;
#[path = "lookup/letters.rs"]
mod letters;
pub use letters::FileRows;
#[path = "lookup/short_names.rs"]
mod short_names;

/// Result rows before `Show all`, and the most rows its list shows before it scrolls.
const RESULTS_SHOWN: usize = 5;

/// How many result rows the list shows. `Show all` takes a line as tall as a row, so one match
/// more than `RESULTS_SHOWN` shows as a row in that room, not behind a click (round 27 FJ2).
fn rows_shown(matches: usize, show_all: bool) -> usize {
    if show_all || matches <= RESULTS_SHOWN + 1 {
        matches
    } else {
        RESULTS_SHOWN
    }
}
pub const RESULTS_LISTED: usize = 8;

pub const SEARCH_NAME: &str = "Search everything";

/// What an empty search finds, below the search field.
pub const SEARCH_HELP: &str = "Search built-in rules, every package, this campaign’s own entries, session notes and the timeline.";
/// After the help in the side panel, which Escape closes (a tile stays).
pub const PANEL_CLOSES: &str = "Press Escape to close.";

/// Where something the DM wrote lives, so that it can open there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WrittenIn {
    Session(Uuid),
    Event(String),
}

/// Something the DM wrote, for searching beside the books: a session's note or a timeline event.
#[derive(Clone, PartialEq)]
pub struct Written {
    pub title: String,
    pub detail: String,
    /// Shared: made once when the found notes are read, so a reader keeps the same words until
    /// they are read again.
    pub text: std::sync::Arc<str>,
    pub place: WrittenIn,
}

impl Written {
    /// The reader displays aliases and hides link targets and Markdown.
    /// Keep line boundaries for result excerpts and the jump into a note.
    pub fn visible_words(&self) -> String {
        self.text
            .lines()
            .map(world::lines::plain)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A new number for new matches (`Matches::made`).
pub(crate) fn next_made() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One line of the results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Hit {
    Entry(usize),
    /// A typed World note and a heading within its current revision.
    Heading(usize, usize),
    Written(usize),
}

/// True if `name` appears in `text` as whole words, in any case.
pub fn names_word(text: &str, name: &str) -> bool {
    names_lower_word(&text.to_lowercase(), &name.to_lowercase())
}

/// Something the DM wrote, in lower case and with its words, for search.
#[derive(Clone)]
struct WrittenSearch {
    title: String,
    text: String,
}

impl WrittenSearch {
    fn new(written: &Written) -> Self {
        Self {
            title: written.title.to_lowercase(),
            text: written.visible_words().to_lowercase(),
        }
    }

    /// How the note fits `typed`: the title, then the text, as `matching::Typed::with_text`
    /// ranks them.
    fn rank(&self, typed: &Typed) -> Option<Rank> {
        #[cfg(any(test, feature = "test-support"))]
        RANKED.with(|ranked| ranked.set(ranked.get() + 1));
        let title = typed.name(&self.title);
        typed.with_text(title, &self.text, 6)
    }
}

/// Each reading owns its search. Prepare large readings on a worker as
/// soon as they arrive. A query can share the same work if it arrives early.
#[derive(Clone, Default)]
struct WrittenNotes {
    notes: imbl::Vector<Written>,
    at: Arc<HashMap<WrittenIn, usize>>,
    search: std::sync::OnceLock<WrittenSearches>,
}

impl std::ops::Deref for WrittenNotes {
    type Target = imbl::Vector<Written>;
    fn deref(&self) -> &Self::Target {
        &self.notes
    }
}

impl WrittenNotes {
    fn searches(&self) -> &WrittenSearches {
        self.search
            .get_or_init(|| WrittenSearches::new(self.iter()))
    }

    fn find(&self, index: &ContentIndex, query: &str) -> (letters::Hits, bool) {
        if query.is_empty() {
            return (Default::default(), false);
        }
        let written = self.searches();
        let fresh = !index.names_exactly(query) && !written.has_title(query);
        let hits = if !index.sections.contains_key(query)
            && let Some(hits) = index.letters.find(&written.letters, query)
        {
            hits
        } else {
            self.ranked_hits(index, query).into()
        };
        (hits, fresh)
    }

    fn ranked_hits(&self, index: &ContentIndex, query: &str) -> Vec<Hit> {
        let entries = index.search_ranks(query);
        let written = self.searches();
        let typed = Typed::new(query);
        let notes = written_ranks(written, query);
        let results = merge_hits(&entries, &notes);
        // An exact note may also contain a matching heading. List every
        // exact title and alias before expanding any note's headings.
        let exact = entries.partition_point(|(_, rank)| *rank == Rank::typed(0))
            + notes.partition_point(|(_, rank)| *rank == Rank::typed(0));
        let mut hits = Vec::with_capacity(results.len());
        hits.extend_from_slice(&results[..exact]);
        for (row, hit) in results.into_iter().enumerate() {
            if let Hit::Entry(at) = hit {
                for (n, heading) in index.items[at].searchable_headings().iter().enumerate() {
                    if typed
                        .name(&heading.to_lowercase())
                        .is_some_and(|rank| !rank.typo)
                    {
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
}

#[derive(Clone, Default)]
struct WrittenSearches {
    notes: imbl::Vector<WrittenSearch>,
    letters: letters::Letters,
    words: matching::SearchIndex,
    /// Title count, including two sessions with the same name.
    titles: imbl::HashMap<String, usize>,
}

impl WrittenSearches {
    fn new<'a>(written: impl IntoIterator<Item = &'a Written>) -> Self {
        let notes: imbl::Vector<_> = written.into_iter().map(WrittenSearch::new).collect();
        let words = matching::SearchIndex::new(notes.len(), |at, add| {
            add(&notes[at].title);
            add(&notes[at].text);
        });
        let mut titles = imbl::HashMap::new();
        let mut letters = letters::Letters::default();
        for (at, note) in notes.iter().enumerate() {
            letters.written(at, note, letters::Change::Build);
            *titles.entry(note.title.clone()).or_insert(0) += 1;
        }
        Self {
            notes,
            words,
            letters,
            titles,
        }
    }

    fn replace(&mut self, at: usize, written: &Written) {
        let next = WrittenSearch::new(written);
        let before = &self.notes[at].title;
        if before != &next.title {
            if let Some(count) = self.titles.get_mut(before) {
                *count -= 1;
                if *count == 0 {
                    self.titles.remove(before);
                }
            }
            *self.titles.entry(next.title.clone()).or_insert(0) += 1;
        }
        self.words.replace(at, |add| {
            add(&next.title);
            add(&next.text);
        });
        let compare = |a: usize, b: usize| a.cmp(&b);
        self.letters
            .written(at, &self.notes[at], letters::Change::Remove(&compare));
        self.letters
            .written(at, &next, letters::Change::Add(&compare));
        self.notes.set(at, next);
    }

    fn has_title(&self, query: &str) -> bool {
        name_looked_up();
        self.titles.contains_key(query)
    }
}

// Results ranked by a search (`ContentIndex::search`, the found notes' search) on this thread,
// for a test that a search ranks the results its words can match and no other.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static RANKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The items whose match line was read (`ContentIndex::match_line`), for a cost check.
    pub static MATCH_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the DM wrote that has these words: the title, then the text, as
/// `matching::Typed::with_text` ranks them. True marks a result found only with a typo.
fn written_ranks(written: &WrittenSearches, query: &str) -> Vec<(usize, Rank)> {
    let typed = Typed::new(query);
    rank_candidates(written.words.candidates(&typed), |at| {
        Some((written.notes[at].rank(&typed)?, ()))
    })
    .map(|(rank, _, at)| (at, rank))
    .collect()
}

#[cfg(test)]
fn search_written(written: &WrittenSearches, query: &str) -> Vec<(usize, bool)> {
    written_ranks(written, query)
        .into_iter()
        .map(|(at, rank)| (at, rank.typo))
        .collect()
}

/// `search_written` as it ranked every note: the oracle the indexed search is held to.
#[cfg(test)]
fn search_written_every(written: &WrittenSearches, query: &str) -> Vec<(usize, bool)> {
    let typed = Typed::new(query);
    let mut found: Vec<(Rank, usize)> = written
        .notes
        .iter()
        .enumerate()
        .filter_map(|(at, note)| Some((note.rank(&typed)?, at)))
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .map(|(rank, at)| (at, rank.typo))
        .collect()
}

/// Rank candidates with the caller's tie-breaker, then by their position in the index.
fn rank_candidates<T: Ord>(
    candidates: impl IntoIterator<Item = usize>,
    mut rank: impl FnMut(usize) -> Option<(Rank, T)>,
) -> std::vec::IntoIter<(Rank, T, usize)> {
    let mut found: Vec<_> = candidates
        .into_iter()
        .filter_map(|at| {
            let (rank, tie) = rank(at)?;
            Some((rank, tie, at))
        })
        .collect();
    found.sort_unstable();
    found.into_iter()
}

/// Both lists already use the same ranks. Keep their own tie-breakers,
/// giving entries priority only at an equal rank.
fn merge_hits<R: Ord>(mut entries: &[(usize, R)], mut written: &[(usize, R)]) -> Vec<Hit> {
    let mut hits = Vec::with_capacity(entries.len() + written.len());
    while let (Some(entry), Some(note)) = (entries.first(), written.first()) {
        if entry.1 <= note.1 {
            hits.push(Hit::Entry(entry.0));
            entries = &entries[1..];
        } else {
            hits.push(Hit::Written(note.0));
            written = &written[1..];
        }
    }
    hits.extend(entries.iter().map(|e| Hit::Entry(e.0)));
    hits.extend(written.iter().map(|e| Hit::Written(e.0)));
    hits
}

/// Where an item came from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Entry,
    /// A plain note. Session front matter names the session in other notes, so its hash
    /// is part of the identity a single-file update must preserve.
    Note(Role, Option<u64>),
    /// A heading in a plain note: the note, and the heading's words.
    Heading(Uuid, String),
}

/// The campaign's notes and usable entries, as the one link rule reads them (`links::leads`).
impl splat::content::links::LinkIndex for ContentIndex {
    type At = usize;
    fn exact(&self, reference: &Reference) -> Option<usize> {
        self.position_of(reference)
    }
    fn named(&self, lower: &str) -> Vec<usize> {
        ContentIndex::named(self, lower)
    }
    fn origin(&self, at: usize) -> Option<usize> {
        let origin = splat::content::links::copy_origin(&self.items[at].entry)?;
        self.position_of(&origin)
    }
    fn campaign_own(&self, at: usize) -> bool {
        self.items[at].private
    }
}

/// The file a link is written in: its note's id and its path. The link resolver
/// (`ContentIndex::resolve_link`) takes this, not the id alone: a sync copy is another file with
/// the same id, and a link to a heading of its own note (`[[#Ford]]`) stays in the file it is
/// written in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteFile {
    id: Uuid,
    path: std::sync::Arc<str>,
}

impl NoteFile {
    /// Session notes have a path-based Lookup identity, independent of session_id.
    pub fn session(root: &std::path::Path, file: &std::path::Path) -> Self {
        let path = world::indexed_path(root, file);
        Self::new(world::note_id(&path), &path)
    }

    /// The file `entry` was read from.
    pub fn of(entry: &Entry) -> Self {
        Self::new(entry.id, &entry.path)
    }

    /// The file `path` of the note `id`.
    pub fn new(id: Uuid, path: &str) -> Self {
        Self {
            id,
            path: path.into(),
        }
    }

    /// The note's id.
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// The file's path, as the index keeps it.
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// The World page's group for every dated entry.
pub const HISTORY: &str = "History";

/// The World page's list, by group, with each row's position and how deep it sits.
pub type WorldGroups = BTreeMap<(u8, String), Vec<(usize, usize)>>;

struct Outline {
    headings: Vec<String>,
    counts: HashMap<crate::note_draft::headings::LinkHeading, usize>,
}

pub struct Item {
    pub entry: Entry,
    lower: String,
    pub subtitle: String,
    pub owner: String,
    /// Written for this campaign, not from a package.
    private: bool,
    pub section: presentation::Section,
    builtin: Option<BuiltinName>,
    from_sheet: bool,
    source: Source,
    /// Duplicate World results keep their paths so the DM can choose between equal names.
    duplicate_identity: bool,
    /// For notes and world entries, whose words can also be searched.
    lower_body: String,
    /// Only the original prose can mention a note. A profession or tag matching
    /// another note's name is searchable without creating a connection to it.
    mention_end: usize,
    /// The editor's heading order, including plain notes whose hits have their own items.
    outline: std::sync::OnceLock<Box<Outline>>,
    /// A note's or a world entry's text, one fact at a time.
    pub lines: Vec<Line>,
    /// A world entry's whole file text as the index read it: a hash, so a check can tell
    /// whether the file still holds the note on screen.
    source_text: Option<u64>,
    pub reminders: Vec<world::stories::Reminder>,
    /// This item's version: new with each item made, so each load of the index. An item does
    /// not change once its index is shared (`Arc<ContentIndex>`), so what a reader makes of its
    /// words once is kept by this revision (`design::memo`).
    revision: design::memo::Revision,
    /// The entry's `splat_reading`, read from its fields on the first ask (`Item::reading`),
    /// so the title and the reader read one value and a frame reads none.
    reading: std::sync::OnceLock<Option<splat::content::Reading>>,
    /// The note's card, made on the first ask and replaced with the item.
    card: std::sync::OnceLock<Box<card::Facts>>,
    properties: Option<Arc<world::properties::Cached>>,
}

/// A line on one page that links to another page or names it. With no line, only the page
/// is known: the name is in words that are not a line, such as code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mention {
    pub source: usize,
    pub line: Option<usize>,
}

/// The names and link keys of every mention target, made once for a load (`find_mentions`)
/// and kept with the index, so a changed note's mentions are read again from its text alone
/// (`MentionMatcher::of_source`). The targets and their names do not change while it is kept:
/// a change of a name, a path or an alias makes a new load (`ContentIndex::follow_step`).
#[derive(Default)]
struct MentionMatcher {
    /// The World entries (`world`), then the session notes, by item position.
    targets: Vec<usize>,
    /// A resolved link gives an item position. Find its slot in this matcher.
    by_position: HashMap<usize, usize>,
    /// Which group of targets each link key stands for.
    key_group: HashMap<String, usize>,
    /// Which group of targets each name (by its place in the matcher) stands for.
    name_group: Vec<usize>,
    /// Equal target lists are one group, so a name and a key of the same notes (`Inn` and
    /// `[[Inn]]`) are one walk.
    groups: Vec<Vec<usize>>,
    matcher: Option<aho_corasick::AhoCorasick>,
    /// Ids that two targets have (a second copy of a note): their mentions share one list.
    shared_ids: HashSet<Uuid>,
}

impl MentionMatcher {
    fn new(index: &ContentIndex) -> Self {
        // A session is a target too, so a Log line shows on the session it names.
        let sessions =
            (0..index.items.len()).filter(|&at| index.items[at].note_role() == Some(Role::Session));
        let targets: Vec<usize> = index.world.iter().copied().chain(sessions).collect();
        Self::for_targets(index, targets)
    }

    fn for_targets(index: &ContentIndex, targets: Vec<usize>) -> Self {
        use aho_corasick::AhoCorasick;
        // Which targets each link key and each name stands for, by the target's place in
        // `targets`, each once and in order.
        let add = |to: &mut Vec<usize>, target: usize| {
            if to.last() != Some(&target) {
                to.push(target);
            }
        };
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        let mut names: Vec<String> = Vec::new();
        let mut by_name: Vec<Vec<usize>> = Vec::new();
        let mut name_at: HashMap<String, usize> = HashMap::new();
        let mut ids = HashSet::new();
        let mut shared_ids = HashSet::new();
        for (target, &at) in targets.iter().enumerate() {
            let item = &index.items[at];
            if !ids.insert(item.entry.id) {
                shared_ids.insert(item.entry.id);
            }
            for key in item.file_keys() {
                add(by_key.entry(key).or_default(), target);
            }
            if item.entry.kind != "world" {
                continue;
            }
            let aliases = world::aliases(&item.entry);
            let own = std::iter::once(item.entry.name.as_str()).chain(aliases);
            for name in own.map(str::to_lowercase).filter(|name| !name.is_empty()) {
                let next = names.len();
                let at = *name_at.entry(name.clone()).or_insert(next);
                if at == next {
                    names.push(name);
                    by_name.push(Vec::new());
                }
                add(&mut by_name[at], target);
            }
        }
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut group_of: HashMap<Vec<usize>, usize> = HashMap::new();
        let mut group = |targets: Vec<usize>| {
            let next = groups.len();
            *group_of.entry(targets).or_insert_with_key(|targets| {
                groups.push(targets.clone());
                next
            })
        };
        let key_group: HashMap<String, usize> = by_key
            .into_iter()
            .map(|(key, targets)| (key, group(targets)))
            .collect();
        let name_group: Vec<usize> = by_name.into_iter().map(&mut group).collect();
        #[allow(
            clippy::expect_used,
            reason = "a matcher fails only past its size limits, far above the names of a campaign"
        )]
        let matcher = AhoCorasick::new(&names).expect("the names make one matcher");
        Self {
            by_position: targets
                .iter()
                .enumerate()
                .map(|(slot, &at)| (at, slot))
                .collect(),
            targets,
            key_group,
            name_group,
            groups,
            matcher: Some(matcher),
            shared_ids,
        }
    }

    /// The mentions that the item at `source` makes, by target (its place in `targets`), each
    /// target once and in the order the page names them: each line that names or links to the
    /// target, in line order, or the page alone. `walked` keeps, for each group of targets, the
    /// last text it was walked for, so a name said many times in one text walks its targets
    /// once.
    fn of_source(
        &self,
        source: usize,
        from: &Item,
        destinations: &[(usize, usize)],
        walked: &mut HashMap<usize, (usize, usize)>,
    ) -> Vec<(usize, Vec<Mention>)> {
        let Some(matcher) = &self.matcher else {
            return Vec::new();
        };
        if from.mention_end == 0 && destinations.is_empty() {
            return Vec::new();
        }
        // Every target that `text` names in whole words, or that one of `links` stands for.
        let mut texts = 0;
        let mut each_target = |text: &str, links: &[String], found: &mut dyn FnMut(usize)| {
            text_read();
            texts += 1;
            let mut walk = |group: usize| {
                if walked.insert(group, (source, texts)) != Some((source, texts)) {
                    for &target in &self.groups[group] {
                        target_visited();
                        found(target);
                    }
                }
            };
            for link in links {
                self.key_group.get(link).into_iter().for_each(|&g| walk(g));
            }
            for hit in matcher.find_overlapping_iter(text) {
                if matching::whole_words_at(text, hit.range()) {
                    walk(self.name_group[hit.pattern().as_usize()]);
                }
            }
        };
        // The targets the page mentions, in the order it names them, and their mentions.
        let mut page: Vec<(usize, Vec<Mention>)> = Vec::new();
        let mut on_page: HashMap<usize, usize> = HashMap::new();
        each_target(
            &from.lower_body[..from.mention_end],
            &world::links_in(&from.lower_body[..from.mention_end]),
            &mut |target| {
                if self.targets[target] != source && !on_page.contains_key(&target) {
                    on_page.insert(target, page.len());
                    page.push((target, Vec::new()));
                }
            },
        );
        if page.is_empty() && destinations.is_empty() {
            return page;
        }
        let mut destinations = destinations.iter().copied().peekable();
        for (number, line) in from.lines.iter().enumerate() {
            let mut record = |target, explicit| {
                if explicit && self.targets[target] != source && !on_page.contains_key(&target) {
                    on_page.insert(target, page.len());
                    page.push((target, Vec::new()));
                }
                if let Some(&at) = on_page.get(&target) {
                    let mentions = &mut page[at].1;
                    if mentions.last().map(|mention| mention.line) != Some(Some(number)) {
                        mentions.push(Mention {
                            source,
                            line: Some(number),
                        });
                    }
                }
            };
            each_target(line.lower(), line.links(), &mut |target| {
                record(target, false)
            });
            while let Some((_, at)) = destinations.next_if(|&(row, _)| row == number) {
                if let Some(&target) = self.by_position.get(&at) {
                    record(target, true);
                }
            }
        }
        for (_, mentions) in &mut page {
            if mentions.is_empty() {
                mentions.push(Mention { source, line: None });
            }
        }
        page
    }
}

/// Counts each text that the mention scan reads, so a test can hold its cost to the size of
/// the campaign (`find_mentions`).
fn text_read() {
    #[cfg(test)]
    TEXTS_READ.with(|count| count.set(count.get() + 1));
}

/// Counts each item made from a file's entry or note (`entry_item`, `note_items`): a load makes
/// one for each, and a change of one note one (`ContentIndex::followed`).
fn item_made() {
    #[cfg(any(test, feature = "test-support"))]
    ITEMS_MADE.with(|count| count.set(count.get() + 1));
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static ITEMS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The owner a result names for the campaign's own notes.
const CAMPAIGN_OWNER: &str = "Campaign";

/// Counts each World note a place-loop walk steps on (`find_place_loops`).
fn place_walked() {
    #[cfg(test)]
    PLACES_WALKED.with(|count| count.set(count.get() + 1));
}

/// Counts each target that the mention scan visits for a text (`find_mentions`).
fn target_visited() {
    #[cfg(test)]
    TARGETS_VISITED.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
thread_local! {
    static TEXTS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TARGETS_VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PLACES_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A hash for comparing text with what the index read.
pub(crate) fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One view's `unused_creatures`, with the index load and the query it was worked out for.
#[derive(Clone)]
struct UnusedKept {
    generation: u64,
    query: String,
    found: Arc<Vec<(Uuid, Uuid, String, String)>>,
}

// Creature names `unused_creatures` visited on this thread, for a test that an unchanged
// repaint visits none.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub(crate) static UNUSED_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The folder a file is in, as the Library names its owner (`library::OwnerKey`): the bundled
/// rules, a package, or the open campaign. Two packages can each hold `Creatures/Guard.md` under
/// one id, and only the folder tells the two files apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    Builtin,
    Package(Uuid),
    Campaign,
}

impl From<&crate::library::OwnerKey> for Folder {
    fn from(owner: &crate::library::OwnerKey) -> Self {
        match owner {
            crate::library::OwnerKey::Builtin => Self::Builtin,
            crate::library::OwnerKey::Package(id) => Self::Package(*id),
            crate::library::OwnerKey::Campaign(_) => Self::Campaign,
        }
    }
}

/// One entry as a row hands it on (a drag into a note or an encounter): the file (its folder and
/// its path there), the id the row knows it by, and the heading the row names. Never a name. The
/// Library's row and Lookup's row each make one (`library::Note`, `ContentIndex::entry_file`);
/// `ContentIndex::at_entry_file` finds that file again, or says why it cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryFile {
    pub folder: Folder,
    pub path: String,
    pub id: Uuid,
    pub heading: Option<String>,
}

impl EntryFile {
    /// A renamed entry keeps its single id. With copies, only the same file
    /// in the same folder may take its place in the reader.
    fn position_in(&self, index: &ContentIndex) -> Option<usize> {
        index.at_entry_file(self).ok().or_else(|| {
            let at = index.position(self.id)?;
            (self.heading.is_none()
                && index.files_with_id(self.id).len() == 1
                && index.folder_of(at) == self.folder)
                .then_some(at)
        })
    }
}

/// Every entry the active campaign can see, including all registered packages.
#[derive(Default)]
pub struct ContentIndex {
    pub spelling: crate::spelling::Vocabulary,
    pub campaign: Option<Campaign>,
    /// The Timeline belongs to the session folder, outside the searchable notes.
    pub(crate) timeline_folder: Option<PathBuf>,
    /// The packages it was loaded with, so an action can read the files again (`checked`).
    modules: Vec<Module>,
    pub items: imbl::Vector<Arc<Item>>,
    /// A heading is not a file. The same relative path may occur in several packages.
    locations: Arc<imbl::HashMap<crate::library::FileId, usize>>,
    /// Shared by successive snapshots as long as every link has the same possible targets.
    link_generation: u64,
    /// After a structural reload, only these link targets can have changed from missing
    /// to present or back. Body patches keep this comparison available to late readers.
    changed_links: Option<(u64, Arc<HashSet<String>>)>,
    usable: Option<imbl::HashSet<Uuid>>,
    package_owners: Arc<imbl::HashMap<Uuid, Uuid>>,
    by_id: Arc<imbl::HashMap<Uuid, usize>>,
    by_key: Arc<HashMap<String, usize>>,
    /// The files that have each key and each id, one item for each file, in item order
    /// (headings are no files). A sync conflict's copy is a second file with one key and one
    /// id; `by_key` and `by_id` hold only the last, so only these say whether one file has it.
    key_files: Arc<HashMap<String, Vec<usize>>>,
    id_files: Arc<imbl::HashMap<Uuid, Vec<usize>>>,
    spells: Arc<Vec<usize>>,
    creatures: Arc<Vec<usize>>,
    /// Lower-case file stems and paths in the campaign, as Obsidian finds a link's target.
    files: Arc<imbl::HashMap<String, Vec<usize>>>,
    /// Every name a note link can use for an item, in item order: its lower-case name, file
    /// stem and path, and its aliases. Headings are not link names.
    link_names: Arc<imbl::HashMap<String, Vec<usize>>>,
    /// Every item by its lower-case name, in item order: a bold name opens the one item of its
    /// words (`card::Destination::bold_name`).
    by_lower: Arc<imbl::HashMap<String, Vec<usize>>>,
    /// Different for each index this process loads, so a cache of its answers can tell when
    /// the index changed.
    generation: u64,
    /// What changed from the index before this one (`changed_since`).
    change: IndexChange,
    /// What the World notes still need (`world::checks`), made with the index on its own
    /// thread, so a page takes them with no work in proportion to the notes.
    world_checks: Arc<world::checks::Checks>,
    pub stories: world::stories::Stories,
    /// Creatures' Spellcasting resolved through this index. The index never changes, so it
    /// keeps them until it is replaced.
    spell_cache: crate::library::spells::SpellCache,
    /// The campaign's images, for an embed in a note the live reader draws.
    images: Arc<world::Images>,
    /// Plain world notes and world entries.
    world: Arc<imbl::Vector<usize>>,
    mentions: imbl::HashMap<Uuid, Vec<Mention>>,
    /// The targets' names and keys the mentions were found by, kept so that a changed note's
    /// mentions are found again from its own text (`replace_mentions`).
    mention_matcher: Arc<MentionMatcher>,
    /// New names since the load. Positions stay stable as new notes join the index.
    appended: incremental::Names,
    /// What each world entry is part of: each group's name as written, and the group when
    /// found.
    groups: imbl::HashMap<Uuid, Vec<(String, Option<usize>)>>,
    /// The world entries that are part of each entry.
    members: imbl::HashMap<Uuid, Vec<usize>>,
    /// The world entries whose place (`In`) is each entry, in World order.
    inside: imbl::HashMap<Uuid, Vec<usize>>,
    residents: imbl::HashMap<Uuid, Vec<usize>>,
    pub(crate) relationships: world::related::Relationships,
    /// The dated entries that concern each entry, oldest first.
    history: imbl::HashMap<Uuid, Vec<usize>>,
    /// World entries whose `In` chain leads back to themselves, each with its loop (in
    /// `place_loops`) and its place in it. Each one's list row shows `Place loop`; its reader
    /// shows the loop's warning (`place_loop_words`), made only when asked.
    place_loop: imbl::HashMap<Uuid, (usize, usize)>,
    /// Each place loop's notes, in `In` order.
    place_loops: Arc<Vec<Vec<usize>>>,
    /// The stamp of each file this index read, taken with its read (`FilesSeen`).
    files_seen: FilesSeen,
    pub errors: Vec<String>,
    /// The loot editor's tables and items, read the first time a page asks.
    loot: std::sync::OnceLock<Arc<splat_campaign::loot::Sources>>,
    /// Each World note's link problems in its list row's words, found the first time a result
    /// row asks. Any file change makes a new index, so this starts empty again (round 26 AE2).
    link_problems: std::sync::OnceLock<imbl::HashMap<usize, String>>,
    /// Each World note's fault, the one record its list row, the header's count and the count's
    /// menu read. Found the first time a page asks; a file change makes a new index (FI2).
    note_faults: std::sync::OnceLock<world::NoteFaults>,
    /// The lists World's value pickers offer (Stat block, Place, Part of), made with the index on
    /// the load's thread from the last load's (`WorldLists::follow`).
    world_lists: Arc<WorldLists>,
    pub broken_world: Vec<(String, String)>,
    pub duplicate_world: BTreeMap<String, Arc<[DuplicateCopy]>>,
    /// World notes whose name another World note also has, found once when the index loads, so
    /// a result or a chooser names their folder without a search on each frame.
    shared_world_names: Arc<imbl::HashMap<usize, (String, String)>>,
    /// Each session note's name as the Sessions page shows it (`sessions::Note::label`:
    /// `Session 1: The Crossing`), by the lower-case link that opens it (`session_names`). Read
    /// when the index loads; a file change, or a session's new number or title
    /// (`Sessions::refresh`), makes a new index (round 28 FC8).
    session_names: Arc<HashMap<String, String>>,
    /// The items' words, for a search (`search`): made with the items, as the index is made
    /// again on each change of the content.
    words: matching::SearchIndex,
    short_names: short_names::ShortNames,
    letters: letters::Letters,
    body_letters: imbl::Vector<u64>,
    /// Each campaign file's words and property values, as written (`link_texts`): a note whose
    /// words may name a file is one look-up here, not a read of every note, for a file's rename
    /// (`linking_candidates`).
    link_words: std::sync::OnceLock<matching::LiteralIndex>,
    bodies: Arc<crate::body_search::Bodies>,
    /// The items of each section, by its label in lower case: a search for a section's name
    /// finds its items (`search`).
    sections: Arc<imbl::HashMap<String, imbl::Vector<usize>>>,
    /// The world notes' words, made from the World list itself (`world`: a document is a place
    /// in it), so the World list's search reads only world notes (`world_groups`).
    world_words: matching::LiteralIndex,
    /// The World notes' facts (type, status, tags), by their place in `world`, and the index of
    /// them, made with `world_words`: the World filter's choices and its matches read these,
    /// not the notes (`world_groups_filtered`, `world_choices`).
    world_facets: imbl::Vector<creature_filter::Facets>,
    world_facts: Arc<creature_filter::FactIndex>,
    /// How many World notes have each fact's value, kept so a changed note counts out and in.
    world_counts: Arc<creature_filter::Counts>,
    /// The World filter's choices, sorted from the counts: the open menu reads them.
    world_choices: Arc<creature_filter::Choices>,
    /// Every item's exact names (`exact_names`), made with the search's index: whether a typed
    /// name is new is one look-up, not a walk of the items.
    exact_names: imbl::HashMap<String, usize>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// `shown_name` calls on this (the UI) thread.
    static SHOWN_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Runs of the note-fault scan (it reads every World note's body) on this thread.
    pub(crate) static FAULT_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs of the shared-name search, by campaign folder. The index loads on another thread, and
/// scenarios run side by side, so each counts under its own folder.
#[cfg(any(test, feature = "test-support"))]
static SHARED_NAME_SEARCHES: std::sync::Mutex<BTreeMap<std::path::PathBuf, usize>> =
    std::sync::Mutex::new(BTreeMap::new());

/// Among equal matches: the DM's own entry, then the book, then a sheet's copy.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Origin {
    Own,
    Book,
    Sheet,
}
// The rank is the declared order (`Ord` is derived): a reorder of the variants does not compile.
const _: () = assert!(
    (Origin::Own as u8) < (Origin::Book as u8) && (Origin::Book as u8) < (Origin::Sheet as u8)
);

pub fn entry_origin(entry: Option<&Entry>, private: bool) -> Origin {
    let from_sheet = entry.is_some_and(|entry| {
        entry.fields.contains_key("splat_character")
            || std::path::Path::new(&entry.path)
                .file_stem()
                .is_some_and(|stem| Uuid::parse_str(&stem.to_string_lossy()).is_ok())
    });
    origin(private, from_sheet)
}

fn origin(private: bool, from_sheet: bool) -> Origin {
    if from_sheet {
        Origin::Sheet
    } else if private {
        Origin::Own
    } else {
        Origin::Book
    }
}

impl Item {
    /// This item's version (see the field): a reader keys what it makes of the item by it.
    pub fn revision(&self) -> design::memo::Revision {
        self.revision
    }

    /// Plain note properties for the reader, if there are any to show.
    pub fn properties(&self) -> Option<&Arc<world::properties::Cached>> {
        self.properties
            .as_ref()
            .filter(|cached| !cached.fields.is_empty())
    }

    /// The entry's reading (its `splat_reading`, when it has a valid one), read once.
    pub fn reading(&self) -> Option<&splat::content::Reading> {
        self.reading
            .get_or_init(|| self.entry.reading().ok().flatten())
            .as_ref()
    }

    /// A package or campaign entry uses the reader's prose, including its summary, and
    /// World's plain words for links and table cells. Read only up to the matching section.
    pub(crate) fn entry_match_line(
        entry: &Entry,
        reading: Option<&splat::content::Reading>,
        terms: &[String],
    ) -> Option<String> {
        use crate::library::{creature, reader};
        let line_in = |markdown: &str| {
            let visible = markdown
                .lines()
                .filter(|line| !presentation::hidden_provenance_line(line))
                .collect::<Vec<_>>()
                .join("\n");
            let prose = splat::content::uses::without_comments(&visible);
            let lines = world::lines::lines(&prose, &entry.name, &HashMap::new());
            matching::match_line(lines.iter().map(Line::words), terms)
        };
        if let Some(line) = reading.and_then(|reading| line_in(&reading.summary)) {
            return Some(line);
        }
        if entry.kind == "spell"
            && let Some(line) = matching::match_line(reader::spell_search(entry).lines(), terms)
        {
            return Some(line);
        }
        // A %% comment can span headings. Keep HTML markers until the reader
        // has used them to exclude generated tables and source data.
        let visible = crate::note_editor::comments::without_comments(&entry.body);
        let body = presentation::reading_body(Some(entry), &visible);
        let sections = presentation::entry_sections(Some(entry), &body, &entry.name);
        let styled = reading.is_none() && creature::supports(entry, &sections);
        sections.into_iter().find_map(|section| {
            let source = section.title == "Source text";
            let prose = if styled {
                creature::section_prose(entry, &section)
            } else {
                if section.body.contains("<!-- splat:")
                    || (source
                        && (reading.is_some()
                            || reader::represented_item_source(entry, section.body)))
                {
                    return None;
                }
                section.body.into()
            };
            if prose.trim().is_empty() {
                return None;
            }
            if !source
                && !(entry.kind == "spell" && splat::content::spell::is_description(&section.title))
                && section.title != "Overview"
                && !section.title.eq_ignore_ascii_case(&entry.name)
                && let Some(line) = matching::match_line([&section.title], terms)
            {
                return Some(line);
            }
            line_in(&prose)
        })
    }

    /// Literal matches are the only ones a picker may accept without an explicit
    /// choice. A title wins ties with its own aliases, never with another file.
    fn literal_name(&self, words: &str) -> Option<(u8, Option<&str>)> {
        // A section is a search destination, never a file's name.
        if self.is_heading() {
            return None;
        }
        let title = matching::name_rank(&self.lower, words).map(|tier| (tier, None));
        if !self.in_world() || matches!(title, Some((0, _))) {
            return title;
        }
        title
            .into_iter()
            .chain(world::aliases(&self.entry).into_iter().filter_map(|alias| {
                Some((
                    matching::name_rank(&alias.to_lowercase(), words)?,
                    Some(alias),
                ))
            }))
            .min_by_key(|(tier, _)| *tier)
    }

    /// Tier from `matching::name_rank` and whether the match is an alias.
    pub fn name_match(&self, words: &str) -> Option<(u8, bool)> {
        self.literal_name(words)
            .map(|(tier, alias)| (tier, alias.is_some()))
    }

    pub fn matched_alias(&self, words: &str) -> Option<&str> {
        self.literal_name(words)?.1
    }

    /// How the name fits a search. A creature ranks in the one
    /// creature order (M3, `Typed::creature`), as every creature search ranks it; every other
    /// kind keeps its word tiers.
    fn name_rank(&self, typed: &Typed) -> Option<Rank> {
        let words = matching::words(&self.lower);
        if self.is_heading() {
            // Keep headings searchable after literal names and before prose.
            typed
                .name_with_words(&self.lower, words)
                .map(|rank| rank.max(Rank::typed(4)))
        } else if self.entry.kind == "creature" {
            typed.creature(&self.lower, words)
        } else if self.in_world()
            && let Some((tier, _)) = self.name_match(typed.phrase())
        {
            Some(Rank::typed(tier))
        } else {
            typed.name_with_words(&self.lower, words)
        }
    }

    fn spelling(&self, words: &mut crate::spelling::Vocabulary, add: bool) {
        if !self.is_builtin()
            && (!self.private
                || self.in_world()
                || matches!(self.entry.kind.as_str(), "creature" | "character"))
        {
            words.change(&self.entry, !self.private, add);
        }
    }

    fn origin(&self) -> Origin {
        origin(self.private, self.from_sheet)
    }

    /// Non-World entries use the shared full-text index. World has its own
    /// visible lines and source words. Loading and patching use the same split.
    fn indexed_body(&self) -> Option<&Entry> {
        (self.source == Source::Entry && !self.in_world()).then_some(&self.entry)
    }

    /// The World page lists it: a plain world note or a world entry.
    fn in_world(&self) -> bool {
        self.is_world_note() || self.entry.kind == "world"
    }

    /// Lookup's search finds it. What the DM wrote in a session has its own results, from the
    /// session page (`search_written`).
    fn searched(&self) -> bool {
        !matches!(self.note_role(), Some(Role::Session | Role::Transcript))
    }

    pub fn is_note(&self) -> bool {
        matches!(self.source, Source::Note(..))
    }

    fn outline(&self) -> &Outline {
        self.outline.get_or_init(|| {
            let body = world::edit::editor_body(&self.entry.body, &self.entry.name);
            let headings: Vec<_> = crate::note_draft::headings::headings(body)
                .iter()
                .map(|h| h.words.clone())
                .collect();
            let mut counts = HashMap::new();
            for words in &headings {
                *counts
                    .entry(crate::note_draft::headings::LinkHeading::heading(words))
                    .or_default() += 1;
            }
            Box::new(Outline { headings, counts })
        })
    }

    /// Typed World notes own search rows for their headings. Plain notes
    /// already have separate heading items.
    fn searchable_headings(&self) -> &[String] {
        if self.private && self.entry.kind == "world" {
            &self.outline().headings
        } else {
            &[]
        }
    }

    fn unique_heading(&self, words: &str) -> bool {
        let key = crate::note_draft::headings::LinkHeading::heading(words);
        self.outline().counts.get(&key) == Some(&1)
    }

    /// A heading of a note, which Lookup finds as its own item: not a file.
    pub fn is_heading(&self) -> bool {
        matches!(self.source, Source::Heading(..))
    }

    /// A file in the campaign's folder (not a package's, not a heading).
    pub fn is_campaign_file(&self) -> bool {
        self.private && !self.is_heading()
    }

    /// The hash of this world entry's whole file text as the index read it (`text_hash`).
    pub(crate) fn source_text(&self) -> Option<u64> {
        self.source_text
    }

    pub fn is_world_note(&self) -> bool {
        self.note_role() == Some(Role::World)
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn is_builtin(&self) -> bool {
        self.builtin.is_some()
    }

    /// What a plain note is for. Nothing, for an entry or a heading.
    pub fn note_role(&self) -> Option<Role> {
        match self.source {
            Source::Note(role, _) => Some(role),
            _ => None,
        }
    }

    /// What the subject is: the first paragraph of its text.
    pub fn summary(&self) -> &str {
        world::lines::summary(&self.lines)
    }

    pub(crate) fn result_detail(&self) -> String {
        self.result_detail_marked(None)
    }

    /// The source on result rows and on repeated pin names.
    pub fn source_label(&self) -> Option<&str> {
        if self.private {
            Some("Campaign")
        } else if let Some(name) = self.builtin {
            name.source()
        } else {
            Some(self.owner.as_str())
        }
    }

    /// The result detail with a fault mark (`⚠ Place not found`) before the optional summary,
    /// so a cut detail keeps the fault longest.
    pub fn result_detail_marked(&self, fault: Option<&str>) -> String {
        let source = self.source_label();
        // The file is what tells two duplicate rows apart, so it comes first and is cut last.
        let subtitle = if self.duplicate_identity {
            format!("{} · {}", self.entry.path, self.subtitle)
        } else {
            self.subtitle.clone()
        };
        let mut detail = presentation::list_subtitle(&subtitle, source);
        if let Some(fault) = fault {
            detail = format!("{detail} · {} {fault}", design::icons::WARN);
        }
        // A world page says what it is in its first paragraph.
        match self.summary() {
            "" => detail,
            summary => format!("{detail} · {summary}"),
        }
    }

    fn file_keys(&self) -> [String; 2] {
        file_keys(&self.entry.path)
    }
}

fn file_keys(path: &str) -> [String; 2] {
    let path = splat::content::links::fold(path.trim_end_matches(".md"));
    let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
    [stem, path]
}

/// The file part of a World field's wiki link. Its label is never a fallback name.
fn world_file(raw: &str) -> Option<String> {
    let link = raw.strip_prefix("[[")?.strip_suffix("]]")?;
    Some(
        link.split(['|', '#'])
            .next()?
            .trim()
            .trim_end_matches(".md")
            .to_lowercase(),
    )
}

/// World fields look for campaign files and aliases before package files. A plain
/// note or an ambiguous campaign link also hides a package file of that name.
fn world_files(catalogue: &Catalogue) -> HashMap<String, Option<Uuid>> {
    let mut campaign = HashMap::new();
    let mut packages = HashMap::new();
    if let Some(folder) = &catalogue.campaign_files {
        for path in folder.other_paths() {
            for key in file_keys(path) {
                campaign.insert(key, None);
            }
        }
    }
    for item in catalogue
        .entries
        .values()
        .chain(catalogue.duplicate_world())
    {
        let entry = &item.entry;
        let map = if item.private {
            &mut campaign
        } else {
            &mut packages
        };
        let aliases = world::aliases(entry)
            .into_iter()
            .filter(|_| item.private)
            .map(splat::content::links::fold);
        for key in file_keys(&entry.path).into_iter().chain(aliases) {
            let found = map.entry(key).or_insert(Some(entry.id));
            if *found != Some(entry.id) {
                *found = None;
            }
        }
    }
    packages.extend(campaign);
    packages
}

/// World entries with a Stat block, including broken links and copies. The value
/// supplies the label to show when the selected creature cannot join the fight.
pub fn world_stat_blocks(
    catalogue: &Catalogue,
) -> impl Iterator<Item = (&IndexedEntry, &serde_yaml_ng::Value, Option<Uuid>)> {
    let files = std::cell::OnceCell::new();
    catalogue
        .entries
        .values()
        .chain(catalogue.duplicate_world())
        .filter_map(move |item| {
            let npc = &item.entry;
            if npc.kind != "world" {
                return None;
            }
            let value = npc.fields.get("splat_world")?.get("creature")?;
            let id = if let Some(raw) = value.as_str() {
                if raw.trim().is_empty() {
                    return None;
                }
                if let Some(key) = world_file(raw) {
                    files
                        .get_or_init(|| world_files(catalogue))
                        .get(&key)
                        .copied()
                        .flatten()
                } else {
                    let matches = catalogue
                        .links()
                        .named(raw, |entry| entry.name.eq_ignore_ascii_case(raw));
                    match matches.as_slice() {
                        [entry] => Some(entry.id),
                        _ => None,
                    }
                }
            } else {
                let reference = serde_yaml_ng::from_value(value.clone()).ok()?;
                catalogue.resolve_ref(&reference).ok()
            };
            Some((item, value, id))
        })
}

/// Each session note's name as the Sessions page shows it (`sessions::Note::label`, round 28
/// FC8), by the lower-case link a note uses for it: its path from the campaign root without
/// `.md`, and its bare file stem only when no other note of the campaign (`paths`) has that
/// stem, so a link's words and the note it opens agree.
fn session_names<'a>(
    campaign: Option<&Campaign>,
    folder: Option<&std::path::Path>,
    paths: impl Iterator<Item = &'a str>,
) -> HashMap<String, String> {
    let (Some(campaign), Some(folder)) = (campaign, folder) else {
        return HashMap::new();
    };
    let stem_of = |path: &str| {
        let path = path.trim_end_matches(".md").to_lowercase();
        path.rsplit('/').next().unwrap_or(&path).to_owned()
    };
    let mut stems: HashMap<String, usize> = HashMap::new();
    for path in paths {
        *stems.entry(stem_of(path)).or_default() += 1;
    }
    let mut names = HashMap::new();
    for note in crate::session_notes::list_notes(folder) {
        let label = note.label();
        let stem = note.link().to_lowercase();
        if let Ok(path) = note.path.strip_prefix(&campaign.path) {
            let path = path.to_string_lossy().replace('\\', "/");
            names.insert(path.trim_end_matches(".md").to_lowercase(), label.clone());
        }
        if stems.get(&stem).copied().unwrap_or(0) <= 1 {
            names.insert(stem, label);
        }
    }
    names
}

/// What changed on disk since the index was read, as the code that wrote it knows it: what the
/// next index must take in (`Lookup::files_written`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Changed {
    #[default]
    Nothing,
    /// Each written file, by its owner and path within that owner.
    Notes(BTreeSet<crate::library::FileId>),
    /// A folder or a change that can affect the whole catalogue.
    Everything,
}

impl Changed {
    pub fn note(campaign: Uuid, path: &str) -> Self {
        Self::file(crate::library::OwnerKey::Campaign(campaign), path)
    }

    pub fn file(owner: crate::library::OwnerKey, path: &str) -> Self {
        Self::Notes(BTreeSet::from([(owner, path.to_owned())]))
    }

    pub fn add(&mut self, other: Changed) {
        match (&mut *self, other) {
            (_, Self::Nothing) | (Self::Everything, _) => {}
            (Self::Notes(files), Self::Notes(more)) => files.extend(more),
            (_, change) => *self = change,
        }
    }
}

/// What changed from one index to the next, for a page that keeps what it made from the index:
/// these World notes changed since the previous generation, or the list may have moved.
/// A page whose index is not `since` takes everything (`ContentIndex::changed_since`).
#[derive(Clone, Debug, Default, PartialEq)]
enum IndexChange {
    #[default]
    Everything,
    Notes {
        since: u64,
        at: Vec<usize>,
    },
}

/// The words a search and the World list find an item by: its name and its text. A load
/// (`index_words`) and a patch (`world_note_changed`) both read an item's words here; its facts
/// come from `world::facets`, its mentions from `MentionMatcher::of_source` and its history
/// from `find_history`, the same for both.
fn note_words(item: &Item, add: &mut dyn FnMut(&str)) {
    add(&item.lower);
    add(item.lower_body.as_str());
}

/// Directory paths are searchable only in World. Keep Lookup ranking unchanged.
fn world_words(item: &Item, add: &mut dyn FnMut(&str)) {
    note_words(item, add);
    add(&item.entry.path.to_lowercase());
}

/// The words a file's rename finds a linking note by (`linking_candidates`): a campaign file's
/// body and each key and value of its properties, in lower case. Both the initial index
/// (`link_words`) and a patch (`follow_files`) read them here.
fn link_texts(item: &Item, add: &mut dyn FnMut(&str)) {
    fn values(value: &serde_yaml_ng::Value, add: &mut dyn FnMut(&str)) {
        use serde_yaml_ng::Value;
        match value {
            Value::String(words) => add(&words.to_lowercase()),
            Value::Number(number) => add(&number.to_string()),
            Value::Bool(_) | Value::Null => {}
            Value::Sequence(list) => list.iter().for_each(|value| values(value, add)),
            Value::Mapping(map) => map.iter().for_each(|(key, value)| {
                values(key, add);
                values(value, add);
            }),
            Value::Tagged(tagged) => values(&tagged.value, add),
        }
    }
    if item.is_campaign_file() {
        if item.note_role() == Some(Role::Session) {
            add(&item.lower_body);
        }
        add(&item.entry.body.to_lowercase());
        crate::link_rename::escaped_paths(&item.entry.body, add);
        for (key, value) in item.entry.fields.iter() {
            values(key, add);
            values(value, add);
        }
    }
}

/// What the index does with one changed campaign file (`ContentIndex::follow_step`).
enum FollowStep {
    /// The file's note, made again by the load's own functions (`entry_item`, `note_items`),
    /// and the errors the file now gives: every table follows it (`follow_files`).
    Patch {
        at: usize,
        item: Box<Item>,
        errors: Vec<String>,
        /// The file read and its stamp, taken with the read (`FilesSeen::read`).
        seen: (PathBuf, Option<world::Stamp>),
    },
    /// A change the tables cannot follow note by note, and why: the index is loaded again.
    /// The reason is read by the tests, which check each case goes the way it should.
    FullLoad(#[cfg_attr(not(test), allow(dead_code))] &'static str),
    /// A note was already parsed before we found the need to reload (for
    /// instance, its aliases changed). Carry its properties into the scan.
    ReloadNote {
        at: usize,
        item: Box<Item>,
        seen: (PathBuf, Option<world::Stamp>),
        #[cfg_attr(not(test), allow(dead_code))]
        why: &'static str,
    },
}

/// Whether a value holds a mapping with a `link`: the load resolves such a link against every
/// entry (`list_formats::resolve`), which one changed file cannot.
fn has_link_mapping(value: &serde_yaml_ng::Value) -> bool {
    match value {
        serde_yaml_ng::Value::Mapping(mapping) => {
            mapping.contains_key("link") || mapping.values().any(has_link_mapping)
        }
        serde_yaml_ng::Value::Sequence(values) => values.iter().any(has_link_mapping),
        serde_yaml_ng::Value::Tagged(tagged) => has_link_mapping(&tagged.value),
        _ => false,
    }
}

/// What other notes read of a World note, besides its text: its identity, its names, where it
/// is listed and what it links to by its fields. Equal for a change the tables follow note by
/// note (`ContentIndex::follow_step`).
#[allow(clippy::type_complexity)]
fn identity(
    item: &Item,
) -> (
    (Uuid, &str, &str, &str, Option<&String>, Vec<&str>),
    (
        [Option<&serde_yaml_ng::Value>; 2],
        Vec<&serde_yaml_ng::Value>,
        world::WorldType,
        &str,
        &'static str,
        Source,
    ),
    (bool, bool, bool, bool, bool, bool, Option<Vec<String>>),
) {
    let world = |key: &str| {
        item.entry
            .fields
            .get("splat_world")
            .and_then(|world| world.get(key))
    };
    (
        (
            item.entry.id,
            item.entry.name.as_str(),
            item.entry.path.as_str(),
            item.entry.kind.as_str(),
            item.entry.key.as_ref(),
            world::aliases(&item.entry),
        ),
        (
            [world("in"), world("home")],
            world::part_of(&item.entry),
            world::world_type(&item.entry),
            item.lower.as_str(),
            item.section.label(),
            item.source.clone(),
        ),
        (
            item.private,
            item.is_builtin(),
            item.from_sheet,
            item.duplicate_identity,
            item.in_world(),
            item.searched(),
            // A plain note's headings are items of their own.
            item.is_note().then(|| {
                world::headings(&item.entry.body)
                    .into_iter()
                    .filter(|heading| !heading.eq_ignore_ascii_case(&item.entry.name))
                    .collect::<Vec<_>>()
            }),
        ),
    )
}

/// What a catalogue entry's item is made from besides the entry (`entry_item`).
struct ItemSource<'a> {
    /// The owner's name as a result shows it (`Campaign`, a package's name).
    owner: String,
    private: bool,
    builtin: bool,
    /// Two files claim the entry's id (a sync conflict's copy).
    duplicate_identity: bool,
    session_names: &'a HashMap<String, String>,
}

/// Search visible World text fields and tags in addition to aliases and prose.
/// Use the same values when explaining a search result.
fn world_details(entry: &Entry) -> impl Iterator<Item = (&'static str, &str)> {
    let fields = entry.fields.get("splat_world");
    let words = splat::content::formats::WORLD_FIELDS
        .iter()
        .filter_map(move |&(key, _)| {
            let value = fields?.get(key)?.as_str()?.trim();
            let field = world::InlineField::of_key(key)?;
            (!value.is_empty()).then(|| (field.name(), value))
        });
    let tags = world::properties::tags(&entry.fields)
        .into_iter()
        .map(|tag| ("Tags", tag));
    let relationships = world::link_values(entry, "relationships")
        .iter()
        .filter_map(|value| {
            let (label, _) = world::named_relationship(value.as_str()?)?;
            Some(("Relationships", label))
        });
    words.chain(tags).chain(relationships)
}

/// The item of one catalogue entry: the one way the load makes it, and the way a changed
/// World entry's item is made again (`ContentIndex::followed`). A World entry is finished by
/// `finish_world_entry`.
fn entry_item(entry: Entry, from: ItemSource) -> Item {
    item_made();
    const FROM_SHEET: &str = "From a character sheet";
    // A spell copied from a character sheet is not the book's text. It sorts after.
    let from_sheet = entry.fields.contains_key("splat_character")
        || Uuid::parse_str(
            std::path::Path::new(&entry.path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref(),
        )
        .is_ok();
    let world = entry.kind == "world";
    let mut lower_body = if world {
        crate::body_search::prose(&entry).to_lowercase()
    } else {
        String::new()
    };
    let mention_end = lower_body.len();
    if world {
        for (_, words) in world_details(&entry) {
            lower_body.push('\n');
            lower_body.push_str(&words.to_lowercase());
        }
    }
    Item {
        revision: design::memo::Revised::new(()).revision(),
        reading: std::sync::OnceLock::new(),
        card: std::sync::OnceLock::new(),
        properties: None,
        outline: Default::default(),
        duplicate_identity: from.duplicate_identity,
        lower: entry.name.to_lowercase(),
        subtitle: if from.duplicate_identity {
            format!(
                "{} · {} Same {} in two files",
                presentation::subtitle(&entry),
                icons::WARN,
                crate::world::IdentityNoun::of(&entry).word()
            )
        } else {
            presentation::subtitle(&entry)
        },
        owner: if from_sheet {
            FROM_SHEET.to_owned()
        } else {
            from.owner
        },
        private: from.private,
        section: presentation::Section::for_entry(&entry),
        builtin: from.builtin.then_some(BuiltinName::Alone),
        from_sheet,
        source: Source::Entry,
        lower_body,
        mention_end,
        lines: if world {
            world::lines::lines(&entry.body, &entry.name, from.session_names)
        } else {
            Vec::new()
        },
        source_text: None,
        reminders: Vec::new(),
        entry,
    }
}

/// A campaign's World entry, finished with its file: the hash of the file's whole text as it
/// was read (`text`; None when the reading changed under the load), and its body with each
/// short link named as the reader shows it. An embed of a note stays as written.
fn finish_world_entry(
    item: &mut Item,
    text: Option<&str>,
    images: &world::Images,
    session_names: &HashMap<String, String>,
) {
    item.source_text = text.map(text_hash);
    if world::stories::is_story(item)
        && let Some(text) = text
    {
        item.reminders = world::stories::read(text);
    }
    if item.private {
        item.outline();
    }
    item.entry.body =
        world::with_named_links_keeping_embeds(&item.entry.body, images, session_names).into();
}

/// The Lookup items for one plain note: the note, then one for each heading.
fn note_items(
    note: world::PlainNote,
    owner: &str,
    images: &world::Images,
    session_names: &HashMap<String, String>,
) -> Vec<Item> {
    item_made();
    let subtitle = match note.role {
        Role::World => "World note",
        Role::Session => "Session note",
        Role::Transcript => "Transcript",
    };
    let (body, lines) = world::lines::indexed_note(&note, images, session_names);
    let item = |entry: Entry, subtitle: String, lower_body: String, source: Source| Item {
        lower: entry.name.to_lowercase(),
        subtitle,
        owner: owner.to_owned(),
        private: true,
        section: presentation::Section::World,
        builtin: None,
        from_sheet: false,
        source,
        duplicate_identity: false,
        mention_end: lower_body.len(),
        lower_body,
        lines: Vec::new(),
        source_text: None,
        reminders: Vec::new(),
        revision: design::memo::Revised::new(()).revision(),
        reading: std::sync::OnceLock::new(),
        card: std::sync::OnceLock::new(),
        properties: None,
        outline: Default::default(),
        entry,
    };
    let headings = world::headings(&body);
    let mut entry = world::note_entry(&note.path, &note.name, body);
    // A plain note's properties: its aliases name it for links (`link_names`, `files`) as a
    // World entry's do, and its aliases and tags are words the search finds.
    let mut lower_body = String::new();
    if let Some(properties) = &note.properties {
        let fields = &properties.fields;
        entry.fields = fields.clone();
        for word in world::aliases(&entry)
            .into_iter()
            .chain(world::properties::tags(fields))
        {
            lower_body.push_str(word);
            lower_body.push(' ');
        }
    }
    lower_body.push_str(&splat::content::uses::without_comments(&note.body));
    let mut main = item(
        entry,
        subtitle.to_owned(),
        lower_body.to_lowercase(),
        Source::Note(note.role, note.session_front),
    );
    main.lines = lines;
    main.source_text = Some(note.source_text);
    main.properties = note.properties;
    let mut items = Vec::new();
    for heading in headings {
        // A note's own title is the note.
        if heading.eq_ignore_ascii_case(&note.name) {
            continue;
        }
        let name = heading.clone();
        let path = format!("{}#{heading}", note.path);
        items.push(item(
            world::note_entry(&path, &name, String::new()),
            format!("Heading in {}", note.name),
            String::new(),
            Source::Heading(main.entry.id, heading),
        ));
    }
    items.push(main);
    items
}

impl Item {
    /// Is this a note of the campaign's own, read from its folder, not a package's entry?
    pub fn is_campaign_note(&self) -> bool {
        self.private
    }
}

/// The Reader marks this destination with a warning. Editors can repair it.
pub const MISSING_LINK: &str = "splat-missing:";

/// How the Reader draws one `[[link]]` (`ContentIndex::wiki_link`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikiLink {
    /// Plain words in its place.
    Words(String),
    /// A link: its destination, and the words it shows when it has none of its own.
    Link { destination: String, words: String },
}

impl WikiLink {
    /// Read the same target before and after the campaign index arrives.
    pub fn target(raw: &str) -> String {
        raw.trim_end_matches('\\').trim().replace(['<', '>'], "")
    }
}

/// Add `position` to a list of positions that are added in order, once: compares with the last
/// one only, so a name that many notes share costs one compare per note, never a walk.
fn push_once(positions: &mut Vec<usize>, position: usize) {
    debug_assert!(positions.last().is_none_or(|&last| last <= position));
    if positions.last() != Some(&position) {
        positions.push(position);
    }
}

/// What a relative Markdown link (`[Gate](Gate.md)`) names, by the reader's rule
/// (`ContentIndex::relative_link`). `section` is `#` and the heading, or empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelativeLink {
    /// The note at this place in the index.
    Note(usize, String),
    /// A path from the note's folder (`./`, `../`) where there is no note: `shown` is the path
    /// as placed, or as written when it leaves the campaign's folder.
    Missing(String, String),
    /// No note at that path: the path is read as a name, as a `[[link]]` is.
    Name(String, String),
}

impl RelativeLink {
    /// The note and heading to follow, or the path to mark as missing. An
    /// explicit sibling that does not exist must never become a name search.
    pub fn target(self, index: &ContentIndex) -> Result<String, String> {
        match self {
            Self::Note(at, section) => {
                let path = index.items[at].entry.path.as_str();
                let path = path.strip_suffix(".md").unwrap_or(path);
                Ok(format!("{path}{section}"))
            }
            Self::Missing(path, section) => Err(format!("{path}{section}")),
            Self::Name(path, section) => Ok(format!("{path}{section}")),
        }
    }
}

impl ContentIndex {
    /// This index as the files are now, for an action that must decide on them: the files
    /// check (each file whose stamp differs from the one this index read, `FilesSeen`), then
    /// a follow of what it found (`followed`), or a new load. Its work grows with the campaign,
    /// so it runs away from the frame.
    pub fn checked(self: &Arc<Self>) -> Result<Arc<Self>, String> {
        let now = walk_stamps(&self.modules, self.campaign.as_ref());
        match self.files_changed(&self.files_seen.changed(&now)) {
            Changed::Nothing => Ok(Arc::clone(self)),
            Changed::Notes(files) => self.follow_files(&files).map(Arc::new),
            Changed::Everything => {
                Self::load_after(&self.modules, self.campaign.as_ref(), Some(self)).map(Arc::new)
            }
        }
    }

    /// Reuse the stamps already read by a fresh file check. A campaign note
    /// that changed during the read has no stable stamp and must refuse the action.
    pub(crate) fn campaign_stamps(
        &self,
        root: &std::path::Path,
    ) -> Option<HashMap<PathBuf, world::Stamp>> {
        self.files_seen
            .0
            .iter()
            .filter(|(path, _)| path.starts_with(root) && splat::content::is_note_file(path))
            .map(|(path, stamp)| stamp.map(|stamp| (path.clone(), stamp)))
            .collect()
    }

    /// Whether a note file of the campaign or the packages moved since this index read it (a
    /// new walk of the stamps): an action decided on this index waits for another look. Away
    /// from the frame, as the files check.
    pub(crate) fn notes_moved(&self) -> bool {
        let now = walk_stamps(&self.modules, self.campaign.as_ref());
        self.files_seen
            .changed(&now)
            .iter()
            .any(|file| splat::content::is_note_file(file))
    }

    /// The campaign file at `path`, read now, when it still holds the bytes this index read:
    /// its stamp is the one taken with the index's read, before and after this read. `Ok(None)`
    /// when it changed since; `Err` with the reason when it cannot be read.
    pub(crate) fn read_as_seen(&self, path: &str) -> Result<Option<String>, String> {
        let campaign = self
            .campaign
            .as_ref()
            .ok_or_else(|| format!("{path} is not in a campaign."))?;
        let file = campaign.path.join(path);
        let before = world::Stamp::of(&file);
        let text = world::file_fault::read_note(&campaign.path, path)?;
        let same = before.is_some_and(|before| {
            world::Stamp::of(&file) == Some(before)
                && self.files_seen.0.get(&file) == Some(&Some(before))
        });
        Ok(same.then_some(text))
    }

    fn link_words(&self) -> &matching::LiteralIndex {
        self.link_words.get_or_init(|| {
            matching::LiteralIndex::new(self.items.len(), |at, add| {
                link_texts(&self.items[at], add)
            })
        })
    }

    /// The items whose campaign file may name `needle` (in lower case) in its words or its
    /// properties: a superset of those that hold it, found in the link words (`link_words`),
    /// sorted, each once.
    pub(crate) fn linking_candidates(&self, needle: &str) -> Vec<usize> {
        self.link_words()
            .holding_phrase(needle)
            .into_iter()
            .filter(|&at| {
                let mut found = false;
                link_texts(&self.items[at], &mut |words| {
                    found |= words.contains(needle)
                });
                found
            })
            .collect()
    }

    /// What a relative Markdown link to a note names (`Gate.md`, `Places/Gate%20House.md#Door`,
    /// `../Gate`), as Obsidian follows it: its `%` escapes read, its path taken from the folder
    /// of the note it is in (`from`; the campaign's root without one). A path that starts with
    /// `./` or `../` names only that place. Any other path that names no note there is then read
    /// from the campaign's root, and then as a name. None for a link with a scheme (`https:`,
    /// `splat-note:`), one to a place in the same note (`#Door`), and one to a file that is not
    /// a note (`map.png`). The reader draws it (`relative_note`) and a file rename changes it
    /// (`world::FileRename`) by this one rule.
    pub fn relative_link(
        &self,
        destination: &str,
        from: Option<&NoteFile>,
    ) -> Option<RelativeLink> {
        let link = splat::content::links::RelativePath::of(destination)?;
        // The folder of the note the link is in, from the campaign's root.
        let folder = from
            .and_then(|file| file.path().rsplit_once('/'))
            .map_or("", |(folder, _)| folder);
        let placed = link.placed(folder);
        if let Some(at) = placed.as_deref().and_then(|placed| self.at_path(placed)) {
            return Some(RelativeLink::Note(at, link.section));
        }
        if link.only_placed() {
            let shown = placed.unwrap_or_else(|| link.path.clone());
            return Some(RelativeLink::Missing(shown, link.section));
        }
        Some(match self.at_path(&link.path) {
            Some(at) => RelativeLink::Note(at, link.section),
            None => RelativeLink::Name(link.path, link.section),
        })
    }

    pub fn load(modules: &[Module], campaign: Option<&Campaign>) -> Result<Self, String> {
        Self::load_after(modules, campaign, None)
    }

    /// `load`, after the index `before` was loaded: World's picker lists follow its lists, so
    /// only the rows whose words or file changed are indexed again (`WorldLists::follow`).
    fn load_after(
        modules: &[Module],
        campaign: Option<&Campaign>,
        before: Option<&Self>,
    ) -> Result<Self, String> {
        // Each file's stamp before and after every read of this load: a file that moved
        // between them has no stamp, so the next files check follows it again (`FilesSeen`).
        let stamps_before = walk_stamps(modules, campaign);
        let catalogue = Catalogue::load(modules, campaign)?;
        let document =
            campaign.and_then(|c| crate::content_workspace::CampaignDocument::load(c).ok());
        let usable = campaign.map(|campaign| {
            let mut usable: HashSet<_> = catalogue
                .entries
                .values()
                .filter(|entry| entry.private)
                .map(|entry| entry.entry.id)
                .collect();
            if let Some(document) = &document {
                let closure = catalogue.closure(&document.selections, campaign.id);
                usable.extend(closure.direct);
                usable.extend(closure.required.keys().copied());
            }
            usable.extend(
                catalogue
                    .duplicate_world()
                    .map(|entry| world::note_id(&entry.entry.path)),
            );
            usable
        });
        let owner_name = |owner: Uuid, private: bool| {
            if private {
                CAMPAIGN_OWNER.to_owned()
            } else {
                catalogue.package_label(owner)
            }
        };
        let builtin = catalogue.modules.first().map(|module| module.id);
        let timeline_folder = document
            .as_ref()
            .and_then(|doc| crate::session_notes::folder_of(doc).ok());
        let sessions_folder = timeline_folder.clone().or_else(|| {
            campaign.map(|campaign| campaign.path.join(crate::session_notes::DEFAULT_FOLDER))
        });
        let scan = campaign
            .zip(sessions_folder.as_deref())
            .map(|(campaign, sessions)| world::scan_after(&campaign.path, sessions, before));
        let session_names = session_names(
            campaign,
            sessions_folder.as_deref(),
            scan.iter()
                .flat_map(|scan| scan.notes.iter().map(|note| note.path.as_str()))
                .chain(
                    catalogue
                        .entries
                        .values()
                        .filter(|entry| entry.private)
                        .map(|entry| entry.entry.path.as_str()),
                ),
        );
        // The ids two files claim and each claiming file's paths, by id, made in one pass: one
        // look for each item.
        let mut claimed: HashMap<Uuid, Vec<DuplicateCopy>> = HashMap::new();
        if let Some(campaign) = campaign {
            for entry in catalogue.duplicate_world() {
                claimed
                    .entry(entry.entry.id)
                    .or_default()
                    .push(DuplicateCopy::campaign(campaign, &entry.entry));
            }
        }
        let duplicate_ids: HashSet<_> = claimed.keys().copied().collect();
        let mut duplicate_world = BTreeMap::new();
        for group in claimed.into_values() {
            let group: Arc<[DuplicateCopy]> = group.into();
            for copy in group.iter() {
                duplicate_world.insert(copy.path().to_owned(), group.clone());
            }
        }
        let mut items: Vec<Item> = catalogue
            .entries
            .values()
            .chain(catalogue.duplicate_world())
            .filter(|e| !["package", "campaign", "reference"].contains(&e.entry.kind.as_str()))
            .map(|e| {
                let mut entry = e.entry.clone();
                let duplicate_identity = duplicate_ids.contains(&entry.id);
                if e.private && entry.kind == "world" && duplicate_world.contains_key(&entry.path) {
                    entry.id = world::note_id(&entry.path);
                }
                entry_item(
                    entry,
                    ItemSource {
                        owner: owner_name(e.owner, e.private),
                        private: e.private,
                        builtin: Some(e.owner) == builtin,
                        duplicate_identity,
                        session_names: &session_names,
                    },
                )
            })
            .collect();
        // Plain notes whose properties do not parse: each opens, and its reader names the fault.
        let mut property_faults = Vec::new();
        let mut images = world::Images::default();
        if let Some(campaign) = campaign
            && let Some(scan) = scan
        {
            // Each World entry's whole file text, as the folder reading saw it (byte order mark
            // and line ends included), kept as a hash. It is kept only when that reading's entry
            // is the one on screen, so a file that changed between the two readings has none.
            let folder = splat::content::read_folder(&campaign.path)?;
            let read: HashMap<&str, &splat::content::Entry> = folder
                .entries
                .iter()
                .map(|entry| (entry.path.as_str(), entry))
                .collect();
            for item in &mut items {
                if item.entry.kind == "world" {
                    let text = read
                        .get(item.entry.path.as_str())
                        .filter(|_| item.private)
                        .filter(|read| {
                            read.name == item.entry.name
                                && (std::ptr::eq::<serde_yaml_ng::Mapping>(
                                    &*read.fields,
                                    &*item.entry.fields,
                                ) || *read.fields == *item.entry.fields)
                                && read.body == item.entry.body
                        })
                        .and(folder.text(&item.entry.path));
                    finish_world_entry(item, text, &scan.images, &session_names);
                }
            }
            let owner = owner_name(campaign.id, true);
            for note in scan.notes {
                if let Some(words) = note.properties.as_ref().and_then(|p| p.error.as_ref()) {
                    property_faults.push(format!("{}: {words}", note.path));
                }
                items.extend(note_items(note, &owner, &scan.images, &session_names));
            }
            images = scan.images;
        }
        // World and equally ranked Lookup matches follow the Library's number order.
        // Keep exact names together even when numbers have leading zeroes.
        items.sort_by_cached_key(Item::name_order);
        // A name change reloads the index. Find shared names here, once per load.
        for group in items.chunk_by_mut(|a, b| a.lower == b.lower) {
            let shared = group
                .iter()
                .any(|item| !item.is_builtin() && item.searched());
            for builtin in group.iter_mut().filter_map(|item| item.builtin.as_mut()) {
                *builtin = BuiltinName::of(shared);
            }
        }
        let mut index = Self {
            campaign: campaign.cloned(),
            timeline_folder,
            modules: modules.to_vec(),
            usable: usable.map(|ids| ids.into_iter().collect()),
            package_owners: Arc::new(
                catalogue
                    .entries
                    .iter()
                    .map(|(id, entry)| (*id, entry.owner))
                    .collect(),
            ),
            duplicate_world,
            errors: catalogue
                .errors
                .iter()
                .cloned()
                .chain(property_faults)
                .collect(),
            generation: next_generation(),
            images: Arc::new(images),
            ..Default::default()
        };
        // The catalogue includes reference pages that have no Lookup row.
        index.spelling = crate::spelling::Vocabulary::builtin(
            catalogue
                .entries
                .values()
                .filter(|e| Some(e.owner) == builtin && !e.private)
                .map(|e| &e.entry),
        );
        for record in catalogue
            .entries
            .values()
            .filter(|e| !e.private && Some(e.owner) != builtin && e.entry.kind == "reference")
        {
            index.spelling.change(&record.entry, true, true);
        }
        // A patch keeps each item's identity and position (`follow_step`). Build the
        // maps once per load and share them whole with every patch.
        let by_id = Arc::make_mut(&mut index.by_id);
        let by_lower = Arc::make_mut(&mut index.by_lower);
        let by_key = Arc::make_mut(&mut index.by_key);
        let id_files = Arc::make_mut(&mut index.id_files);
        let key_files = Arc::make_mut(&mut index.key_files);
        let link_names = Arc::make_mut(&mut index.link_names);
        let file_names = Arc::make_mut(&mut index.files);
        for (position, item) in items.iter().enumerate() {
            item.spelling(&mut index.spelling, true);
            by_id.insert(item.entry.id, position);
            by_lower
                .entry(item.lower.clone())
                .or_default()
                .push(position);
            if let Some(key) = &item.entry.key {
                by_key.insert(key.clone(), position);
            }
            if !matches!(item.source, Source::Heading(..)) {
                // One item for each file: a file read twice is one file.
                let add = |files: &mut Vec<usize>| {
                    if !files
                        .iter()
                        .any(|&other| items[other].entry.path == item.entry.path)
                    {
                        files.push(position);
                    }
                };
                add(id_files.entry(item.entry.id).or_default());
                if let Some(key) = &item.entry.key {
                    add(key_files.entry(key.clone()).or_default());
                }
            }
            if item.entry.kind == "spell" {
                Arc::make_mut(&mut index.spells).push(position);
            }
            if item.entry.kind == "creature" {
                Arc::make_mut(&mut index.creatures).push(position);
            }
            let heading = matches!(item.source, Source::Heading(..));
            if !heading {
                // The names a link opens it by: the one rule (`links::names_of`).
                for name in splat::content::links::names_of(&item.entry) {
                    push_once(link_names.entry(name).or_default(), position);
                }
            }
            if item.private && !heading {
                let [stem, path] = item.file_keys();
                file_names.entry(stem).or_default().push(position);
                if item.entry.path.contains('/') {
                    file_names.entry(path).or_default().push(position);
                }
                for alias in world::aliases(&item.entry) {
                    push_once(
                        file_names.entry(alias.to_lowercase()).or_default(),
                        position,
                    );
                }
            }
            if item.in_world() {
                Arc::make_mut(&mut index.world).push_back(position);
            }
        }
        if let Some(campaign) = campaign {
            index.broken_world = splat::content::read_folder(&campaign.path)?
                .errors
                .iter()
                .map(|error| (error.path.clone(), error.message.clone()))
                .collect();
        }
        index.items = items.into_iter().map(Arc::new).collect();
        index.link_generation = index.generation;
        index.locations = Arc::new(
            index
                .items
                .iter()
                .enumerate()
                .filter_map(|(at, item)| {
                    if item.is_heading() || item.is_builtin() {
                        return None;
                    }
                    let owner = if item.private {
                        crate::library::OwnerKey::Campaign(campaign?.id)
                    } else {
                        crate::library::OwnerKey::Package(
                            *index.package_owners.get(&item.entry.id)?,
                        )
                    };
                    Some(((owner, item.entry.path.clone()), at))
                })
                .collect(),
        );
        let roots: HashMap<_, _> = modules.iter().map(|m| (m.id, m.path.as_path())).collect();
        index.bodies = Arc::new(crate::body_search::Bodies::new(
            index.items.iter().enumerate().filter_map(|(at, item)| {
                let entry = item.indexed_body()?;
                let root = match index.folder_of(at) {
                    Folder::Builtin => None,
                    Folder::Campaign => Some(campaign?.path.as_path()),
                    Folder::Package(owner) => Some(*roots.get(&owner)?),
                };
                Some((at, root, entry))
            }),
        ));
        index.index_words();
        index.shared_world_names = Arc::new(index.find_shared_world_names());
        index.session_names = Arc::new(session_names);
        index.build_connections();
        index.world_lists = Arc::new(WorldLists::follow(before.map(Self::world_lists), &index));
        index.files_seen = FilesSeen::around(stamps_before, &walk_stamps(modules, campaign));
        if let Some(previous) = before {
            previous.compare_link_targets(&mut index);
        }
        Ok(index)
    }

    /// Resolve every relationship in memory. This is also the bounded-cost
    /// path for a new name that changes many existing pages at once.
    fn build_connections(&mut self) {
        let index = self;
        index.inside.clear();
        index.members.clear();
        index.groups.clear();
        index.residents.clear();
        index.history.clear();
        index.place_loop.clear();
        index.place_loops = Arc::default();
        index.link_problems.take();
        index.note_faults.take();
        let matcher = MentionMatcher::new(index);
        index.mentions = index.mentions_with(&matcher).into_iter().collect();
        index.mention_matcher = Arc::new(matcher);
        // Relations and history are read once, so a reader does no search on each frame.
        // Each World note's place, read once: the places inside each note and the place
        // loops are made from these.
        let parents: Vec<Option<usize>> = index.world.iter().map(|&at| index.parent(at)).collect();
        for (&at, place) in index.world.iter().zip(&parents) {
            if let Some(place) = *place {
                let id = index.items[place].entry.id;
                index.inside.entry(id).or_default().push(at);
            }
        }
        for &at in index.world.iter() {
            if let Some(home) = index.world_target(&index.items[at].entry, "home") {
                index
                    .residents
                    .entry(index.items[home].entry.id)
                    .or_default()
                    .push(at);
            }
            let groups = index.find_groups(&index.items[at].entry);
            for group in groups.iter().filter_map(|(_, group)| *group) {
                if group != at {
                    let id = index.items[group].entry.id;
                    index.members.entry(id).or_default().push(at);
                }
            }
            if !groups.is_empty() {
                index.groups.insert(index.items[at].entry.id, groups);
            }
        }
        if !index.appended.is_empty() {
            for table in [&mut index.inside, &mut index.members, &mut index.residents] {
                for (_, rows) in table.iter_mut() {
                    rows.sort_by_cached_key(|&at| index.items[at].name_order());
                }
            }
        }
        index.relationships = world::related::Relationships::load(index);
        for &at in index.world.iter() {
            let id = index.items[at].entry.id;
            let history = index.find_history(id);
            if !history.is_empty() {
                index.history.insert(id, history);
            }
        }
        index.find_place_loops(&parents);
        index.world_checks = Arc::new(world::checks::run(index));
        let mut stories = world::stories::Stories::default();
        for &at in index.world_pages() {
            stories.changed(index, at);
        }
        index.stories = stories;
    }

    /// The search's index of the items' words and sections (`search`), made once with the items.
    fn index_words(&mut self) {
        let items = &self.items;
        self.short_names = short_names::ShortNames::default();
        self.letters = letters::Letters::default();
        self.body_letters = self
            .bodies
            .initial_letters(items.len())
            .into_iter()
            .collect();
        self.words = matching::SearchIndex::new(items.len(), |at, add| {
            let item = &items[at];
            self.short_names.add(at, item);
            self.letters
                .entry(at, item, self.body_letters[at], letters::Change::Build);
            if item.searched() {
                note_words(item, add);
            } else if item.note_role() == Some(Role::Session) {
                // A session note by its name, for the link picker (`search_best`); Lookup's
                // search leaves it out (`searched`) and finds past play its own way.
                // A session body edit keeps that name (`follow_step`).
                add(&item.lower);
            }
        });
        // Only a file rename needs this index. Build it on load in the app so even the
        // first rename reads just the candidates. Test windows can wait until first use.
        self.link_words = std::sync::OnceLock::new();
        #[cfg(not(feature = "test-support"))]
        self.link_words();
        let world = &self.world;
        self.world_words = matching::LiteralIndex::new(world.len(), |doc, add| {
            world_words(&items[world[doc]], add)
        });
        self.world_facets = world
            .iter()
            .map(|&at| world::facets(&items[at].entry))
            .collect();
        self.world_facts = Arc::new(creature_filter::FactIndex::new(
            self.world_facets
                .iter()
                .enumerate()
                .map(|(doc, facets)| (doc as u32, facets)),
        ));
        let mut counts = creature_filter::Counts::default();
        for facets in &self.world_facets {
            counts.add(facets, true);
        }
        self.world_counts = Arc::new(counts);
        self.world_choices = Arc::new(self.world_counts.choices());
        self.exact_names.clear();
        for item in items {
            for name in item.exact_names() {
                *self.exact_names.entry(name).or_default() += 1;
            }
        }
        let sections = Arc::make_mut(&mut self.sections);
        sections.clear();
        for (at, item) in items.iter().enumerate() {
            if item.searched() {
                let label = item.section.label().to_lowercase();
                sections.entry(label).or_default().push_back(at);
            }
        }
    }

    /// The change of the note `id`'s file, which Splat just wrote: everything when the index has
    /// no such note (a new one) or no campaign.
    pub fn changed_note(&self, id: Uuid) -> Changed {
        match (&self.campaign, self.position(id)) {
            (Some(campaign), Some(at)) if !self.items[at].is_heading() => {
                Changed::note(campaign.id, &self.items[at].entry.path)
            }
            _ => Changed::Everything,
        }
    }

    /// The same file identity for a change found on disk as for an edit in Splat.
    fn files_changed(&self, files: &[PathBuf]) -> Changed {
        use crate::library::OwnerKey;
        let mut changed = Changed::Nothing;
        for file in files {
            let mut roots = self
                .campaign
                .iter()
                .map(|c| (OwnerKey::Campaign(c.id), &c.path))
                .chain(
                    self.modules
                        .iter()
                        .map(|m| (OwnerKey::Package(m.id), &m.path)),
                )
                .filter_map(|(owner, root)| Some((owner, file.strip_prefix(root).ok()?)));
            let Some((owner, relative)) = roots.next() else {
                return Changed::Everything;
            };
            if roots.next().is_some() || !splat::content::is_note_file(file) {
                return Changed::Everything;
            }
            let Some(path) = relative.to_str() else {
                return Changed::Everything;
            };
            changed.add(Changed::file(
                owner,
                &path.replace(std::path::MAIN_SEPARATOR, "/"),
            ));
        }
        changed
    }

    pub fn followed(&self, paths: &BTreeSet<String>) -> Result<Self, String> {
        let campaign = self.campaign.as_ref().ok_or("No campaign is open.")?;
        self.follow_files(
            &paths
                .iter()
                .map(|path| {
                    (
                        crate::library::OwnerKey::Campaign(campaign.id),
                        path.clone(),
                    )
                })
                .collect(),
        )
    }

    /// Follow a batch against the last snapshot. If any file affects other entries' identities
    /// or the campaign's choices, rebuild once from disk for the whole batch.
    fn follow_files(&self, files: &BTreeSet<crate::library::FileId>) -> Result<Self, String> {
        use crate::library::OwnerKey;
        let mut next = self.copy_for_change();
        let mut changed = Vec::new();
        if files.iter().any(|(owner, path)| {
            matches!(owner, OwnerKey::Campaign(_))
                && !world::is_image(path)
                && !self.locations.contains_key(&(*owner, path.clone()))
        }) {
            if next.follow_world_files(files, self).is_some() {
                return Ok(next);
            }
            return Self::load_after(&self.modules, self.campaign.as_ref(), Some(self));
        }
        for (owner, path) in files {
            if let OwnerKey::Campaign(id) = owner
                && self.campaign.as_ref().is_some_and(|c| c.id == *id)
                && world::is_image(path)
            {
                next.follow_image(path);
                continue;
            }
            match next.follow_step(*owner, path) {
                FollowStep::Patch {
                    at,
                    item,
                    errors,
                    seen: (file, stamp),
                } => {
                    next.items[at].spelling(&mut next.spelling, false);
                    item.spelling(&mut next.spelling, true);
                    if item.is_campaign_file()
                        && let Some(words) = next.link_words.get_mut()
                    {
                        words.replace(at, |add| link_texts(&item, add));
                    }
                    if let Some(entry) = item.indexed_body() {
                        next.change_letters(at, false);
                        next.body_letters[at] =
                            Arc::make_mut(&mut next.bodies).change(at, Some(entry));
                        next.items[at] = Arc::new(*item);
                        next.change_letters(at, true);
                    } else if item.in_world() {
                        next.world_note_changed(at, *item, errors);
                        changed.push(at);
                    } else {
                        next.replace_mentions(at, *item);
                    }
                    // Only the file read here gets a new stamp: another file that changed
                    // keeps its old one, so the next files check still follows it.
                    // External session folders have their own scan, outside `walk_stamps`.
                    if std::path::Path::new(path).is_relative() {
                        next.files_seen.read(file, stamp);
                    }
                }
                reload => {
                    if let FollowStep::ReloadNote { at, item, .. } = reload
                        && item.properties.is_some()
                    {
                        // A plain note keeps its path and id. Carry its parsed properties
                        // into the scan without changing which links the old index resolves.
                        next.items[at] = Arc::from(item);
                    }
                    return Self::load_after(&self.modules, self.campaign.as_ref(), Some(&next));
                }
            }
        }
        changed.sort_unstable();
        changed.dedup();
        next.change = IndexChange::Notes {
            since: self.generation,
            at: changed,
        };
        Ok(next)
    }

    /// An image Splat saved or removed (`world::attach`), at `path` from the campaign's folder:
    /// the image table takes the file as it is now, so an embed finds it at once and no other
    /// file is read.
    fn follow_image(&mut self, path: &str) {
        let Some(campaign) = &self.campaign else {
            return;
        };
        let file = campaign.path.join(path);
        Arc::make_mut(&mut self.images).remove(path);
        if file.is_file() {
            Arc::make_mut(&mut self.images).add(path, file);
        }
    }

    /// Start a snapshot with shared items and persistent maps. Only the branches a patch
    /// changes are copied. Name every field so a new table must say how it follows a change.
    fn copy_for_change(&self) -> Self {
        let Self {
            campaign,
            timeline_folder,
            modules,
            items,
            locations,
            link_generation: _,
            changed_links: _,
            usable,
            package_owners,
            spelling,
            by_id,
            by_key,
            key_files,
            id_files,
            spells,
            creatures,
            files,
            link_names,
            by_lower,
            generation: _,
            change: _,
            world_checks,
            stories,
            world_lists,
            spell_cache: _,
            images,
            world,
            mentions,
            mention_matcher,
            appended,
            groups,
            members,
            inside,
            residents,
            relationships,
            history,
            place_loop,
            place_loops,
            files_seen,
            errors,
            loot: _,
            link_problems,
            note_faults,
            broken_world,
            duplicate_world,
            shared_world_names,
            session_names,
            words,
            short_names,
            letters,
            body_letters,
            link_words,
            bodies,
            sections,
            world_words,
            world_facets,
            world_facts,
            world_counts,
            world_choices,
            exact_names,
        } = self;
        Self {
            campaign: campaign.clone(),
            timeline_folder: timeline_folder.clone(),
            modules: modules.clone(),
            items: items.clone(),
            locations: Arc::clone(locations),
            link_generation: self.link_generation,
            changed_links: self.changed_links.clone(),
            usable: usable.clone(),
            package_owners: package_owners.clone(),
            spelling: spelling.clone(),
            by_id: by_id.clone(),
            by_key: by_key.clone(),
            key_files: key_files.clone(),
            id_files: id_files.clone(),
            spells: spells.clone(),
            creatures: creatures.clone(),
            files: files.clone(),
            link_names: link_names.clone(),
            by_lower: by_lower.clone(),
            generation: next_generation(),
            // The batch records its changed World positions after applying every edit.
            change: IndexChange::Everything,
            world_checks: Arc::clone(world_checks),
            stories: stories.clone(),
            // Made from the notes' names, paths and types and the creatures' owners, which a
            // patch keeps (`identity`).
            world_lists: Arc::clone(world_lists),
            // A changed creature or spell may affect any cached resolution.
            spell_cache: crate::library::spells::SpellCache::default(),
            images: images.clone(),
            world: world.clone(),
            mentions: mentions.clone(),
            mention_matcher: Arc::clone(mention_matcher),
            appended: appended.clone(),
            groups: groups.clone(),
            members: members.clone(),
            inside: inside.clone(),
            residents: residents.clone(),
            relationships: relationships.clone(),
            history: history.clone(),
            place_loop: place_loop.clone(),
            place_loops: place_loops.clone(),
            files_seen: files_seen.clone(),
            errors: errors.clone(),
            // A roll table may be in the changed note: read again on the next ask.
            loot: std::sync::OnceLock::new(),
            link_problems: link_problems.clone(),
            note_faults: note_faults.clone(),
            broken_world: broken_world.clone(),
            duplicate_world: duplicate_world.clone(),
            shared_world_names: shared_world_names.clone(),
            session_names: session_names.clone(),
            words: words.clone(),
            short_names: short_names.clone(),
            letters: letters.clone(),
            body_letters: body_letters.clone(),
            link_words: link_words.clone(),
            bodies: bodies.clone(),
            sections: sections.clone(),
            world_words: world_words.clone(),
            world_facets: world_facets.clone(),
            world_facts: world_facts.clone(),
            world_counts: world_counts.clone(),
            world_choices: Arc::clone(world_choices),
            exact_names: exact_names.clone(),
        }
    }

    /// Reuse session storage resolved by the load. A manifest or registration change
    /// always goes through a new load, which resolves the setting again.
    fn follow_step(&self, owner: crate::library::OwnerKey, path: &str) -> FollowStep {
        use crate::library::OwnerKey;
        use FollowStep::FullLoad;
        let root = match owner {
            OwnerKey::Campaign(id) => self
                .campaign
                .as_ref()
                .filter(|c| c.id == id)
                .map(|c| &c.path),
            OwnerKey::Package(id) => self.modules.iter().find(|m| m.id == id).map(|m| &m.path),
            OwnerKey::Builtin => None,
        };
        let Some(root) = root else {
            return FullLoad("the owner changed");
        };
        let Some(&at) = self.locations.get(&(owner, path.to_owned())) else {
            return FullLoad("a file the index has no note for");
        };
        let old = &self.items[at];
        let sessions = self
            .timeline_folder
            .clone()
            .unwrap_or_else(|| root.join(crate::session_notes::DEFAULT_FOLDER));
        // An external session is indexed by absolute path. Check each component relative
        // to its registered folder, just as for notes inside the campaign.
        let session = old.note_role() == Some(Role::Session);
        let external = session && std::path::Path::new(path).is_absolute();
        let (folder, relative) = if external {
            let Some(relative) = std::path::Path::new(path)
                .strip_prefix(&sessions)
                .ok()
                .and_then(|p| p.to_str())
            else {
                return FullLoad("the session folder changed");
            };
            (&sessions, relative)
        } else {
            (root, path)
        };
        let Ok(file) = crate::library::note_path(folder, relative) else {
            return FullLoad("the file is no longer inside its registered folder");
        };
        // A nested package or two registrations can put one file under two owners.
        if self
            .campaign
            .iter()
            .map(|c| &c.path)
            .chain(self.modules.iter().map(|m| &m.path))
            .chain(external.then_some(&sessions))
            .filter(|folder| file.starts_with(folder))
            .nth(1)
            .is_some()
        {
            return FullLoad("the file belongs to more than one folder");
        }
        if matches!(owner, OwnerKey::Campaign(_)) && file.starts_with(&sessions) && !session {
            return FullLoad("another file in the sessions folder");
        }
        if old.duplicate_identity
            || ((old.in_world() || session)
                && (!self.duplicate_world.is_empty()
                    || !self.mention_matcher.shared_ids.is_empty()))
        {
            return FullLoad("a second copy of a note");
        }
        let before = world::Stamp::of(&file);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return FullLoad("the file cannot be read");
        };
        // The stamp stands for these bytes only when the file did not move while it was read.
        let stamp = before.filter(|before| world::Stamp::of(&file) == Some(*before));
        let (splat_note, problems) = splat::content::file_reading(path, &text);
        if !problems.is_empty() {
            return FullLoad("the folder reading names a problem in the file");
        }
        let (item, errors) = match old.source {
            Source::Entry if splat_note => {
                let Ok(mut entry) = Entry::parse(path, &text) else {
                    return FullLoad("the note does not read");
                };
                // The campaign reader converts old Roster tables before it indexes their rows.
                if old.private
                    && entry
                        .flags
                        .iter()
                        .any(|flag| flag.kind == splat::content::layout::FlagKind::FormerRoster)
                {
                    return FullLoad("the campaign reader must convert this roster");
                }
                if entry.kind != old.entry.kind
                    || entry.fields.values().any(has_link_mapping)
                    || !self
                        .files_with_id(entry.id)
                        .iter()
                        .all(|&other| other == at)
                {
                    return FullLoad("the entry changed kind or needs a catalogue resolution");
                }
                splat::content::list_formats::resolve(
                    &mut entry,
                    &splat::content::formats::Readable::new(std::iter::empty()),
                    &text,
                );
                let mut item = entry_item(
                    entry,
                    ItemSource {
                        owner: old.owner.clone(),
                        private: old.private,
                        builtin: false,
                        duplicate_identity: false,
                        session_names: &self.session_names,
                    },
                );
                if item.entry.kind == "world" && self.campaign.is_some() {
                    finish_world_entry(
                        &mut item,
                        old.private.then_some(text.as_str()),
                        &self.images,
                        &self.session_names,
                    );
                }
                (item, Vec::new())
            }
            Source::Note(role @ (Role::World | Role::Session), _) if !splat_note => {
                let Some(note) =
                    world::plain_note(root, &sessions, &file, Some(self), || Some(text))
                        .filter(|note| note.role == role && note.path == path)
                else {
                    return FullLoad("the plain note changed role or path");
                };
                let errors = note
                    .properties
                    .as_ref()
                    .and_then(|p| p.error.as_ref())
                    .map(|words| format!("{}: {words}", note.path))
                    .into_iter()
                    .collect::<Vec<_>>();
                // The note comes after its headings, which are items of their own.
                let mut items = note_items(note, CAMPAIGN_OWNER, &self.images, &self.session_names);
                let Some(main) = items.pop() else {
                    return FullLoad("the note made no item");
                };
                (main, errors)
            }
            _ => return FullLoad("the file changed between a Splat note and a plain note"),
        };
        // The catalogue resolves requirements and references across every file: which entries
        // the campaign may use (`usable`), and the flags of a requirement that is missing. A
        // patch keeps both, so it follows only a note that has no requirement and whose
        // references stay as they were.
        let references = |entry: &Entry| match splat::content::required_references(entry) {
            splat::content::Requirements::Known(references) => Some(references),
            splat::content::Requirements::Unknown(_) => None,
        };
        let reload = |item, why| FollowStep::ReloadNote {
            at,
            item: Box::new(item),
            seen: (file.clone(), stamp),
            why,
        };
        if old.entry.fields.contains_key("splat_requires")
            || item.entry.fields.contains_key("splat_requires")
        {
            return reload(
                item,
                "the note has requirements, which the catalogue resolves",
            );
        }
        match (references(&old.entry), references(&item.entry)) {
            (Some(old), Some(new)) if old == new => {}
            _ => {
                return reload(
                    item,
                    "its references to other entries (a stat block) changed",
                );
            }
        }
        // A date orders the rows of events: in a history, and in the menu of notes with faults.
        if world::when(&old.entry) != world::when(&item.entry) {
            return reload(
                item,
                "the date of an event changed, which moves rows in date order",
            );
        }
        if identity(old) != identity(&item)
            || splat::content::links::names_of(&old.entry)
                != splat::content::links::names_of(&item.entry)
            || splat::content::links::copy_origin(&old.entry)
                != splat::content::links::copy_origin(&item.entry)
        {
            return reload(
                item,
                "its identity, names, place, groups, type or headings changed",
            );
        }
        FollowStep::Patch {
            at,
            item: Box::new(item),
            errors,
            seen: (file, stamp),
        }
    }

    /// The World note at `at` is now `item` (its identity as before: `follow_step`), and its file
    /// gives `errors`: every table that reads the note follows it, reading this note alone. The
    /// one owner of "this note changed" for the search's words, the World list's words, its facts
    /// and their counts, its mentions and the histories they make, its link problems, its fault
    /// and its errors.
    fn world_note_changed(&mut self, at: usize, item: Item, errors: Vec<String>) {
        #[allow(
            clippy::expect_used,
            reason = "follow_files calls this only for a World note, which is in `world`"
        )]
        let doc = self.world.binary_search(&at).expect("a World note");
        self.change_letters(at, false);
        self.patch_words(at, doc, &item);
        self.finish_world_change(at, item, errors);
        self.change_letters(at, true);
    }

    fn patch_words(&mut self, at: usize, doc: usize, item: &Item) {
        // The words a search and the World list find it by.
        if self.items[at].searched() {
            self.words.replace(at, |add| note_words(item, add));
        }
        self.world_words.replace(doc, |add| world_words(item, add));
        // Its facts, their postings and their counts.
        let facets = world::facets(&item.entry);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the documents of the index are numbered in u32 (`FactIndex`)"
        )]
        let number = doc as u32;
        if self.world_facets.len() == doc {
            Arc::make_mut(&mut self.world_facts).apply(number, None, Some(&facets));
            Arc::make_mut(&mut self.world_counts).add(&facets, true);
            self.world_choices = Arc::new(self.world_counts.choices());
            self.world_facets.push_back(facets);
        } else if self.world_facets[doc] != facets {
            Arc::make_mut(&mut self.world_facts).apply(
                number,
                Some(&self.world_facets[doc]),
                Some(&facets),
            );
            Arc::make_mut(&mut self.world_counts).add(&self.world_facets[doc], false);
            Arc::make_mut(&mut self.world_counts).add(&facets, true);
            self.world_choices = Arc::new(self.world_counts.choices());
            self.world_facets[doc] = facets;
        }
    }

    fn finish_world_change(&mut self, at: usize, item: Item, errors: Vec<String>) {
        // An event's date stays (`follow_step`), so the histories it is in are those of each
        // note it names or named.
        let event = world::when(&item.entry).is_some();
        let named = self.replace_mentions(at, item);
        let mut stories = std::mem::take(&mut self.stories);
        stories.changed(self, at);
        self.stories = stories;
        for id in named.into_iter().filter(|_| event) {
            if !self
                .position(id)
                .is_some_and(|place| self.items[place].in_world())
            {
                continue;
            }
            let history = self.find_history(id);
            if history.is_empty() {
                self.history.remove(&id);
            } else {
                self.history.insert(id, history);
            }
        }
        // Only plain notes report property errors. A package can have the same relative
        // path as a campaign file with a read error.
        if self.items[at].is_world_note() {
            let prefix = format!("{}: ", self.items[at].entry.path);
            self.errors.retain(|error| !error.starts_with(&prefix));
            self.errors.extend(errors);
        }
        self.patch_fault(at);
    }

    fn patch_fault(&mut self, at: usize) {
        // Its link problems and its fault, where they were found already.
        if self.link_problems.get().is_some() {
            let problems = world::broken_links(&self.items[at], self);
            let words = (!problems.is_empty()).then(|| world::link_problem_words(&problems));
            if let Some(found) = self.link_problems.get_mut() {
                match words {
                    Some(words) => found.insert(at, words),
                    None => found.remove(&at),
                };
            }
        }
        if let Some(mut faults) = self.note_faults.take() {
            faults.changed(at, self);
            let _ = self.note_faults.set(faults);
        }
    }

    /// Replace a World or session note together with its outgoing mentions. Even a change
    /// to one word can move the lines or change the excerpt shown on another note.
    fn replace_mentions(&mut self, at: usize, item: Item) -> Vec<Uuid> {
        let before = self.sources_named(at, &self.items[at]);
        self.items[at] = Arc::new(item);
        self.follow_mentions(at, before)
    }

    fn follow_mentions(&mut self, at: usize, before: Vec<(usize, Vec<Mention>)>) -> Vec<Uuid> {
        let item = self.items[at].clone();
        let after = self.sources_named(at, &item);
        let outgoing: Vec<_> = after.iter().map(|(target, _)| *target).collect();
        let mut targets: Vec<_> = before
            .iter()
            .map(|(target, _)| *target)
            .chain(outgoing.iter().copied())
            .collect();
        let id_of = |target: usize| self.items[target].entry.id;
        let mut named: Vec<Uuid> = targets.iter().map(|&at| self.items[at].entry.id).collect();
        named.sort_unstable();
        named.dedup();
        for id in &named {
            if let Some(list) = self.mentions.get_mut(id) {
                list.retain(|mention| mention.source != at);
                if list.is_empty() {
                    self.mentions.remove(id);
                }
            }
        }
        for (target, mentions) in after {
            let list = self.mentions.entry(id_of(target)).or_default();
            let place = list.partition_point(|mention| mention.source < at);
            list.splice(place..place, mentions);
        }
        // A field can change who is connected, even when the body has no links.
        // Recheck both endpoints, without inventing a mention in either note.
        if item.entry.kind == "world" {
            let mut links = std::mem::take(&mut self.relationships);
            let changed = links.replace(self, at, &item);
            self.relationships = links;
            if !changed.is_empty() {
                named.extend(changed.iter().map(|&at| self.items[at].entry.id));
                named.sort_unstable();
                named.dedup();
                targets.extend(changed);
            }
        }
        let mut checks = std::mem::take(&mut self.world_checks);
        Arc::make_mut(&mut checks).changed(self, at, &targets, &outgoing);
        self.world_checks = checks;
        named
    }

    /// Whether an item has the name `query` (trimmed, in lower case; `exact_names`).
    pub(crate) fn names_exactly(&self, query: &str) -> bool {
        name_looked_up();
        self.exact_names.contains_key(query)
    }

    /// The rule of an official condition (`Poisoned`, `Exhaustion (2)`), to open beside a run.
    /// Words the DM typed for another effect have none.
    pub fn condition_rule(&self, condition: &str) -> Option<usize> {
        let name = condition.split(" (").next()?.trim().to_lowercase();
        if !splat_campaign::encounter_run::effect::CONDITIONS
            .iter()
            .any(|(_, official)| official.eq_ignore_ascii_case(&name))
        {
            return None;
        }
        let wanted = format!("{name} [condition]");
        self.by_lower.get(&wanted)?.first().copied()
    }

    /// The campaign's tables for the NPC generator, from its world notes and entries. Paths
    /// decide which comes first, so the result does not depend on how the index was built.
    pub fn npc_tables(&self) -> crate::npc_generator::Tables {
        let mut notes: Vec<(&str, &str)> = self
            .items
            .iter()
            .filter(|item| item.is_world_note() || (item.private && item.entry.kind == "world"))
            .map(|item| (item.entry.path.as_str(), item.entry.body.as_ref()))
            .collect();
        notes.sort_unstable();
        crate::npc_generator::Tables::read(notes)
    }

    /// The campaign's roll table with this key, ready to roll, or why there can be none.
    pub fn roll_table(&self, key: &str) -> Result<crate::roll_table::TableRoll, String> {
        self.loot_sources().roll(key)
    }

    /// A World note's link problems as its list row says them (`Place not found`), or `None`.
    /// Found for every note once per index, so a result row costs a map lookup.
    pub(crate) fn link_problem_words(&self, at: usize) -> Option<&str> {
        self.link_problems
            .get_or_init(|| {
                (0..self.items.len())
                    .filter(|&at| self.items[at].entry.kind == "world")
                    .filter_map(|at| {
                        let problems = world::broken_links(&self.items[at], self);
                        (!problems.is_empty()).then(|| (at, world::link_problem_words(&problems)))
                    })
                    .collect()
            })
            .get(&at)
            .map(String::as_str)
    }

    /// Every World note's fault, found once per index (`world::NoteFaults`).
    pub fn note_faults(&self) -> &world::NoteFaults {
        self.note_faults.get_or_init(|| {
            #[cfg(any(test, feature = "test-support"))]
            FAULT_SCANS.with(|count| count.set(count.get() + 1));
            world::NoteFaults::of(self)
        })
    }

    /// A result row's detail: what the entry is, its link fault when it has one, then its
    /// summary. World's list row and Lookup's result say the same fault (round 26 AE2).
    pub fn result_detail(&self, at: usize) -> String {
        self.items[at].result_detail_marked(self.link_problem_words(at))
    }

    /// What a loot list can name: each roll table in the campaign's own notes by its key, the
    /// first by path, and the items this campaign can use. Read once for this index.
    pub fn loot_sources(&self) -> Arc<splat_campaign::loot::Sources> {
        self.loot
            .get_or_init(|| {
                let mut notes: Vec<(&str, &str)> = self
                    .items
                    .iter()
                    .filter(|item| item.is_world_note() || item.private)
                    .map(|item| (item.entry.path.as_str(), item.entry.body.as_ref()))
                    .collect();
                notes.sort_unstable();
                let items = (0..self.items.len())
                    .filter(|&at| {
                        let item = &self.items[at];
                        item.entry.kind == "item" && self.usable_in_play(item)
                    })
                    .filter_map(|at| {
                        let item = &self.items[at];
                        let link = self.link_to(at);
                        // A copy or a duplicate id can redirect a link. Only offer the row
                        // when the saved link takes the DM back to this very entry.
                        let target = link.strip_prefix("[[")?.strip_suffix("]]")?;
                        if !matches!(self.resolve_link(target, None), Go::Item(found, _) if found == at) {
                            return None;
                        }
                        Some(splat_campaign::loot::Item {
                            name: item.entry.name.clone(),
                            lower: item.lower.clone(),
                            link,
                            detail: item.result_detail(),
                            source: if item.private { "Campaign".into() } else { item.owner.clone() },
                            facts: creature_filter::Facets::of(&item.entry).unwrap_or_default(),
                        })
                    })
                    .collect();
                Arc::new(splat_campaign::loot::Sources {
                    tables: splat_campaign::loot::Sources::tables_from(notes),
                    items,
                })
            })
            .clone()
    }

    /// Resolve each link once per source, even across several name matchers.
    /// A label, an alias or a relative path can hide the destination's name.
    fn line_destinations(&self, from: &Item) -> Vec<(usize, usize)> {
        if from.lines.is_empty() {
            return Vec::new();
        }
        let file = NoteFile::of(&from.entry);
        from.lines
            .iter()
            .enumerate()
            .flat_map(|(number, line)| {
                line.resolved_targets(self, &file)
                    .map(move |at| (number, at))
            })
            .collect()
    }

    /// Every line that links to or names each note, by note (`lines_about`).
    ///
    /// The targets are the World entries (`world`) and the session notes, in that order. A
    /// target's link keys are its path from the campaign root without `.md` and its file stem,
    /// both in lower case (`Item::file_keys`). A World note of kind `world` also has names: its
    /// name and each alias, in lower case (`str::to_lowercase`), found in whole words
    /// (`matching::whole_words_at`). Every item with a lower-case body is a source.
    ///
    /// A source mentions a target, never itself, when a link in its body (`world::links_in`)
    /// equals one of the target's keys, or its body names the target. Then each of its lines
    /// that links to a key (`Line::links_to`) or names the target (`Line::names`) is a
    /// mention, in line order. Also include each line with a wiki or Markdown link that
    /// resolves to the target. With no such line (the name is in code), the page alone is one.
    /// A target's mentions run by source; two targets with one id (a second copy of a note)
    /// share one list, in target order.
    ///
    /// The cost follows the text, not the number of names: one matcher holds every name, and
    /// each body, and each line of a body that mentions something, is read once.
    #[cfg(test)]
    fn find_mentions(&self) -> HashMap<Uuid, Vec<Mention>> {
        self.mentions_with(&MentionMatcher::new(self))
    }

    /// `find_mentions` with the targets' names in `matcher`.
    fn mentions_with(&self, matcher: &MentionMatcher) -> HashMap<Uuid, Vec<Mention>> {
        let mut found: Vec<Vec<Mention>> = vec![Vec::new(); matcher.targets.len()];
        let mut walked = HashMap::new();
        for (source, from) in self.items.iter().enumerate() {
            let destinations = self.line_destinations(from);
            for (target, mentions) in matcher.of_source(source, from, &destinations, &mut walked) {
                found[target].extend(mentions);
            }
        }
        let mut by_id: HashMap<Uuid, Vec<Mention>> = HashMap::new();
        for (target, mentions) in found.into_iter().enumerate() {
            if !mentions.is_empty() {
                let id = self.items[matcher.targets[target]].entry.id;
                by_id.entry(id).or_default().extend(mentions);
            }
        }
        by_id
    }

    fn parent(&self, position: usize) -> Option<usize> {
        let entry = &self.items[position].entry;
        self.world_target(entry, "in")
    }

    /// Flat World links resolve by file, then key, UUID, and unique catalogue name.
    pub(crate) fn world_target(&self, entry: &Entry, key: &str) -> Option<usize> {
        self.world_value_target(entry.fields.get("splat_world")?.get(key)?)
    }

    /// A named relationship uses a wiki link, including a copied note's UUID link.
    pub(crate) fn named_relationship_target(&self, link: &str) -> Option<usize> {
        let target = link.strip_prefix("[[")?.strip_suffix("]]")?;
        match self.resolve_link(target, None) {
            Go::Item(at, _) if self.items[at].in_world() => Some(at),
            _ => None,
        }
    }

    pub fn residents(&self, id: Uuid) -> &[usize] {
        self.residents.get(&id).map_or(&[], Vec::as_slice)
    }

    /// What this entry is part of: each group's name as written, and the group when found.
    pub(crate) fn groups_of(&self, entry: &Entry) -> &[(String, Option<usize>)] {
        self.groups.get(&entry.id).map_or(&[], Vec::as_slice)
    }

    fn find_groups(&self, entry: &Entry) -> Vec<(String, Option<usize>)> {
        world::part_of(entry)
            .into_iter()
            .map(|value| {
                (
                    world::link_name(value, "Group"),
                    self.world_value_target(value),
                )
            })
            .collect()
    }

    /// The world entries that are part of this one, by name.
    pub fn members(&self, id: Uuid) -> &[usize] {
        self.members.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The dated entries that concern this one, oldest first: each event that links to it,
    /// names it, is in it or is part of it. An event with a date Splat cannot read is last.
    pub fn history_of(&self, id: Uuid) -> &[usize] {
        self.history.get(&id).map_or(&[], Vec::as_slice)
    }

    fn find_history(&self, id: Uuid) -> Vec<usize> {
        let Some(here) = self.position(id) else {
            return Vec::new();
        };
        let mut events: Vec<usize> = self
            .mentions_of(id)
            .into_iter()
            .chain(self.members(id).iter().copied())
            .chain(self.residents(id).iter().copied())
            .chain(self.relationships.sources(here))
            .chain(self.inside(&self.items[here].entry))
            .filter(|&at| world::when(&self.items[at].entry).is_some())
            .collect();
        events.sort_by(|&a, &b| self.event_order(a).cmp(&self.event_order(b)));
        events.dedup();
        events
    }

    /// Oldest first, then by name. The position makes two equal events one after the other.
    pub(crate) fn event_order(&self, at: usize) -> (std::cmp::Reverse<Option<u64>>, &str, usize) {
        let entry = &self.items[at].entry;
        (
            std::cmp::Reverse(world::when(entry).and_then(world::ago)),
            self.items[at].lower.as_str(),
            at,
        )
    }

    /// The folder that holds most of the campaign's entries of this type.
    pub(crate) fn type_folder(&self, kind: &world::WorldType) -> Option<String> {
        self.world_lists.type_folders.preferred(kind)
    }

    pub(crate) fn world_value_target(&self, value: &serde_yaml_ng::Value) -> Option<usize> {
        let raw = value
            .as_str()
            .or_else(|| value.get("link").and_then(serde_yaml_ng::Value::as_str));
        if let Some(raw) = raw {
            if let Some(name) = world_file(raw) {
                // A campaign file first; else any file of that name or path, found among the
                // items that a link opens by it (`link_names` holds each one's file keys).
                let matches = self.files.get(&name).cloned().unwrap_or_else(|| {
                    self.link_names
                        .get(&name)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|&at| {
                            named_target_visited();
                            let item = &self.items[at];
                            !matches!(item.source, Source::Heading(..))
                                && item.file_keys().contains(&name)
                        })
                        .collect()
                });
                return match matches.as_slice() {
                    [at] => Some(*at),
                    _ => None,
                };
            }
            if let Some(at) = self.by_key.get(raw) {
                return Some(*at);
            }
            if let Ok(id) = Uuid::parse_str(raw) {
                return self.by_id.get(&id).copied();
            }
            // A heading in a note has a name too, and it is not an entry. The items of that
            // name in lower case hold every one of that name in any ASCII case.
            let mut matches = self
                .by_lower
                .get(&raw.to_lowercase())
                .into_iter()
                .flatten()
                .copied()
                .filter(|&at| {
                    named_target_visited();
                    let item = &self.items[at];
                    !matches!(item.source, Source::Heading(..))
                        && splat::content::links::same_name(&item.entry.name, raw)
                });
            let at = matches.next()?;
            return matches.next().is_none().then_some(at);
        }
        if let Some(key) = value.get("key").and_then(serde_yaml_ng::Value::as_str) {
            return self.by_key.get(key).copied();
        }
        value
            .get("id")
            .and_then(serde_yaml_ng::Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok())
            .and_then(|id| self.by_id.get(&id).copied())
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.parent(self.position(id)?)
    }

    pub(crate) fn place_choices(&self, id: Uuid) -> Vec<usize> {
        let Some(at) = self.position(id) else {
            return Vec::new();
        };
        let Some(link) = self.items[at]
            .entry
            .fields
            .get("splat_world")
            .and_then(|fields| fields.get("in"))
            .and_then(serde_yaml_ng::Value::as_str)
        else {
            return Vec::new();
        };
        let Some(target) = link
            .strip_prefix("[[")
            .and_then(|link| link.strip_suffix("]]"))
        else {
            return Vec::new();
        };
        match self.resolve_link(target, Some(&NoteFile::of(&self.items[at].entry))) {
            Go::Many(choices, _) => choices,
            _ => Vec::new(),
        }
    }

    /// The World notes whose name another World note in another file also has. It runs once
    /// per index; the test count is kept here.
    fn find_shared_world_names(&self) -> imbl::HashMap<usize, (String, String)> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(campaign) = &self.campaign {
            *SHARED_NAME_SEARCHES
                .lock()
                .unwrap()
                .entry(campaign.path.clone())
                .or_default() += 1;
        }
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for &at in self.world.iter() {
            let item = &self.items[at];
            if item.is_private() {
                by_name
                    .entry(item.entry.name.as_str())
                    .or_default()
                    .push(at);
            }
        }
        self.labels_of(by_name.into_values())
    }

    fn labels_of(
        &self,
        groups: impl Iterator<Item = Vec<usize>>,
    ) -> imbl::HashMap<usize, (String, String)> {
        // Count folder suffixes once for each shared name. If two files
        // share even their folder, only the full file path tells them apart.
        let suffixes = |at: usize| {
            let path = self.items[at].entry.path.as_str();
            path.rsplit_once('/').into_iter().flat_map(|(folder, _)| {
                folder
                    .rmatch_indices('/')
                    .map(move |(at, _)| &folder[at + 1..])
                    .chain(std::iter::once(folder))
            })
        };
        let mut labels = imbl::HashMap::new();
        for found in groups.filter(|found| found.len() > 1) {
            let mut counts = HashMap::new();
            for suffix in found.iter().copied().flat_map(suffixes) {
                *counts.entry(suffix).or_insert(0) += 1;
            }
            let mut paths = found
                .into_iter()
                .map(|at| {
                    let suffix = suffixes(at)
                        .find(|suffix| counts[suffix] == 1)
                        .unwrap_or(&self.items[at].entry.path);
                    (suffix, at)
                })
                .collect::<Vec<_>>();
            // Neighbours in path order have the longest common prefixes.
            // Keep the part that differs even in a narrow Lookup tile.
            paths.sort_unstable();
            for (n, &(path, at)) in paths.iter().enumerate() {
                let different = paths[n.saturating_sub(1)..(n + 2).min(paths.len())]
                    .iter()
                    .filter(|(_, other)| *other != at)
                    .map(|(other, _)| {
                        path.bytes()
                            .zip(other.bytes())
                            .take_while(|(a, b)| a == b)
                            .count()
                    })
                    .max()
                    .unwrap_or(0);
                labels.insert(
                    at,
                    (
                        path.to_owned(),
                        crate::matching::cut_around(path, different, 20),
                    ),
                );
            }
        }
        labels
    }

    /// A World note's name as a result or a chooser shows it: with its folder when another World
    /// note has the same name (`Watch House (Locations)`), so the two can be told apart. The
    /// shared names are found when the index loads.
    /// The lists World's value pickers offer, each with its name index, made once for this
    /// index (the first time a picker opens): never at a frame or a key.
    pub fn world_lists(&self) -> &WorldLists {
        &self.world_lists
    }

    pub(crate) fn plain_properties(&self, path: &str) -> Option<&Arc<world::properties::Cached>> {
        let item = &self.items[self.position(world::note_id(path))?];
        item.properties.as_ref()
    }

    pub fn shown_name(&self, at: usize) -> String {
        #[cfg(any(test, feature = "test-support"))]
        SHOWN_NAMES.with(|count| count.set(count.get() + 1));
        let entry = &self.items[at].entry;
        match self.shared_world_names.get(&at) {
            Some((detail, _)) => format!("{} ({detail})", entry.name),
            None => self.name_of(&self.items[at]).to_owned(),
        }
    }

    /// Whether another World note has this note's name (found when the index loads).
    pub fn shares_name(&self, at: usize) -> bool {
        self.shared_world_names.contains_key(&at)
    }

    /// More than one file can be named by these lower-case words.
    pub fn shared_link_name(&self, words: &str) -> bool {
        self.link_names
            .get(words)
            .is_some_and(|files| files.len() > 1)
    }

    /// Whether this world entry's `In` chain leads back to it.
    pub fn in_place_loop(&self, id: Uuid) -> bool {
        self.place_loop.contains_key(&id)
    }

    /// The warning of the place loop this note is in, from this note round the loop:
    /// `A is in B, and B is in A. Change one of them.` Made for the one note asked about.
    pub(crate) fn place_loop_words(&self, id: Uuid) -> Option<String> {
        let &(number, start) = self.place_loop.get(&id)?;
        #[cfg(any(test, feature = "test-support"))]
        LOOP_WORDS_MADE.with(|made| made.set(made.get() + 1));
        let notes = &self.place_loops[number];
        let name = |turn: usize| {
            self.items[notes[(start + turn) % notes.len()]]
                .entry
                .name
                .as_str()
        };
        let parts: Vec<String> = (0..notes.len())
            .map(|turn| format!("{} is in {}", name(turn), name(turn + 1)))
            .collect();
        Some(format!("{}. Change one of them.", parts.join(", and ")))
    }

    /// The place loops among the World notes, from each note's place (`parents`, in `world`'s
    /// order), in one pass: each note is walked once, as on the path of a walk or done. A walk
    /// that comes back to a note on its own path has found a loop; one that reaches a done note
    /// or a note with no place ends.
    fn find_place_loops(&mut self, parents: &[Option<usize>]) {
        #[derive(Clone, Copy, PartialEq)]
        enum Seen {
            Not,
            OnPath(usize),
            Done,
        }
        // A place that is not a World note ends a walk. Each item's World place, made once.
        let mut docs = vec![None; self.items.len()];
        for (doc, &at) in self.world.iter().enumerate() {
            docs[at] = Some(doc);
        }
        let doc_of = |at: usize| docs[at];
        let mut seen = vec![Seen::Not; self.world.len()];
        let mut path: Vec<usize> = Vec::new();
        for start in 0..self.world.len() {
            path.clear();
            let mut doc = Some(start);
            while let Some(here) = doc {
                place_walked();
                match seen[here] {
                    Seen::Done => break,
                    Seen::OnPath(from) => {
                        let notes: Vec<usize> =
                            path[from..].iter().map(|&doc| self.world[doc]).collect();
                        let number = self.place_loops.len();
                        for (turn, &at) in notes.iter().enumerate() {
                            self.place_loop
                                .insert(self.items[at].entry.id, (number, turn));
                        }
                        Arc::make_mut(&mut self.place_loops).push(notes);
                        break;
                    }
                    Seen::Not => {
                        seen[here] = Seen::OnPath(path.len());
                        path.push(here);
                        doc = parents[here].and_then(doc_of);
                    }
                }
            }
            for &doc in &path {
                seen[doc] = Seen::Done;
            }
        }
    }

    /// The items of the files that have `key`, one for each file.
    pub fn files_with_key(&self, key: &str) -> &[usize] {
        self.key_files.get(key).map_or(&[], Vec::as_slice)
    }

    /// The items of the files that have `id`, one for each file.
    pub fn files_with_id(&self, id: Uuid) -> &[usize] {
        self.id_files.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn position_of(&self, reference: &Reference) -> Option<usize> {
        match reference {
            Reference::Id(id) => self.by_id.get(id),
            Reference::Key(key) => self.by_key.get(key),
        }
        .copied()
    }

    /// Where a link in a note leads.
    pub fn follow(&self, target: &str, from: &Item) -> Go {
        self.resolve_link(target, Some(&NoteFile::of(&from.entry)))
    }

    /// Shared Obsidian link rule for every reader. Only World notes and entries
    /// this campaign can use are name targets. Explicit reference keys still work.
    /// The note is chosen by the one link rule (`links::leads_to`), which the use index also
    /// follows: a campaign copy stands for the entry it was copied from. A link to its own note
    /// (`[[#Ford]]`) goes to the file `from` it is written in, never to another file with its id.
    pub fn resolve_link(&self, target: &str, from: Option<&NoteFile>) -> Go {
        use splat::content::links::{Leads, LinkText, leads_to};
        let target = target.split('|').next().unwrap_or(target);
        let link = LinkText::of(target);
        if let Some(id) = link.event() {
            return Go::Timeline(id.into());
        }
        if let Some(relative) = splat::content::links::RelativePath::wiki(link.name) {
            let folder = from
                .and_then(|file| file.path().rsplit_once('/'))
                .map_or("", |(folder, _)| folder);
            return relative
                .placed(folder)
                .and_then(|path| self.at_path(&path))
                .map_or_else(
                    || Go::Missing(link.name.to_owned()),
                    |at| {
                        Go::Item(
                            at,
                            link.heading
                                .map(|h| h.rsplit('#').next().unwrap_or(h).to_owned()),
                        )
                    },
                );
        }
        // The whole words as a note's name first (`Room #3`), else the note and its heading.
        let (leads, link) = leads_to(self, target);
        // A block id (`^id`) is kept: the Reader lands on its block as on a heading.
        let heading = link
            .heading
            .map(|h| h.rsplit('#').next().unwrap_or(h).to_owned());
        match leads {
            Leads::Own if from.is_some() => Go::Own(heading),
            Leads::Own => Go::Missing(target.into()),
            Leads::One(at) => Go::Item(at, heading),
            Leads::Many(found) => Go::Many(found, heading),
            Leads::Missing => Go::Missing(link.name.into()),
        }
    }

    /// The wiki link that a note can use for a search result. A bare name is best, as
    /// Obsidian also reads it, when it names the file and nothing else. Otherwise the link
    /// names the item exactly and shows its name: the DM's own by path, a book's by key.
    /// A heading is named by its link words (`headings::link_heading_words`: `Room #3` is `Room 3`),
    /// which the Reader reads back to it; one with no such words links to its note. Of two
    /// headings with the same words, a link finds the first, in Obsidian too.
    pub fn link_to(&self, position: usize) -> String {
        let (at, heading) = self.target_of(position);
        self.link_to_section(at, heading.as_deref())
    }

    /// A link to the note at `at`, optionally at one of its headings.
    pub fn link_to_section(&self, at: usize, heading: Option<&str>) -> String {
        let linked = heading
            .map(crate::note_draft::headings::link_heading_words)
            .filter(|words| !words.is_empty());
        let heading = heading.filter(|_| linked.is_some());
        let item = &self.items[at];
        let finds = |target: &str| matches!(self.resolve_link(target, None), Go::Item(found, _) if found == at);
        let section = linked
            .as_deref()
            .map_or_else(String::new, |heading| format!("#{heading}"));
        let name = item.entry.name.trim();
        let path = item.entry.path.split('#').next().unwrap_or_default();
        let path = path.strip_suffix(".md").unwrap_or(path);
        let stem = path.rsplit('/').next().unwrap_or(path);
        if !name.contains(['|', '#', '[', ']']) && stem.eq_ignore_ascii_case(name) && finds(name) {
            return format!("[[{name}{section}]]");
        }
        let key = item.entry.key.as_deref().filter(|key| finds(key));
        let path = Some(path).filter(|path| !path.is_empty() && finds(path));
        let target = if item.private || item.is_note() {
            path.or(key)
        } else {
            key.or(path)
        }
        .map_or_else(|| item.entry.id.to_string(), str::to_owned);
        let shown = heading
            .unwrap_or(name)
            .split(|c: char| c.is_whitespace() || matches!(c, '|' | '[' | ']'))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        format!("[[{target}{section}|{shown}]]")
    }

    /// The targets counted by the Library header and kept in its reverse index.
    pub(crate) fn body_links(body: &str) -> Vec<String> {
        if !body.contains("[[") {
            return Vec::new();
        }
        let visible = body
            .lines()
            .filter(|line| !presentation::hidden_provenance_line(line))
            .collect::<Vec<_>>()
            .join("\n");
        world::links_in(&visible)
    }

    pub fn broken_link_count(&self, body: &str, from: &NoteFile) -> usize {
        Self::body_links(body)
            .into_iter()
            .filter(|target| self.link_is_missing(target, from))
            .count()
    }

    /// A link from this page names nothing the campaign can open.
    pub fn link_is_missing(&self, target: &str, from: &NoteFile) -> bool {
        let page = target
            .split(['|', '#'])
            .next()
            .unwrap_or(target)
            .trim()
            .trim_start_matches("../")
            .trim_end_matches(".md");
        // The index answers first, because the books are a long list to search.
        matches!(self.resolve_link(target, Some(from)), Go::Missing(_))
            && !splat::content::builtin::entries().iter().any(|entry| {
                entry.path.trim_end_matches(".md")
                    == page.strip_prefix("srd-5.2.1/").unwrap_or(page)
            })
    }

    /// A campaign can read unchosen references. Play actions require a selected entry
    /// or one of the entries that its notes require.
    pub(crate) fn usable_in_play(&self, item: &Item) -> bool {
        item.private
            || self
                .usable
                .as_ref()
                .is_none_or(|usable| usable.contains(&item.entry.id))
    }

    /// The campaign's world notes and entries, in name order.
    pub fn world_pages(&self) -> &imbl::Vector<usize> {
        &self.world
    }

    /// The items a link can name with this lower-case key, in item order. Only World notes,
    /// session notes and entries this campaign can use are name targets. A session is one
    /// because a world entry's Log links to the session that changed it.
    fn named(&self, key: &str) -> Vec<usize> {
        self.link_names
            .get(key)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&at| {
                let item = &self.items[at];
                matches!(item.note_role(), Some(Role::World | Role::Session))
                    || self
                        .usable
                        .as_ref()
                        .is_none_or(|usable| usable.contains(&item.entry.id))
            })
            .collect()
    }

    /// A campaign file has this name, in any folder. Obsidian then may not know which a
    /// bare link means.
    pub fn has_file_named(&self, stem: &str) -> bool {
        self.files.contains_key(&stem.to_lowercase())
    }

    /// Session notes' names by lower-case file stem (see the field).
    pub(crate) fn session_names(&self) -> &HashMap<String, String> {
        &self.session_names
    }

    /// The name the app shows for an item: a session note's is its session's name, as the
    /// Sessions page shows it (`Session 1: The Crossing`), not its file's; any other item's is
    /// its own.
    pub(crate) fn name_of<'a>(&'a self, item: &'a Item) -> &'a str {
        if item.note_role() == Some(Role::Session)
            && let Some(name) = {
                let [stem, path] = item.file_keys();
                self.session_names
                    .get(&path)
                    .or_else(|| self.session_names.get(&stem))
            }
        {
            return name;
        }
        &item.entry.name
    }

    /// Which load of the index this is. See `generation` on the struct.
    /// The World notes that changed since the index of `generation`, when this index is that
    /// one with those notes followed (`followed`) and nothing else changed: a page that made
    /// its rows from that index makes only these rows again. `None` means anything may have
    /// changed.
    pub fn changed_since(&self, generation: u64) -> Option<&[usize]> {
        match &self.change {
            IndexChange::Notes { since, at } if *since == generation => Some(at),
            _ => None,
        }
    }

    /// What the World notes still need, made with this index (`world::checks::run`).
    pub fn world_checks(&self) -> &Arc<world::checks::Checks> {
        &self.world_checks
    }

    /// Compare the two link dictionaries on the loader thread. A link with several
    /// matches is not broken. Only presence matters to the Library header.
    fn compare_link_targets(&self, next: &mut Self) {
        let mut changed = HashSet::new();
        for (before, after) in [(self, &*next), (&*next, self)] {
            for name in before.link_names.keys() {
                if before.named(name).is_empty() != after.named(name).is_empty() {
                    changed.insert(name.clone());
                }
            }
            for key in before.by_key.keys() {
                if !after.by_key.contains_key(key) {
                    changed.insert(key.clone());
                }
            }
            for id in before.by_id.keys() {
                if !after.by_id.contains_key(id) {
                    changed.insert(id.to_string());
                }
            }
        }
        if changed.is_empty() {
            next.link_generation = self.link_generation;
            next.changed_links = self.changed_links.clone();
        } else {
            next.changed_links = Some((self.link_generation, Arc::new(changed)));
        }
    }

    pub(crate) fn changed_links(&self, since: u64) -> Option<&HashSet<String>> {
        let (before, changed) = self.changed_links.as_ref()?;
        (*before == since).then_some(changed)
    }

    pub(crate) fn link_generation(&self) -> u64 {
        self.link_generation
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The image an embed's target names, as the Reader finds it (`world::Images::find`).
    pub fn image(&self, target: &str) -> world::ImageFound<'_> {
        self.images.find(target)
    }

    /// The portrait of a note with `text`: the file of its first embedded image
    /// (`world::first_image`), found as Obsidian finds it (`world::Images`). An embed that
    /// names no image, or one that two images answer to, gives none: the initials show.
    pub fn portrait(&self, text: &str) -> Option<std::path::PathBuf> {
        match self.images.find(&world::first_image(text)?) {
            world::ImageFound::Found(path) => Some(path.to_path_buf()),
            world::ImageFound::Several(..)
            | world::ImageFound::Outside(_)
            | world::ImageFound::Missing => None,
        }
    }

    /// How the Reader draws one `[[link]]` of a note (`target` as the parse gives it, `embed`
    /// for `![[…]]`): a link to its note, or to `splat-missing:` when it names nothing, with the
    /// words a link with no words of its own shows (`world::link_words`); an embedded image as
    /// a link to its file, found as the saved rewrite finds it (`world::Images`). The one place
    /// a `[[link]]` meets the index: it decides words and a destination, never the blocks
    /// around it.
    pub fn wiki_link(&self, target: &str, embed: bool, from: Option<&NoteFile>) -> WikiLink {
        let target = target.trim_end_matches('\\').trim();
        if embed && world::is_image(target) {
            return match self.images.find(target) {
                world::ImageFound::Found(path) => WikiLink::Link {
                    destination: format!("{}{}", crate::markdown_view::FILE_LINK, path.display()),
                    words: "image".to_owned(),
                },
                found => WikiLink::Words(world::image_words(&found, target, str::to_owned)),
            };
        }
        let target = WikiLink::target(target);
        let resolved = self.resolve_link(&target, from);
        let prefix = if matches!(resolved, Go::Missing(_)) {
            MISSING_LINK
        } else {
            crate::markdown_view::NOTE_LINK
        };
        // Encounter and group tables can hold only a creature ID. A written alias
        // still wins over these default words in the reader.
        let words = if let Go::Item(at, None) = resolved
            && let Ok(id) = Uuid::parse_str(&target)
            && self.items[at].entry.id == id
            && self.items[at].entry.kind == "creature"
            && self.files_with_id(id).len() == 1
        {
            self.items[at].entry.name.clone()
        } else {
            world::link_words(&target, &self.session_names)
        };
        WikiLink::Link {
            words,
            destination: format!("{prefix}{target}"),
        }
    }

    /// A destination written in a note itself: a `splat-note:` one to nothing goes to
    /// `splat-missing:` (the Reader marks it), any other as it is.
    pub fn reader_destination<'d>(
        &self,
        destination: &'d str,
        from: Option<&NoteFile>,
    ) -> std::borrow::Cow<'d, str> {
        match destination.strip_prefix(crate::markdown_view::NOTE_LINK) {
            Some(target) if matches!(self.resolve_link(target, from), Go::Missing(_)) => {
                std::borrow::Cow::Owned(format!("{MISSING_LINK}{target}"))
            }
            _ => std::borrow::Cow::Borrowed(destination),
        }
    }

    /// `unused_creatures` for one view, `view`, kept in the state context for that view and
    /// worked out again only when the query or the index (its load, `generation`) changes: a
    /// repaint of an encounter search with no match as typed ranks nothing (review of PR 450,
    /// P2). The view's own state, never a process-wide one: GUI tests run on parallel threads.
    pub fn unused_creatures_kept(
        &self,
        ctx: &StateContext,
        view: &str,
        query: &str,
    ) -> Arc<Vec<(Uuid, Uuid, String, String)>> {
        let key = crate::state_context::Slot::<UnusedKept>::new("unused_creatures").with(view);
        let kept = ctx.get(key);
        if let Some(kept) =
            kept.filter(|kept| kept.generation == self.generation && kept.query == query)
        {
            return kept.found;
        }
        let found = Arc::new(self.unused_creatures(query));
        ctx.set(
            key,
            UnusedKept {
                generation: self.generation,
                query: query.to_owned(),
                found: found.clone(),
            },
        );
        found
    }

    /// Creatures of packages the campaign does not use whose names the lower-case `query` finds
    /// as typed (no typo), for the encounter search's `Use it`: the best five in the one
    /// creature order (M3, `Typed::creature`), then by origin, as every creature list ranks
    /// them. Ranked before the five are taken, so the exact name is never left out.
    pub fn unused_creatures(&self, query: &str) -> Vec<(Uuid, Uuid, String, String)> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        #[cfg(any(test, feature = "test-support"))]
        UNUSED_NAMES.with(|names| names.set(names.get() + self.creatures.len()));
        let typed = Typed::new(query);
        rank_candidates(self.creatures.iter().copied(), |at| {
            let item = &self.items[at];
            if item.private || self.usable.as_ref()?.contains(&item.entry.id) {
                return None;
            }
            // As typed only: a typo is not offered, so none is worked out.
            let rank = typed.creature_as_typed(&item.lower, matching::words(&item.lower))?;
            Some((rank, item.origin()))
        })
        .map(|(.., at)| &self.items[at])
        .filter_map(|item| {
            // Owner IDs come from the loaded package manifest, kept in the index.
            self.package_owners.get(&item.entry.id).map(|&owner| {
                (
                    owner,
                    item.entry.id,
                    item.entry.name.clone(),
                    item.owner.clone(),
                )
            })
        })
        .take(5)
        .collect()
    }

    pub fn campaign_dependencies(&self, entry: &Entry) -> Vec<usize> {
        let mut found = Vec::new();
        // Related entries to show: a note whose requirements are unknown shows its links only.
        if let splat::content::Requirements::Known(references) =
            splat::content::required_references(entry)
        {
            found.extend(
                references
                    .iter()
                    .filter_map(|reference| self.position_of(reference)),
            );
        }
        if let Ok(Some(reading)) = entry.reading() {
            found.extend(reading.related.keys().filter_map(|target| {
                self.position_of(
                    &Uuid::parse_str(target)
                        .map_or_else(|_| Reference::Key(target.clone()), Reference::Id),
                )
            }));
        }
        let from = NoteFile::of(entry);
        for target in world::links_in(&entry.body) {
            match self.resolve_link(&target, Some(&from)) {
                Go::Item(at, _) => found.push(at),
                Go::Many(many, _) => found.extend(many),
                _ => {}
            }
        }
        found.retain(|&at| {
            self.items[at].private
                && !self.items[at].is_note()
                && self.items[at].entry.id != entry.id
        });
        found.sort_unstable();
        found.dedup();
        found
    }

    fn location(&self, at: usize) -> Option<&Entry> {
        let entry = &self.items[at].entry;
        (entry.kind == "world" && world::world_type(entry) == world::WorldType::LOCATION)
            .then_some(entry)
    }

    pub(crate) fn location_names(entry: &Entry) -> impl Iterator<Item = &str> {
        std::iter::once(entry.name.as_str()).chain(world::aliases(entry))
    }

    /// Only a unique name or alias gets a link. File names alone do not count.
    pub fn place_named(&self, lower: &str) -> Option<&Entry> {
        name_looked_up();
        let mut found = self
            .link_names
            .get(lower)?
            .iter()
            .filter_map(|&at| self.location(at))
            .filter(|entry| Self::location_names(entry).any(|name| name.to_lowercase() == lower));
        let entry = found.next()?;
        found.next().is_none().then_some(entry)
    }

    /// The World word index includes aliases. Suggest the first matching name of
    /// each location, in World order, even when several names match.
    pub fn place_suggestions<'a>(&'a self, lower: &'a str) -> impl Iterator<Item = &'a str> {
        let mut docs = self.world_words.holding_phrase(lower);
        if !self.appended.is_empty() {
            docs.sort_by(|&a, &b| self.compare_items(self.world[a], self.world[b]));
        }
        docs.into_iter()
            .filter_map(|doc| self.location(self.world[doc]))
            .filter_map(move |entry| {
                Self::location_names(entry).find(|name| name.to_lowercase().contains(lower))
            })
    }

    /// World entries whose place is this one, read once with the index.
    pub fn inside(&self, entry: &Entry) -> Vec<usize> {
        if entry.kind != "world" {
            return Vec::new();
        }
        self.inside.get(&entry.id).cloned().unwrap_or_default()
    }

    /// The pages that link to this one or name it, each once.
    pub fn mentions_of(&self, id: Uuid) -> Vec<usize> {
        let mut pages: Vec<usize> = self.lines_about(id).iter().map(|m| m.source).collect();
        pages.dedup();
        pages
    }

    /// True when a link that names `name` can mean only the note at `at`: no other note has
    /// that name, file name, path or alias (`link_names`).
    pub fn names_only(&self, name: &str, at: usize) -> bool {
        self.link_names
            .get(&name.trim().to_lowercase())
            .is_none_or(|positions| positions.iter().all(|&position| position == at))
    }

    /// What play changed in a session: each Log line of a world entry that links to the
    /// session's note, with the entry it is on.
    pub fn world_changes(&self, session_note: &std::path::Path) -> Vec<(usize, &Line)> {
        let Some(campaign) = &self.campaign else {
            return Vec::new();
        };
        self.lines_about(NoteFile::session(&campaign.path, session_note).id())
            .iter()
            .filter_map(|mention| {
                let line = &self.items[mention.source].lines[mention.line?];
                (self.items[mention.source].entry.kind == "world" && line.in_log())
                    .then_some((mention.source, line))
            })
            .collect()
    }

    /// Every line on another page that links to this one or names it, by page.
    pub fn lines_about(&self, id: Uuid) -> &[Mention] {
        self.mentions.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Creatures by name, best first in the one creature order (M3, `Typed::creature`: the exact
    /// name, then a prefix, then anywhere, then a typo), then by origin, as Lookup and the
    /// encounter editor list them. It ranks only the items the search's words can match
    /// (`matching::SearchIndex::candidates`), never every creature.
    pub fn creatures_matching(&self, query: &str, limit: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let typed = Typed::new(&query);
        rank_candidates(self.words.candidates(&typed), |at| {
            let item = &self.items[at];
            if item.entry.kind != "creature" {
                return None;
            }
            #[cfg(any(test, feature = "test-support"))]
            RANKED.with(|ranked| ranked.set(ranked.get() + 1));
            Some((item.name_rank(&typed)?, item.origin()))
        })
        .take(limit)
        .map(|(.., at)| at)
        .collect()
    }

    /// For lists ordered by literal name rank, only a unique best title or alias
    /// can choose a file on the writer's behalf. Prose hits remain selectable.
    pub fn unique_first(&self, ranked: &[usize], words: &str) -> bool {
        let rank = |at: &usize| self.items[*at].name_match(words).map(|(tier, _)| tier);
        !words.is_empty()
            && ranked.first().and_then(rank).is_some_and(|first| {
                ranked
                    .get(1)
                    .and_then(rank)
                    .is_none_or(|second| first < second)
            })
    }

    /// NPCs, locations as a tree, other types, then notes by folder: those whose name or words
    /// hold the lower-case `search`. It reads only the world notes the search's words can match
    /// (`world_words`, the World list's own index), and no other item.
    pub fn world_groups(&self, search: &str) -> WorldGroups {
        self.world_groups_filtered(search, &creature_filter::Filter::default())
    }

    /// `world_groups` of the notes that `filter` keeps too. It reads only the notes of the
    /// narrower of the search's words (`world_words`) and the filter's narrowest fact
    /// (`world_facts`), and no other item.
    pub fn world_groups_filtered(
        &self,
        search: &str,
        filter: &creature_filter::Filter,
    ) -> WorldGroups {
        let query = filters::Query::parse(search);
        if query.filtered() {
            return self.group_notes(self.filtered_notes(&query, filter));
        }
        // The notes read, counted as the index gives them, before any other test.
        let read = |count: usize| {
            #[cfg(any(test, feature = "test-support"))]
            RANKED.with(|ranked| ranked.set(ranked.get() + count));
            let _ = count;
        };
        let Some(docs) =
            matching::Postings::narrowest([self.world_facts.filter_candidates(filter)], |limit| {
                self.world_words.containing([search], limit)
            })
        else {
            read(self.world.len());
            return self.world_groups_of(search, filter, 0..self.world.len());
        };
        read(docs.len());
        self.world_groups_of(search, filter, docs.iter().map(|&doc| doc as usize))
    }

    /// `world_groups_filtered` as it read every world note: the oracle the indexed one is held
    /// to.
    #[cfg(test)]
    fn world_groups_every(&self, search: &str, filter: &creature_filter::Filter) -> WorldGroups {
        self.world_groups_of(search, filter, 0..self.world.len())
    }

    /// One drawn row, kept with its search. The reader's words explain the match. The title,
    /// hidden data and comments never stand in for those words.
    pub fn match_line(&self, position: usize, terms: &[String]) -> Option<String> {
        self.match_excerpt(position, terms).map(|(words, _)| words)
    }

    fn match_excerpt(
        &self,
        position: usize,
        terms: &[String],
    ) -> Option<(String, Option<world::Passage>)> {
        #[cfg(any(test, feature = "test-support"))]
        MATCH_LINES.with(|read| read.set(read.get() + 1));
        let item = &self.items[position];
        if item.entry.kind == "world" || item.is_world_note() {
            return item
                .lines
                .iter()
                .find_map(|line| line.search_excerpt(terms))
                .map(|(shown, passage)| (shown, Some(passage)))
                .or_else(|| {
                    world_details(&item.entry).find_map(|(label, words)| {
                        matching::match_line([words], terms)
                            .map(|line| (format!("{label} · {line}"), None))
                    })
                });
        }
        Item::entry_match_line(&item.entry, item.reading(), terms).map(|words| (words, None))
    }

    /// Why World found a note. A title needs no explanation and hidden markup stays hidden.
    pub fn world_match(&self, position: usize, terms: &[String], kept: &str) -> Option<String> {
        self.world_excerpt(position, terms, kept)
            .map(|(words, _)| words)
    }

    /// Keep the exact source of the displayed excerpt, including repeated paragraphs.
    pub fn world_excerpt(
        &self,
        position: usize,
        terms: &[String],
        kept: &str,
    ) -> Option<(String, Option<world::Passage>)> {
        if terms.is_empty() {
            return None;
        }
        let item = &self.items[position];
        if let Some(alias) = item.matched_alias(&terms.join(" ")) {
            return Some((format!("Alias · {alias}"), None));
        }
        let matches = |words: &str| {
            let lower = words.to_lowercase();
            terms.iter().all(|term| lower.contains(term))
        };
        // A title already explains this hit. A stray occurrence of one
        // search term in the body must not move the reader down the note.
        if matches(&item.entry.name) {
            return None;
        }
        if let Some(alias) = world::aliases(&item.entry)
            .into_iter()
            .find(|alias| matches(alias))
        {
            return Some((format!("Alias · {alias}"), None));
        }
        if matches(&item.entry.path) {
            return (kept != item.entry.path)
                .then(|| (format!("File · {}", item.entry.path), None));
        }
        self.match_excerpt(position, terms)
    }

    /// The World filter's choices: each fact's values among the World notes, with how many
    /// have each, counted once for this index and shared with the open menu.
    pub fn world_choices(&self) -> Arc<creature_filter::Choices> {
        self.world_choices.clone()
    }

    /// `world_groups_filtered` of the world notes `docs` (places in `world`), in order.
    fn world_groups_of(
        &self,
        search: &str,
        filter: &creature_filter::Filter,
        docs: impl Iterator<Item = usize>,
    ) -> WorldGroups {
        self.group_notes(docs.filter_map(|doc| self.matching_note(doc, search, filter)))
    }

    fn matching_note(
        &self,
        doc: usize,
        search: &str,
        filter: &creature_filter::Filter,
    ) -> Option<usize> {
        let at = self.world[doc];
        let item = &self.items[at];
        ((item.lower.contains(search)
            || item.lower_body.as_str().contains(search)
            || item.entry.path.to_lowercase().contains(search))
            && filter.matches(&self.world_facets[doc]))
        .then_some(at)
    }

    fn group_notes(&self, positions: impl IntoIterator<Item = usize>) -> WorldGroups {
        let mut groups = WorldGroups::new();
        let mut locations = Vec::new();
        for at in positions {
            let group = self.world_group_key(at);
            if group.0 == 1 {
                locations.push(at);
                continue;
            }
            groups.entry(group).or_default().push((at, 0));
        }
        if !self.appended.is_empty() {
            self.sort_positions(&mut locations);
            for rows in groups.values_mut() {
                rows.sort_by(|&(a, _), &(b, _)| self.compare_items(a, b));
            }
        }
        if let Some(events) = groups.get_mut(&(2, HISTORY.to_owned())) {
            events.sort_by(|&(a, _), &(b, _)| self.event_order(a).cmp(&self.event_order(b)));
        }
        if !locations.is_empty() {
            groups.insert(
                (1, world::type_group(&world::WorldType::LOCATION)),
                self.location_tree(&locations),
            );
        }
        groups
    }

    /// The World list's group of the note at `position`: its folder for a plain note, History
    /// for a dated entry, else its type (NPCs first, then Locations, then the rest).
    pub fn world_group_key(&self, position: usize) -> (u8, String) {
        let entry = &self.items[position].entry;
        if entry.kind != "world" {
            // A note in the campaign folder itself has the empty path: the root group
            // (`design::FolderGroup::of_path` names it; no folder is called `Notes`).
            let folder = entry.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            return (3, folder.to_owned());
        }
        let kind = world::world_type(entry);
        // Whatever its type, a dated entry is history, and reads in date order.
        if world::when(entry).is_some() {
            (2, HISTORY.to_owned())
        } else if kind == world::WorldType::NPC {
            (0, world::type_group(&kind))
        } else if kind == world::WorldType::LOCATION {
            (1, world::type_group(&kind))
        } else {
            (2, world::type_group(&kind))
        }
    }

    /// The World list's facts of the note at `position`, or None for a note the list does not
    /// show.
    pub fn world_facets_of(&self, position: usize) -> Option<&creature_filter::Facets> {
        let doc = self.world.binary_search(&position).ok()?;
        self.world_facets.get(doc)
    }

    /// Walk iteratively so a long chain cannot exhaust the stack. A cyclic place is a
    /// root in the outline only. Its stored parent and its repair stay visible.
    pub fn location_tree(&self, locations: &[usize]) -> Vec<(usize, usize)> {
        let present: HashSet<usize> = locations.iter().copied().collect();
        let mut children = BTreeMap::<Option<usize>, Vec<usize>>::new();
        for &at in locations {
            let parent = self.parent(at).filter(|parent| {
                present.contains(parent) && !self.in_place_loop(self.items[at].entry.id)
            });
            children.entry(parent).or_default().push(at);
        }
        let mut rows = Vec::with_capacity(locations.len());
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            if let Some(at) = parent {
                rows.push((at, depth - 1));
            }
            if let Some(group) = children.remove(&parent) {
                stack.extend(group.into_iter().rev().map(|at| (Some(at), depth + 1)));
            }
        }
        rows
    }

    pub fn has_contents(&self, id: Uuid) -> bool {
        self.inside.contains_key(&id)
    }

    /// Direct contents or the subtree. Visit each entry once even for a loop.
    pub fn contents(&self, place: Uuid, nested: bool) -> HashSet<usize> {
        let mut found = HashSet::new();
        let mut stack = vec![place];
        while let Some(id) = stack.pop() {
            for &at in self.inside.get(&id).into_iter().flatten() {
                let child = self.items[at].entry.id;
                if child != place && found.insert(at) && nested {
                    stack.push(child);
                }
            }
        }
        found
    }

    /// The note a result opens, and the heading to show, for a heading's result.
    pub fn target_of(&self, position: usize) -> (usize, Option<String>) {
        if let Source::Heading(note, heading) = &self.items[position].source
            && let Some(note) = self.position(*note)
        {
            return (note, Some(heading.clone()));
        }
        (position, None)
    }

    /// A package can have a file at the same relative path as a campaign copy.
    pub fn duplicate_copies(&self, item: &Item) -> Option<&[DuplicateCopy]> {
        self.duplicate_world
            .get(&item.entry.path)
            .filter(|_| item.is_campaign_file())
            .map(AsRef::as_ref)
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    /// The item of id `id` read from the file `path` (a heading's path, `Note.md#Heading`, for a
    /// heading): two files can hold one id (a sync conflict's copy), and each is its own item.
    /// O(the files of that id).
    pub fn at_file(&self, id: Uuid, path: &str) -> Option<usize> {
        let exact = |at: &usize| self.items[*at].entry.path == path;
        self.id_files
            .get(&id)
            .and_then(|files| files.iter().copied().find(exact))
            .or_else(|| self.position(id).filter(exact))
    }

    /// The folder of the item at `at`: a note of the campaign's own (and its headings) is in the
    /// campaign; a book's entry is in its package, or the bundled rules.
    pub fn folder_of(&self, at: usize) -> Folder {
        let item = &self.items[at];
        if item.private || item.is_note() {
            Folder::Campaign
        } else if item.is_builtin() {
            Folder::Builtin
        } else {
            self.package_owners
                .get(&item.entry.id)
                .map_or(Folder::Campaign, |&owner| Folder::Package(owner))
        }
    }

    /// The entry a Lookup result at `position` hands on: its file, and for a heading's result
    /// its note's file and the heading.
    pub fn entry_file(&self, position: usize) -> Option<EntryFile> {
        self.items.get(position)?;
        let (at, heading) = self.target_of(position);
        let entry = &self.items[at].entry;
        Some(EntryFile {
            folder: self.folder_of(at),
            path: entry.path.clone(),
            id: entry.id,
            heading,
        })
    }

    /// The item of `file`: the file in that folder, or a plain note's own heading item.
    /// For typed notes the caller passes the checked heading to `link_to_section`.
    /// The one way a handed-on entry becomes an item, for the Library's rows and Lookup's. O(the
    /// files of its id), or one look by path for a campaign file. Why there is none, in the DM's
    /// words: the id is another folder's file (two packages claim it, and Splat reads the other),
    /// the file is gone from the index, or the heading is gone from the note.
    pub fn at_entry_file(&self, file: &EntryFile) -> Result<usize, String> {
        let fits = |at: &usize| {
            self.items[*at].entry.path == file.path && self.folder_of(*at) == file.folder
        };
        let found = self
            .files_with_id(file.id)
            .iter()
            .copied()
            .chain(self.position(file.id))
            .find(fits)
            // A campaign file whose id two files claim has an id of its path here.
            .or_else(|| {
                (file.folder == Folder::Campaign)
                    .then(|| self.at_path(&file.path))
                    .flatten()
                    .filter(fits)
                    .filter(|&at| {
                        let item = &self.items[at];
                        item.duplicate_identity
                            && item
                                .entry
                                .fields
                                .get("splat_id")
                                .and_then(|id| id.as_str())
                                .and_then(|id| Uuid::parse_str(id).ok())
                                == Some(file.id)
                    })
            });
        let Some(at) = found else {
            return Err(match self.position(file.id) {
                Some(other) if self.folder_of(other) != file.folder => format!(
                    "Another file claims this entry’s id, and Splat reads that one ({}). Repair \
                     the copy in the Library first.",
                    self.items[other].owner
                ),
                _ => "Lookup does not hold that entry, so no link can name it.".to_owned(),
            });
        };
        let Some(heading) = &file.heading else {
            return Ok(at);
        };
        // A typed note owns its headings. A plain note's heading has its own item.
        if self.items[at].searchable_headings().contains(heading) {
            return Ok(at);
        }
        // A heading's item is known by its path in its note (`Note.md#Heading`).
        let path = format!("{}#{heading}", file.path);
        self.position(crate::world::note_id(&path))
            .filter(|&found| {
                self.items[found].entry.path == path
                    && matches!(self.items[found].source, Source::Heading(..))
            })
            .ok_or_else(|| format!("The heading “{heading}” is gone from the note."))
    }

    /// The entry a result at `position` reads: itself, or for a heading's result its note.
    pub fn entry_of(&self, position: usize) -> usize {
        self.target_of(position).0
    }

    /// A file action needs an exact campaign path. Link resolution can
    /// also return a sibling that differs in case or has one more extension.
    pub fn campaign_file(&self, campaign: Uuid, path: &str) -> Option<usize> {
        self.locations
            .get(&(
                crate::library::OwnerKey::Campaign(campaign),
                path.to_owned(),
            ))
            .copied()
    }

    /// The campaign's note at `path` (from the campaign's root, with or without `.md`): one look
    /// in the index's map of file names, then the paths of what it names. The note whose path is
    /// `path` as written (or with `.md` added) exactly; else, in another case and with at most
    /// one `.md` taken off each, only when that names one note (`NPCs/Rook.md` and
    /// `NPCs/rook.md` are two notes: a third spelling names neither; `Gate.md` and
    /// `Gate.md.md` are two notes too).
    pub fn at_path(&self, path: &str) -> Option<usize> {
        let written = path.trim();
        // The map's key for the file (`file_keys`).
        let key = {
            let bare = written.trim_end_matches(".md");
            bare.rsplit('/').next().unwrap_or(bare).to_lowercase()
        };
        let named = self.files.get(&key)?;
        let path_at = |at: &usize| self.items[*at].entry.path.as_str();
        let with_md = format!("{written}.md");
        if let Some(exact) = named
            .iter()
            .copied()
            .find(|at| path_at(at) == written || path_at(at) == with_md)
        {
            return Some(exact);
        }
        let one_md_off = |path: &str| path.strip_suffix(".md").unwrap_or(path).to_owned();
        let wanted = one_md_off(written);
        let found: Vec<usize> = named
            .iter()
            .copied()
            .filter(|at| one_md_off(path_at(at)).eq_ignore_ascii_case(&wanted))
            .collect();
        match found[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Lookup ranks the filtered notes by name too. World retains the group order.
    fn filtered_hits(&self, query: &filters::Query) -> Vec<usize> {
        let mut notes = self.filtered_notes(query, &Default::default());
        if !self.appended.is_empty() {
            self.sort_positions(&mut notes);
        }
        let words = query.text.trim().to_lowercase();
        if !words.is_empty() {
            notes.sort_by_cached_key(|&at| {
                self.items[at]
                    .name_match(&words)
                    .map_or(u8::MAX, |(tier, _)| tier)
            });
        }
        notes
    }

    /// Best first: exact name, then a prefix, then a word, then anywhere in the name, then
    /// each word of the search in any order. Then the section's name, then a note's words. A
    /// typo comes last: in a name, and then, last of all, in a note's words. A creature's name
    /// ranks in the one creature order (M3: a word and anywhere are one tier); results of one
    /// rank, of any kind, sort by origin and then by name.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let parsed = filters::Query::parse(query);
        if parsed.filtered() {
            return self.filtered_hits(&parsed);
        }
        self.search_ranks(&query.trim().to_lowercase())
            .into_iter()
            .map(|(at, _)| at)
            .collect()
    }

    /// `search`, with true for a result found only with a typo. It ranks only the items the
    /// search's words can match (`matching::SearchIndex`) and those of a section it names.
    #[cfg(test)]
    fn search_typos(&self, query: &str) -> Vec<(usize, bool)> {
        self.search_ranks(query)
            .into_iter()
            .map(|(at, rank)| (at, rank.typo))
            .collect()
    }

    fn search_ranks(&self, query: &str) -> Vec<(usize, Rank)> {
        let typed = Typed::new(query);
        let bodies = self.bodies.search(&typed);
        self.ranked(&typed, query, self.candidates(&typed), bodies)
    }

    fn candidates(&self, typed: &Typed) -> Vec<usize> {
        let mut candidates = self.words.candidates(typed);
        if let Some(section) = self.sections.get(typed.phrase()) {
            candidates.extend(section.iter().copied());
            candidates.sort_unstable();
            candidates.dedup();
        }
        candidates
    }

    /// Pinning and linking pick entries by their names, sections and World
    /// text. Only the link picker also lists sessions.
    pub fn pin_candidates(&self, query: &str) -> Vec<usize> {
        let typed = Typed::new(query);
        self.ranked(&typed, query, self.candidates(&typed), HashMap::new())
            .into_iter()
            .map(|(at, _)| at)
            .collect()
    }

    /// Rank once and sort only the best results for the note editor's link picker.
    pub fn search_best(&self, query: &str, best: usize) -> (Vec<usize>, usize) {
        if !self.sections.contains_key(query)
            && let Some(hits) = self.short_names.best(query, best)
            && let Some(total) = self.words.short_word_count(query)
        {
            return (hits, total);
        }
        let typed = Typed::new(query);
        let mut found = self.rank(&typed, query, self.candidates(&typed), |item| {
            item.searched() || item.note_role() == Some(Role::Session)
        });
        let total = found.len();
        let order = |a: &_, b: &_| self.compare_hits(a, b);
        if found.len() > best {
            found.select_nth_unstable_by(best, order);
            found.truncate(best);
        }
        found.sort_unstable_by(order);
        (found.into_iter().map(|(_, _, at)| at).collect(), total)
    }

    /// `search_typos` as it ranked every item: the oracle the indexed search is held to.
    #[cfg(test)]
    fn search_typos_every(&self, query: &str, prose: &[(usize, String)]) -> Vec<(usize, bool)> {
        let typed = Typed::new(query);
        let bodies = prose
            .iter()
            .filter_map(|(i, text)| Some((*i, typed.with_text(None, text, 7)?)))
            .collect();
        self.ranked(&typed, query, 0..self.items.len(), bodies)
            .into_iter()
            .map(|(at, rank)| (at, rank.typo))
            .collect()
    }

    /// The items of `candidates` that `typed` finds, best first.
    fn ranked(
        &self,
        typed: &Typed,
        query: &str,
        candidates: impl IntoIterator<Item = usize>,
        mut bodies: HashMap<usize, Rank>,
    ) -> Vec<(usize, Rank)> {
        let mut found = self.rank(typed, query, candidates, Item::searched);
        for (rank, _, at) in &mut found {
            if let Some(body) = bodies.remove(at) {
                *rank = (*rank).min(body);
            }
        }
        found.extend(
            bodies
                .into_iter()
                .map(|(at, rank)| (rank, self.items[at].origin(), at)),
        );
        found.sort_unstable_by(|a, b| self.compare_hits(a, b));
        found
            .into_iter()
            .map(|(rank, _, index)| (index, rank))
            .collect()
    }

    fn compare_hits(
        &self,
        &(rank, origin, at): &(Rank, Origin, usize),
        &(other, source, pos): &(Rank, Origin, usize),
    ) -> std::cmp::Ordering {
        (rank, origin)
            .cmp(&(other, source))
            .then_with(|| self.compare_items(at, pos))
    }

    /// The items of `candidates` that `typed` finds, among those `wanted` takes, unsorted.
    fn rank(
        &self,
        typed: &Typed,
        query: &str,
        candidates: impl IntoIterator<Item = usize>,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<(Rank, Origin, usize)> {
        candidates
            .into_iter()
            .filter_map(|index| {
                #[cfg(any(test, feature = "test-support"))]
                RANKED.with(|ranked| ranked.set(ranked.get() + 1));
                let item = &self.items[index];
                if !wanted(item) {
                    return None;
                }
                let name = item.name_rank(typed);
                let section = || item.section.label().to_lowercase() == query;
                let name = matching::with_other(name, name.is_none_or(|r| r.typo) && section());
                // A session is only a name candidate for the link picker.
                let rank = if item.searched() || item.lower_body.contains(query) {
                    typed.with_text(name, &item.lower_body, 7)?
                } else {
                    name?
                };
                Some((rank, item.origin(), index))
            })
            .collect()
    }
}

impl view::Links for ContentIndex {
    fn find(&self, reference: &Reference) -> Option<(usize, String)> {
        let index = self.position_of(reference)?;
        Some((index, self.items[index].entry.name.clone()))
    }
    fn find_spell(&self, reference: &Reference) -> Result<(usize, String), &'static str> {
        let files = match reference {
            Reference::Id(id) => self.files_with_id(*id),
            Reference::Key(key) => self.files_with_key(key),
        };
        view::unique_spell(self, files.iter().copied())
    }
    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)> {
        self.spells
            .iter()
            .filter(|index| names_word(text, &self.items[**index].entry.name))
            .map(|index| (*index, self.items[*index].entry.name.clone()))
            .collect()
    }
    fn spell_named(&self, name: &str) -> Option<(usize, String)> {
        let mut named = self
            .spells
            .iter()
            .map(|index| (*index, &self.items[*index].entry))
            .filter(|(_, entry)| entry.name.eq_ignore_ascii_case(name));
        let (index, entry) = named.next()?;
        // As the Library's: two copies of one spell (one id) are not chosen between by name.
        if named.any(|(_, other)| other.id == entry.id) {
            return None;
        }
        Some((index, entry.name.clone()))
    }
    fn entry(&self, index: usize) -> Option<&splat::content::Entry> {
        self.items.get(index).map(|item| &item.entry)
    }
    fn is_builtin(&self, index: usize) -> bool {
        self.items.get(index).is_some_and(|item| item.is_builtin())
    }
    fn spell_cache(&self) -> Option<&crate::library::spells::SpellCache> {
        Some(&self.spell_cache)
    }
    fn revision(&self) -> design::memo::Revision {
        // The index never changes; its cache is new with it.
        self.spell_cache.revision()
    }
}

/// The typed words (in lower case) that name an entry: the whole name, and the name without
/// its kind tag (`Frightened [Condition]` for `frightened`), lowercased like search words.
/// Such a typed word names that entry, so Lookup offers no `New NPC` or `New location` of it
/// (FK9). The index keeps them for every item (`ContentIndex::names_exactly`).
fn exact_names(name: &str) -> [String; 2] {
    let bare = KIND_TAGS
        .iter()
        .find_map(|tag| name.trim_end().strip_suffix(tag))
        .map_or(name, str::trim_end);
    [name.to_lowercase(), bare.to_lowercase()]
}

/// The kind tags that rule glossaries put after a name. Only these: `Mara [North]` is a name
/// of the DM's, whose words in brackets are part of it.
const KIND_TAGS: [&str; 5] = [
    " [Action]",
    " [Area of Effect]",
    " [Attitude]",
    " [Condition]",
    " [Hazard]",
];

/// A place on Back's trail: what the reader showed (`panel_view::Showing`), by a lasting identity.
#[derive(Clone, Debug, PartialEq)]
enum Shown {
    /// Back from a rule's history returns to this tracker in the overlay.
    Tracker(Uuid, String),
    Entry(EntryFile),
    /// A session or event keeps its identity across title changes.
    Written(WrittenIn),
    /// The held NPC's card, while the NPC is held.
    Card,
}

/// Back restores the search that opened the reference. Recent only needs the reference.
struct Visit {
    shown: Shown,
    selected: Option<Selection>,
    passage: u64,
    target: Option<world::Passage>,
}

/// A row number belongs to one set of matches. Keep the address of the result
/// instead so another reading of the files can put the keyboard on the same row.
#[derive(Clone)]
struct Selection {
    section: Option<usize>,
    query: String,
    result: ResultAddress,
    expanded: bool,
    open: bool,
}

#[derive(Clone, PartialEq)]
enum ResultAddress {
    Entry(EntryFile),
    Written(WrittenIn),
}

/// One of the entries this window opened last (`Lookup::recent`), by its place on Back's trail's
/// identity: a press opens that entry wherever it now is.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent(Shown);

/// A row of the recent entries (`Lookup::recent`).
#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    pub recent: Recent,
    pub title: String,
    /// The entry's type and source, or the note's session or date.
    pub detail: String,
    /// Another row has this title: the row shows `detail` too.
    pub shared: bool,
}

/// The most recent entries an empty Lookup lists, and how far back on the trail it looks for
/// them: a frame reads at most this many places, however long the trail grows.
const RECENT_SHOWN: usize = 5;
const RECENT_LOOKS: usize = 50;

/// Where a step on the trail lands, found in the current index and notes.
enum Landing {
    Entry(usize),
    Written(usize),
    Card,
}

/// Where Lookup is drawn ([`Lookup::place`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nowhere: the side panel is closed and no tile shows Lookup.
    Closed,
    /// The side panel beside the page.
    Panel,
    /// The DM screen's Lookup tile on the grid shown. The side panel does not open there.
    Tile,
    /// The grid shown has the Lookup tile, in Arrange mode: the tile is a stand-in, so Lookup
    /// is drawn nowhere, and Ctrl+K and Ctrl+T do nothing. The side panel does not open there.
    Arranged,
}

/// How Lookup's search field takes the keyboard at its next draw ([`Lookup::take_focus_search`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFocus {
    /// It does not take it.
    #[default]
    Keep,
    /// With its words selected, so typing replaces them (Ctrl+K).
    Selected,
    /// Enter accepted the first match while it was still loading.
    Reader,
}

/// What the page leaves Lookup this frame: the one answer of `pages::screen::lookup_host`,
/// which the shell gives Lookup once a frame (`SplatRoot::place_lookup`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Host {
    /// No Lookup tile on the page: the side panel, open or closed.
    #[default]
    Free,
    /// The Lookup tile of the grid shown, in Play.
    Tile,
    /// The Lookup tile of the grid shown, in Arrange.
    Arranged,
}

/// The front view owns both history keys, even when only Back is available.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryOwner {
    Trackers,
    Choice,
    Reader,
}

enum WaitingFor {
    Id(Uuid),
    Search,
    AcceptSearch,
    Link(card::PendingLink, LinkVisit),
}

/// Trackers shares Lookup's host. Its return destination belongs to the
/// opening command, regardless of which control takes the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Lookup,
    /// A compact Run temporarily needed the panel's room.
    Interrupted,
    TrackersOverLookup,
    TrackersFromClosed,
}

/// Back from a sibling Lookup tab belongs to the entry this press opened.
/// When the press precedes the first read, the same visit gets its id later.
#[derive(Clone, Default)]
pub struct LinkVisit(Arc<std::sync::OnceLock<(Uuid, u64)>>);

impl LinkVisit {
    pub fn is_current(&self, lookup: &Lookup) -> bool {
        self.0.get().is_some_and(|&(id, passage)| {
            lookup.current_id() == Some(id) && lookup.passage() == passage
        })
    }

    #[cfg(test)]
    fn id(&self) -> Option<Uuid> {
        self.0.get().map(|&(id, _)| id)
    }
}

pub struct Lookup {
    draft_editor: splat_content::recovery::Editor,
    /// The side panel is open: the DM opened Lookup beside the page. While Lookup is drawn in a
    /// tile ([`Place::Tile`]) it stays as the DM left it, so a page without the tile shows the
    /// panel as before. Read where Lookup is drawn from [`Lookup::place`], never from this.
    pub open: bool,
    /// What the page leaves Lookup. The shell sets it once a frame (`SplatRoot::place_lookup`).
    host: Host,
    query: panel_view::search_words::SearchWords,
    search_context: Option<StateContext>,
    index: Option<Arc<ContentIndex>>,
    /// The next index, being read: a load of every file or a follow of `index` (`poll`).
    pending: Option<mpsc::Receiver<Result<ContentIndex, String>>>,
    /// What the next index must take in beyond `index` and the one being read: the one owner of
    /// the next index. A write while a read runs waits here, never in a read that may have
    /// read the file before it; `poll` starts it from the index that read lands.
    next: Changed,
    error: Option<String>,
    scope: Option<(Option<Uuid>, Vec<Uuid>)>,
    current: Option<usize>,
    /// What the DM wrote, from the folder read and the open draft. Each change is a new revision,
    /// which a view of a found note keys what it makes from the words by.
    written: Arc<design::memo::Revised<WrittenNotes>>,
    /// Only one background preparation at a time, including across revisions.
    preparing_written: Option<mpsc::Receiver<()>>,
    /// The note or event being read, in place of an entry.
    reading_written: Option<usize>,
    /// What was on screen, by identity. A new index or a reordered session list can change positions.
    trail: Trail<Visit>,
    /// A deliberate heading jump keeps a distinct scroll position for Back and Forward.
    passage: u64,
    visits: world::passage::Visits,
    target: Option<world::Passage>,
    /// What is on screen is the best match of the words being typed (`show_typed`).
    typed_shown: bool,
    waiting_for: Option<WaitingFor>,
    focus_search: SearchFocus,
    results_open: bool,
    /// `Show all` lists every match in place. New words return to five.
    show_all: bool,
    selected: Option<Selection>,
    highlight: Option<usize>,
    /// An entry the DM asked to see in the Library.
    pub open_in_library: Option<panel_view::OpenEntry>,
    /// A note or an event the DM asked to see where it lives.
    pub open_written: Option<(WrittenIn, Option<panel_view::Excerpt>)>,
    /// A draft there means this entry cannot open there yet. Reading here still works.
    pub library_draft: bool,
    campaign: Option<Campaign>,
    pub reader: Reader,
    create_error: Option<String>,
    /// What the generator rolled, until the DM saves it or lets it go.
    held: HeldNpc,
    /// Whether that NPC's card is the view. An entry that opens takes its place, under the
    /// row `<name> ✎ Unsaved NPC · Show`.
    generated_shown: bool,
    pub open_world_repair: Option<String>,
    /// A generated NPC that `Use your own names` hands to the World page.
    pub open_world_names: bool,
    /// A check of campaign and package files, away from the frame.
    pub files_changed: bool,
    checking: Option<mpsc::Receiver<Changed>>,
    /// The check of the files is started (at the first poll, and again each time the window gets
    /// the focus back: `check_files`).
    files_checked: bool,
    view: View,
    /// One focus request, consumed either in Trackers or in the rule's reader.
    tracker_focus: Option<(Uuid, String)>,
}

/// Positions in a result belong to these two revisions, from dispatch through preview.
#[derive(Clone)]
struct SearchSnapshot {
    index: Arc<ContentIndex>,
    written: Arc<design::memo::Revised<WrittenNotes>>,
}

impl SearchSnapshot {
    fn find(self, query: String) -> Matches {
        #[cfg(test)]
        let before = RANKED.get();
        let parsed = filters::Query::parse(&query);
        let (hits, new_name) = if parsed.filtered() {
            // A filter asks for World notes. Its value is never a title to create.
            let notes = self.index.filtered_hits(&parsed);
            (
                notes.into_iter().map(Hit::Entry).collect::<Vec<_>>().into(),
                false,
            )
        } else {
            self.written.find(&self.index, &query)
        };
        let found = self.matches(query, hits, new_name, &parsed.text);
        #[cfg(test)]
        let found = Matches {
            ranked: RANKED.get() - before,
            ..found
        };
        found
    }

    fn matches(self, query: String, hits: letters::Hits, new_name: bool, text: &str) -> Matches {
        // Exact titles and aliases come first among World notes. Count files,
        // not headings, and respect filters that leave only one candidate.
        let text = text.trim();
        let ambiguous = self.index.shared_link_name(text)
            && hits
                .iter()
                .filter_map(|hit| match hit {
                    Hit::Entry(at) if self.index.items[at].in_world() => {
                        Some(&self.index.items[at])
                    }
                    _ => None,
                })
                .take(2)
                .filter(|item| matches!(item.name_match(text), Some((0, _))))
                .count()
                == 2;
        Matches {
            #[cfg(test)]
            ranked: 0,
            source: self,
            ambiguous,
            made: next_made(),
            terms: crate::matching::search_terms(text, false),
            query,
            hits,
            lines: Default::default(),
            new_name,
        }
    }
}

type Excerpt = (String, Option<world::Passage>);

struct Matches {
    #[cfg(test)]
    ranked: usize,
    source: SearchSnapshot,
    /// Two World notes match the exact title or alias in this result.
    ambiguous: bool,
    /// A number of its own (`next_made`): the result list's keys know new matches by it.
    made: u64,
    /// The text, trimmed and in lower case.
    query: String,
    /// Its words, marked in each row (`matching::search_terms`).
    terms: Vec<String>,
    hits: letters::Hits,
    /// Each drawn row's match line, by its place in `hits`, read the first time the row is
    /// drawn (`ContentIndex::match_line`): new words make new matches, so it is never stale.
    lines: std::cell::RefCell<HashMap<usize, Option<Excerpt>>>,
    /// No entry and no note has the typed name: `New NPC “…”` and `New location “…”`.
    new_name: bool,
}

impl Matches {
    /// Row text and its destination come from one read of the indexed note.
    fn excerpt(&self, row: usize) -> Option<Excerpt> {
        let hit = self.hits.get(row)?;
        let index = &self.source.index;
        self.lines
            .borrow_mut()
            .entry(row)
            .or_insert_with(|| match hit {
                Hit::Entry(position) if index.items[position].in_world() => {
                    index.world_excerpt(position, &self.terms, "")
                }
                Hit::Entry(position) => index.match_excerpt(position, &self.terms),
                Hit::Heading(..) => None,
                Hit::Written(at) => crate::matching::match_line(
                    self.source.written[at].visible_words().lines(),
                    &self.terms,
                )
                .map(|words| (words, None)),
            })
            .clone()
    }
}

// How many times an index was asked whether it has a typed name (`ContentIndex::names_exactly`,
// `WrittenSearches::has_title`), on this thread: a test counts the work of a frame where it is
// done, not where it is asked for.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static NAMES_LOOKED_UP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// The place loop warnings made (`place_loop_words`), on this thread.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static LOOP_WORDS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// The items looked at to find the note a place or a group names (`world_value_target`), on
// this thread: a test counts that a name is found among its own items, not among all.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static TARGETS_VISITED_BY_NAME: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count one item looked at for a named place or group (`TARGETS_VISITED_BY_NAME`).
fn named_target_visited() {
    #[cfg(any(test, feature = "test-support"))]
    TARGETS_VISITED_BY_NAME.with(|visited| visited.set(visited.get() + 1));
}

/// Count one exact-name look-up (`NAMES_LOOKED_UP`).
fn name_looked_up() {
    #[cfg(any(test, feature = "test-support"))]
    NAMES_LOOKED_UP.with(|looked| looked.set(looked.get() + 1));
}

/// The stamp of every file of the campaign and of the registered packages (even when there is
/// no active campaign), now.
fn walk_stamps(modules: &[Module], campaign: Option<&Campaign>) -> HashMap<PathBuf, world::Stamp> {
    let mut stamps = HashMap::new();
    for root in campaign
        .map(|c| &c.path)
        .into_iter()
        .chain(modules.iter().map(|m| &m.path))
    {
        world::stamps(root, &mut stamps);
    }
    stamps
}

/// The stamp of each file an index read, taken together with its read: the stamp stands for
/// the bytes the index holds, or is `None` when the file moved while it was read. The files
/// check (`changed`) follows each file whose stamp differs, so an outside change is never
/// hidden by a stamp of other bytes. A patch replaces only the stamps of the files it read.
#[derive(Clone, Debug, Default)]
struct FilesSeen(imbl::HashMap<PathBuf, Option<world::Stamp>>);

impl FilesSeen {
    /// The stamps of a load: a file keeps its stamp only when it is the same `before` and
    /// `after` every read of the load.
    fn around(
        before: HashMap<PathBuf, world::Stamp>,
        after: &HashMap<PathBuf, world::Stamp>,
    ) -> Self {
        let mut seen: imbl::HashMap<PathBuf, Option<world::Stamp>> = before
            .into_iter()
            .map(|(path, stamp)| {
                let same = after.get(&path) == Some(&stamp);
                (path, same.then_some(stamp))
            })
            .collect();
        for path in after.keys() {
            seen.entry(path.clone()).or_insert(None);
        }
        Self(seen)
    }

    /// `file` was read again, with `stamp` (`None` when it moved during the read).
    fn read(&mut self, file: PathBuf, stamp: Option<world::Stamp>) {
        self.0.insert(file, stamp);
    }

    /// The files whose stamp `now` differs from the one read: changed, added, removed, or read
    /// while they moved. In path order.
    fn changed(&self, now: &HashMap<PathBuf, world::Stamp>) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = self
            .0
            .iter()
            .filter(|(path, stamp)| stamp.is_none() || now.get(*path) != stamp.as_ref())
            .map(|(path, _)| path.clone())
            .chain(
                now.keys()
                    .filter(|path| !self.0.contains_key(*path))
                    .cloned(),
            )
            .collect();
        changed.sort();
        changed
    }
}

/// For a test without a window (`world::Reader`'s default).
#[cfg(any(test, feature = "test-support"))]
impl Default for Lookup {
    fn default() -> Self {
        Self::with_world_notes(&Default::default())
    }
}

impl Lookup {
    pub fn with_world_notes(notes: &crate::world::texts::WorldNotes) -> Self {
        Self {
            draft_editor: Default::default(),
            open: false,
            host: Default::default(),
            query: Default::default(),
            search_context: None,
            index: None,
            pending: None,
            next: Default::default(),
            error: None,
            scope: None,
            current: None,
            written: Default::default(),
            preparing_written: None,
            reading_written: None,
            trail: Default::default(),
            passage: 0,
            visits: Default::default(),
            target: None,
            typed_shown: false,
            waiting_for: None,
            focus_search: Default::default(),
            results_open: false,
            show_all: false,
            selected: None,
            highlight: None,
            open_in_library: None,
            open_written: None,
            library_draft: false,
            campaign: None,
            reader: notes.reader(),
            create_error: None,
            held: Default::default(),
            generated_shown: false,
            open_world_repair: None,
            open_world_names: false,
            files_changed: false,
            checking: None,
            files_checked: false,
            view: Default::default(),
            tracker_focus: None,
        }
    }

    /// Until the next index lands, Recent play still shows the last snapshot.
    pub fn updating_index(&self) -> bool {
        self.pending.is_some() || self.next != Changed::Nothing
    }

    /// Routing can request another read after this frame's poll. A test must also wait
    /// for that read and for the file check requested when the window gets focus.
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        !self.files_checked || self.next != Changed::Nothing || self.read_in_flight()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn read_in_flight(&self) -> bool {
        self.pending.is_some() || self.checking.is_some() || self.search_pending()
    }

    /// Block until the index read and the files check in flight have their results (their
    /// completion signals, never a clock), and hand them to the next `poll`, which takes them
    /// as it takes any. A test's wait. `false` when neither was in flight. The files check
    /// counts: when it lands late and finds a change, every page reads again (`files_changed`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) -> bool {
        if let panel_view::search_words::SearchState::Pending { answer, .. } = &mut self.query.state
        {
            crate::state_context::wait_for_answer(answer);
        }
        if let Some(checking) = &mut self.checking {
            crate::state_context::wait_for_answer(checking);
        }
        if let Some(pending) = &mut self.pending {
            crate::state_context::wait_for_answer(pending);
        }
        self.read_in_flight()
    }

    pub fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.clone()
    }

    /// Creation needs the actual type key. Distinct types can share a display label.
    pub fn custom_types(&self) -> Option<(u64, &ChoiceList<world::WorldType>)> {
        let index = self.index.as_ref()?;
        Some((index.generation(), &index.world_lists.custom_types))
    }

    /// A test's read of the index that stops before it gives an answer, as a failed read does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_reading(&mut self) {
        let (_, stopped) = mpsc::channel();
        self.pending = Some(stopped);
        self.index = None;
    }

    /// Load or reload in the background when the active campaign or packages change.
    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.search_context = Some(ctx.clone());
        self.prepare_written(ctx);
        let active = campaigns.active_campaign();
        // At the first poll, show what was written while the app was closed; when the window
        // gets the focus back (`check_files`), what was just written in Obsidian or a file manager.
        if !self.files_checked {
            // There is nothing to compare on the first load. A new check
            // always replaces any older one, even after the index went away.
            self.checking = self.index.clone().map(|index| {
                let campaign = active.clone();
                let modules = campaigns.modules().to_vec();
                ctx.background(move || {
                    // Against the index on screen when the check started: a later index followed
                    // its own writes, so a file found here again is only read once more.
                    let now = walk_stamps(&modules, campaign.as_ref());
                    index.files_changed(&index.files_seen.changed(&now))
                })
            });
        }
        self.files_checked = true;
        if let Some(changed) = self.checking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.checking = None;
            if changed != Changed::Nothing {
                self.next.add(changed);
                self.files_changed = true;
            }
        }
        if self.campaign.as_ref().map(|c| c.id) != active.as_ref().map(|c| c.id) {
            self.transition(Transition::Campaign(active.as_ref().map(|c| c.id)));
        }
        self.campaign = active.clone();
        let scope = (
            active.as_ref().map(|c| c.id),
            campaigns.modules().iter().map(|m| m.id).collect::<Vec<_>>(),
        );
        if self.scope.as_ref() != Some(&scope) {
            // Another campaign or other packages: a load reads all of them.
            self.scope = Some(scope);
            self.next = Changed::Nothing;
            self.start_load(ctx, campaigns.modules().to_vec(), active.clone());
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    let identity = self.current_file();
                    match result {
                        Ok(index) => {
                            self.current = identity.and_then(|file| file.position_in(&index));
                            // A link's choice names places in the old index.
                            self.reader.drop_choice();
                            self.index = Some(Arc::new(index));
                            self.check_passage();
                            self.restart_search();
                            self.error = None;
                            // A read started before New or Save may finish just as the
                            // new read is queued. Only the latter can open the new file.
                            if matches!(self.next, Changed::Nothing) {
                                self.finish_waiting();
                            }
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Reading stopped.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // What was written since: a load of everything replaces a read in flight; files
        // follow the index that is on screen once no read is in flight.
        match std::mem::take(&mut self.next) {
            Changed::Nothing => {}
            Changed::Everything => self.start_load(ctx, campaigns.modules().to_vec(), active),
            Changed::Notes(paths) => match &self.index {
                _ if self.pending.is_some() => self.next = Changed::Notes(paths),
                Some(index) if index.modules == campaigns.modules() && index.campaign == active => {
                    self.start_follow(ctx, Arc::clone(index), paths);
                }
                _ => self.start_load(ctx, campaigns.modules().to_vec(), active),
            },
        }
        self.finish_search();
    }

    /// Splat wrote these files: the next index takes them in (`poll`).
    pub fn files_written(&mut self, changed: Changed) {
        self.next.add(changed);
    }

    /// The window got the focus back: the next poll checks the campaign and package files, and
    /// every page reads them again when they changed (`files_changed`).
    pub fn check_files(&mut self) {
        self.files_checked = false;
    }

    /// Content on disk changed, for example after a copy: every file is read again.
    pub fn refresh(&mut self) {
        self.next.add(Changed::Everything);
    }

    /// The next index from `index` and the files at `paths` (`ContentIndex::followed`).
    fn start_follow(
        &mut self,
        ctx: &StateContext,
        index: Arc<ContentIndex>,
        paths: BTreeSet<crate::library::FileId>,
    ) {
        self.pending = Some(ctx.background(move || index.follow_files(&paths)));
    }

    fn start_load(&mut self, ctx: &StateContext, modules: Vec<Module>, campaign: Option<Campaign>) {
        // The lists of the index on screen, which the new one's World picker lists follow.
        let before = self
            .index
            .as_ref()
            .filter(|index| {
                index.campaign.as_ref().map(|c| c.id) == campaign.as_ref().map(|c| c.id)
            })
            .cloned();
        self.pending = Some(ctx.background(move || {
            ContentIndex::load_after(&modules, campaign.as_ref(), before.as_deref())
        }));
    }

    /// The entry on screen.
    pub fn current_id(&self) -> Option<Uuid> {
        let index = self.index.as_ref()?;
        Some(index.items.get(self.current?)?.entry.id)
    }

    fn current_file(&self) -> Option<EntryFile> {
        self.index.as_ref()?.entry_file(self.current?)
    }

    pub fn link_visit(&self) -> LinkVisit {
        if let Some(WaitingFor::Link(_, visit)) = &self.waiting_for {
            return visit.clone();
        }
        let visit = LinkVisit::default();
        if let Some(id) = self.current_id() {
            let _ = visit.0.set((id, self.passage));
        }
        visit
    }

    fn prepare_written(&mut self, ctx: &StateContext) {
        if let Some(job) = &self.preparing_written {
            if matches!(job.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return;
            }
            self.preparing_written = None;
        }
        if self.written.len() > crate::body_search::INLINE_LIMIT
            && self.written.search.get().is_none()
        {
            let notes = self.written.clone();
            self.preparing_written = Some(ctx.background(move || {
                notes.searches();
            }));
        }
    }

    /// The found notes, read again: a note being read stays open by where it lives, never by
    /// its place in the list.
    pub fn set_written(&mut self, written: Vec<Written>) {
        let reading = self
            .reading_written
            .and_then(|at| self.written.get(at))
            .map(|note| note.place.clone());
        let at = written
            .iter()
            .enumerate()
            .map(|(at, note)| (note.place.clone(), at))
            .collect();
        self.written = Arc::new(design::memo::Revised::new(WrittenNotes {
            notes: written.into_iter().collect(),
            at: Arc::new(at),
            search: Default::default(),
        }));
        self.reading_written = reading.and_then(|place| self.written.at.get(&place).copied());
        self.restart_search();
    }

    /// Follow changed session drafts and event words in place. Search workers
    /// keep the previous snapshot until their pending answer is replaced.
    pub fn replace_written(&mut self, changes: Vec<Written>) -> bool {
        let Some(changes) = changes
            .into_iter()
            .map(|note| Some((*self.written.at.get(&note.place)?, note)))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if changes.is_empty() {
            return true;
        }
        let before = self.written.revision();
        Arc::make_mut(&mut self.written).revise(|written| {
            let mut changed = false;
            for (at, note) in changes {
                if written.notes[at] == note {
                    continue;
                }
                if let Some(search) = written.search.get_mut() {
                    search.replace(at, &note);
                }
                written.notes.set(at, note);
                changed = true;
            }
            if changed {
                design::memo::Changed::Yes
            } else {
                design::memo::Changed::No
            }
        });
        if self.written.revision() != before {
            self.restart_search();
        }
        true
    }

    /// Bold prose opens a unique name, or leaves the choice to the DM in Lookup
    /// (`card::Destination::bold_name`, which its card shows too).
    pub fn open_words(&mut self, words: &str) {
        let to = self.index.as_ref().map(|index| index.bold_name(words));
        match to {
            Some(to @ card::Destination::Object { .. }) => {
                self.open_destination(&to);
            }
            _ => self.search_for(words),
        }
    }

    /// Where Lookup is drawn now: the one answer that the shell's side panel, the DM screen's
    /// tile and every key that opens Lookup take.
    pub fn place(&self) -> Place {
        match (self.host, self.open) {
            (Host::Tile, _) => Place::Tile,
            (Host::Arranged, _) => Place::Arranged,
            (Host::Free, true) => Place::Panel,
            (Host::Free, false) => Place::Closed,
        }
    }

    /// Whether Lookup is drawn now, in its tile or as the side panel.
    pub fn drawn(&self) -> bool {
        matches!(self.place(), Place::Panel | Place::Tile)
    }

    /// Moving between panel and tile keeps the same version of the notes.
    pub fn set_host(&mut self, host: Host) {
        self.host = host;
    }

    /// Show Lookup: in its tile, which is always shown (also after Arrange), or by opening the
    /// side panel.
    fn show(&mut self) {
        match self.host {
            Host::Free => self.open = true,
            Host::Tile | Host::Arranged => {}
        }
    }

    /// Ctrl+K and the rail both select Lookup's search, including over Trackers.
    pub fn take_keyboard(&mut self) {
        let resume = self.view == View::Interrupted;
        self.leave_trackers();
        self.typed_shown = false;
        self.focus_search = SearchFocus::Selected;
        if resume {
            return;
        }
        if self.current.is_none() || !self.query.is_empty() {
            self.open_results();
        } else {
            self.close_results();
        }
    }

    pub fn toggle(&mut self) {
        if self.open && !self.on_trackers() {
            self.close();
        } else {
            self.open = true;
            self.take_keyboard();
        }
    }

    /// Ctrl+T: show Trackers, and again go back to what Lookup showed. When Lookup was closed,
    /// the second press closes it.
    pub fn toggle_trackers(&mut self) {
        match (self.place(), self.view) {
            (Place::Arranged, _) => return,
            (Place::Panel, View::TrackersFromClosed) => return self.close(),
            (Place::Panel | Place::Tile, View::TrackersOverLookup | View::TrackersFromClosed) => {
                return self.back_from_trackers();
            }
            (Place::Closed, _) => {
                self.open = true;
                self.view = View::TrackersFromClosed;
            }
            (Place::Panel | Place::Tile, View::Lookup | View::Interrupted) => {
                self.view = View::TrackersOverLookup
            }
        }
        self.focus_search = SearchFocus::Keep;
        self.transition(Transition::View);
    }

    /// A view change cancels navigation. Only a campaign change retires campaign data.
    fn transition(&mut self, to: Transition) {
        self.tracker_focus = None;
        match to {
            Transition::View => self.cancel_pending_navigation(),
            Transition::Campaign(campaign) => {
                self.held.campaign_changed(campaign);
                if self.scope.is_some() {
                    // The old index and search worker can still have hits while the next
                    // campaign loads. Retire both along with the session and event snapshot.
                    self.index = None;
                    self.error = None;
                    self.waiting_for = None;
                    self.query.clear();
                    self.trail = Trail::default();
                    self.current = None;
                    self.reading_written = None;
                    self.written = Default::default();
                    self.selected = None;
                    self.highlight = None;
                    self.typed_shown = false;
                    self.create_error = None;
                    self.open_written = None;
                    self.open_in_library = None;
                    self.open_world_repair = None;
                }
                // A copied note in the new campaign can have the same id. Its reader must
                // start without the previous campaign's forms.
                self.reader.keep_log_lines();
            }
        }
    }

    /// The rail's `Due N`: Trackers in view, whatever Lookup showed.
    pub fn show_trackers(&mut self) {
        if !self.on_trackers() {
            self.toggle_trackers();
        }
    }

    pub fn on_trackers(&self) -> bool {
        self.drawn() && self.tracker_view()
    }

    /// Arrange previews the selected view while neither live host is drawn.
    pub fn tracker_view(&self) -> bool {
        matches!(
            self.view,
            View::TrackersFromClosed | View::TrackersOverLookup
        )
    }

    /// The DM opened something in Lookup, so the panel shows it.
    fn leave_trackers(&mut self) {
        self.view = View::Lookup;
    }

    pub fn make_room_for_run(&mut self) {
        self.close();
        if self.place() == Place::Closed {
            self.view = View::Interrupted;
        }
    }

    pub fn close(&mut self) {
        self.cancel_pending_navigation();
        self.focus_search = SearchFocus::Keep;
        self.typed_shown = false;
        if self.place() != Place::Tile {
            self.leave_trackers();
        }
        self.open = false;
    }

    /// Trackers' title line offers Back: an entry or a found note waits under Trackers (for a
    /// view drawn by another UI, the GPUI port).
    pub fn trackers_hold_something(&self) -> bool {
        self.holds_something()
    }

    /// Back from Trackers to what Lookup held.
    pub fn back_from_trackers(&mut self) {
        self.leave_trackers();
        self.focus_search = SearchFocus::Selected;
        self.typed_shown = false;
    }

    /// Recover the card without opening Lookup over the page the DM left.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(active) = self.campaign.as_ref() else {
            return;
        };
        let campaign = active.id;
        if drafts.campaign() != Some(campaign) {
            return;
        }
        self.reader.recover(
            drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            active,
            self.index.as_deref(),
        );
        let (draft, draft_work) = drafts.claim::<GeneratedCard>(
            &self.draft_editor,
            splat_content::recovery::Kind::LOOKUP_NPC,
        );
        if let Some(card) = draft_work
            && card.campaign == campaign
            && !self.held.is_held()
        {
            self.keep_generated(card);
        }
        draft.changes(drafts, self.held.card().is_some(), || self.held.card());
    }

    /// The name of the NPC this panel rolled and has not saved.
    pub fn generated_name(&self) -> Option<&str> {
        self.held.get().map(|npc| npc.name.as_str())
    }

    /// The rail's `Unsaved NPC` for the NPC this panel holds: Lookup opens, leaves Trackers and a
    /// written entry it was reading, and shows the NPC's card, as its own `Show` does. (Package C,
    /// review of PR 323, a named lead exception in D's file; it replaces D's `open_held`.)
    pub fn show_generated(&mut self) {
        if !self.held.is_held() {
            return;
        }
        if !self.drawn() {
            self.show();
        }
        self.leave_trackers();
        self.show_now(Landing::Card);
        self.reading_written = None;
    }

    /// Transfer only when World has an empty slot.
    pub fn take_generated(&mut self) -> Option<crate::npc_generator::OpenCard<GeneratedCard>> {
        self.held.take_card()
    }

    /// Recover the saved draft.
    pub fn keep_generated(&mut self, card: GeneratedCard) {
        self.held.hold(card);
        self.show_now(Landing::Card);
    }

    /// Open one entry from a link somewhere else in the app.
    pub fn open_note_link(&mut self, target: &str, from: Option<&NoteFile>, ctx: &StateContext) {
        let to = card::Destination::from_note(self.index.as_deref(), target, from);
        self.open_destination(&to);
        ctx.request_repaint();
    }

    fn cancel_pending_navigation(&mut self) {
        self.waiting_for = None;
    }

    fn finish_waiting(&mut self) {
        match self.waiting_for.take() {
            Some(WaitingFor::Id(id)) => {
                if let Some(at) = self.index.as_ref().and_then(|index| index.position(id))
                    && self.showing() != Showing::Entry(at)
                {
                    self.show_now(Landing::Entry(at));
                }
            }
            Some(search @ (WaitingFor::Search | WaitingFor::AcceptSearch)) if self.drawn() => {
                self.waiting_for = Some(search);
                self.refresh_matches();
            }
            Some(WaitingFor::Link(link, visit)) if self.drawn() => {
                self.follow_pending(&link, visit);
            }
            _ => {}
        }
    }

    fn follow_pending(&mut self, link: &card::PendingLink, visit: LinkVisit) {
        if let Some(index) = &self.index {
            let to = link.resolve(index);
            if let card::Destination::Nothing { words } = &to {
                // Show suggestions without opening a loose match or moving
                // the keyboard away from the note.
                self.show_query_without_opening(words);
                self.results_open = true;
            } else if self.open_destination(&to)
                && let Some(id) = to.object()
            {
                let _ = visit.0.set((id, self.passage));
            }
        } else {
            self.show();
            self.leave_trackers();
            self.query.clear();
            self.results_open = false;
            self.waiting_for = Some(WaitingFor::Link(link.clone(), visit));
        }
    }

    /// Open where a link goes (`card::Destination`, the value its card shows): its object, the
    /// choice between several, or a Timeline event. Whether it went anywhere.
    pub fn open_destination(&mut self, to: &card::Destination) -> bool {
        match to {
            card::Destination::Pending(link) => self.follow_pending(link, LinkVisit::default()),
            card::Destination::Object { id, path, heading } => {
                let Some(at) = self.index.as_ref().and_then(|index| index.place(*id, path)) else {
                    return false;
                };
                self.reader.show_heading(heading.clone());
                self.open_position(at);
            }
            card::Destination::Several {
                files,
                words,
                heading,
            } => {
                let Some(index) = self.index.clone() else {
                    return false;
                };
                self.show();
                self.leave_trackers();
                self.cancel_pending_navigation();
                self.reader
                    .offer_files(&index, files, words, heading.clone());
            }
            card::Destination::Timeline(id) => self.reader.open_timeline = Some(id.clone()),
            card::Destination::Nothing { .. } => return false,
        }
        true
    }

    pub fn open_position(&mut self, position: usize) {
        self.show();
        self.leave_trackers();
        self.navigate(position);
        self.results_open = false;
        self.query.clear();
    }

    /// Open with this search, for a link to something that does not exist yet.
    pub fn search_for(&mut self, words: &str) {
        self.show();
        self.leave_trackers();
        self.set_query(words);
        self.focus_search = SearchFocus::Selected;
        self.open_results();
    }

    /// Follow a tracker to its rule, even if this rule is already under Trackers.
    pub fn open_tracker_history(&mut self, note: Uuid, key: String) {
        let Some(at) = self.index.as_ref().and_then(|index| index.position(note)) else {
            return;
        };
        self.open_position(at);
        self.trail.leave(Some(Visit {
            shown: Shown::Tracker(note, key.clone()),
            selected: None,
            passage: 0,
            target: None,
        }));
        self.tracker_focus = Some((note, key));
    }

    pub fn take_tracker_focus(&mut self) -> Option<(Uuid, String)> {
        self.tracker_focus.take()
    }

    pub fn open_id(&mut self, id: Uuid) {
        self.show();
        self.leave_trackers();
        self.results_open = false;
        // The field must not name something other than the entry on screen.
        self.query.clear();
        match self.index.as_ref().and_then(|index| index.position(id)) {
            Some(position) => self.navigate(position),
            None => self.waiting_for = Some(WaitingFor::Id(id)),
        }
    }

    /// Read an editor result directly, without repeating the editor's result list.
    pub fn open_creature_result(&mut self, id: Uuid) {
        self.open_id(id);
        if let Some(item) = self
            .index
            .as_ref()
            .and_then(|index| index.position(id).map(|at| &index.items[at]))
        {
            let name = item.entry.name.clone();
            self.show_query_without_opening(&name);
            self.results_open = false;
        }
    }

    fn navigate(&mut self, position: usize) {
        let target = self.reader.requested_passage().cloned();
        let jump = target.is_some();
        if jump && self.showing() == Showing::Entry(position) {
            self.trail.leave(self.visit());
        }
        self.show_now(Landing::Entry(position));
        self.target = target;
        if jump {
            self.jump_passage();
        }
    }

    fn jump_passage(&mut self) {
        if let Some(id) = self.current_id() {
            let campaign = self
                .index
                .as_ref()
                .and_then(|i| i.campaign.as_ref())
                .map(|c| c.id);
            self.passage = self.visits.jump(campaign, id, std::convert::identity);
            self.check_passage();
        }
    }

    pub fn passage(&self) -> u64 {
        self.passage
    }

    /// A block link can travel to World but cannot name a pinned section.
    fn section_heading(&self) -> Option<&str> {
        let item = self.index.as_ref()?.items.get(self.current?)?;
        let words = match self.target.as_ref()? {
            world::Passage::Heading(words) => words,
            world::Passage::Section { index, words }
                if item.outline().headings.get(*index) == Some(words) =>
            {
                words
            }
            _ => return None,
        };
        (!words.starts_with('^') && item.unique_heading(words)).then_some(words)
    }

    /// Resolve a link's spelling once per jump or revision. A removed section
    /// leaves the file readable but cannot be handed on.
    fn check_passage(&mut self) {
        use crate::note_draft::headings::LinkHeading;
        let Some(heading) = self
            .target
            .as_ref()
            .and_then(world::Passage::heading)
            .filter(|words| !words.starts_with('^'))
        else {
            return;
        };
        let Some((index, mut file)) = self.index.as_ref().zip(self.current_file()) else {
            self.target = None;
            return;
        };
        file.heading = Some(heading.to_owned());
        if index.at_entry_file(&file).is_ok() {
            return;
        }
        let key = LinkHeading::of_link(heading);
        self.target = self.current.and_then(|at| {
            let item = index.items.get(at)?;
            if !item.in_world() {
                return None;
            }
            let words = world::headings(&item.entry.body)
                .into_iter()
                .find(|words| LinkHeading::heading(words) == key)?;
            file.heading = Some(words.clone());
            index
                .at_entry_file(&file)
                .ok()
                .map(|_| world::Passage::Heading(words))
        });
    }

    /// Unlike a file identity for history, a transfer carries the selected section.
    pub fn reading_file(&self) -> Option<EntryFile> {
        let mut file = self.current_file()?;
        file.heading = self.section_heading().map(str::to_owned);
        Some(file)
    }

    /// Jumping to a section can move the whole note’s actions out of view.
    pub fn reading_section(&self) -> Option<EntryFile> {
        self.section_heading()?;
        let file = self.reading_file()?;
        (matches!(self.showing(), Showing::Entry(_)) && file.folder == Folder::Campaign)
            .then_some(file)
    }

    /// Keep the chosen passage after the one-shot request landed in Lookup.
    pub fn passage_for(&self, id: Uuid) -> Option<world::Passage> {
        self.target
            .clone()
            .filter(|_| self.current_id() == Some(id))
    }

    fn follow(&mut self, nav: Nav) {
        match nav {
            Nav::Item(position) => {
                self.navigate(position);
                self.results_open = false;
                // The field must not name something other than the entry on screen.
                self.query.clear();
            }
            Nav::Missing(words) => self.search_for(&words),
            Nav::Return { changed, show } => {
                let destination = self
                    .index
                    .as_ref()
                    .and_then(|index| index.position(show))
                    .map_or(changed, |_| show);
                let changed = self
                    .index
                    .as_ref()
                    .map_or(Changed::Everything, |index| index.changed_note(changed));
                self.files_written(changed);
                self.waiting_for = Some(WaitingFor::Id(destination));
            }
            Nav::Renamed(id) => {
                let changes = self.reader.take_written_files();
                self.files_written(changes);
                self.waiting_for = Some(WaitingFor::Id(id));
            }
            Nav::Reload(id) => {
                let changed = self
                    .index
                    .as_ref()
                    .map_or(Changed::Everything, |index| index.changed_note(id));
                self.files_written(changed);
                self.waiting_for = Some(WaitingFor::Id(id));
            }
        }
    }

    /// Entries follow their files, sessions and events their ids, and a card its held NPC.
    /// A missing destination drops out of history.
    fn landing_of(&self, place: &Shown) -> Option<Landing> {
        match place {
            // Trackers is an overlay, never an entry in the reader or in Recent.
            Shown::Tracker(..) => None,
            Shown::Entry(file) => file.position_in(self.index.as_ref()?).map(Landing::Entry),
            Shown::Written(place) => self.written.at.get(place).copied().map(Landing::Written),
            Shown::Card => self.held.is_held().then_some(Landing::Card),
        }
    }

    /// The entries and found notes this window opened last, newest first, read from Back's
    /// trail (the one record of what Lookup showed): each place once, none that is on screen or
    /// gone, at most `RECENT_SHOWN`. Rows of one title (a copy in two packages) each say what
    /// tells them apart: the entry's type and source, the note's session or date. An empty
    /// search lists them.
    pub fn recent(&self) -> Vec<RecentRow> {
        let here = self.shown();
        let mut found: Vec<RecentRow> = Vec::new();
        for visit in self.trail.ahead(Step::Back).take(RECENT_LOOKS) {
            let place = &visit.shown;
            if found.len() == RECENT_SHOWN {
                break;
            }
            if Some(place) == here.as_ref() || found.iter().any(|row| row.recent.0 == *place) {
                continue;
            }
            let words = match self.landing_of(place) {
                Some(Landing::Entry(at)) => self.index.as_ref().map(|index| {
                    (
                        index.name_of(&index.items[at]).to_owned(),
                        index.result_detail(at),
                    )
                }),
                Some(Landing::Written(at)) => self
                    .written
                    .get(at)
                    .map(|note| (note.title.clone(), note.detail.clone())),
                Some(Landing::Card) | None => None,
            };
            if let Some((title, detail)) = words {
                found.push(RecentRow {
                    recent: Recent(place.clone()),
                    title,
                    detail,
                    shared: false,
                });
            }
        }
        for at in 0..found.len() {
            found[at].shared = found
                .iter()
                .enumerate()
                .any(|(other, row)| other != at && row.title == found[at].title);
        }
        found
    }

    /// A press on a recent entry: it opens, and what was on screen goes on Back's trail. From an
    /// empty reader, the entry Back would open is that step itself, so Back goes on to the one
    /// before it.
    pub fn open_recent(&mut self, recent: &Recent) {
        if self.shown().is_none()
            && self.trail.peek(Step::Back).map(|visit| &visit.shown) == Some(&recent.0)
        {
            self.step(Step::Back);
            // Unlike Back, a click in Recent leaves its search field empty.
            self.query.clear();
            self.selected = None;
            self.results_open = false;
            return;
        }
        if let Some(landing) = self.landing_of(&recent.0) {
            self.show_now(landing);
            self.results_open = false;
        }
    }

    fn history_owner(&self) -> HistoryOwner {
        if self.on_trackers() {
            HistoryOwner::Trackers
        } else if self.showing() == Showing::Choice {
            HistoryOwner::Choice
        } else {
            HistoryOwner::Reader
        }
    }

    /// Only the reader can hand Back to the tab from which its link was opened.
    pub fn can_return_to_tab(&self) -> bool {
        self.history_owner() == HistoryOwner::Reader
    }

    pub fn can_step(&self, step: Step) -> bool {
        match self.history_owner() {
            HistoryOwner::Trackers => step == Step::Back && self.holds_something(),
            HistoryOwner::Choice => step == Step::Back,
            HistoryOwner::Reader => self.trail.peek(step).is_some(),
        }
    }

    /// With nothing that way, nothing changes, so a stray press keeps a written note open.
    fn step(&mut self, step: Step) {
        if !self.can_step(step) {
            return;
        }
        match self.history_owner() {
            HistoryOwner::Trackers => return self.back_from_trackers(),
            HistoryOwner::Choice => return self.reader.drop_choice(),
            HistoryOwner::Reader => {}
        }
        match self.trail.peek(step).map(|visit| &visit.shown) {
            // The rule stays under Trackers, as on Ctrl+T. Consume just the
            // overlay step, so Forward never lists the same rule twice.
            Some(Shown::Tracker(note, key)) => {
                self.tracker_focus = Some((*note, key.clone()));
                let _ = self.trail.go(step, None, |_| Some(()));
                self.cancel_pending_navigation();
                self.view = View::TrackersOverLookup;
                return;
            }
            None => return,
            _ => {}
        }
        // What is on screen takes the step's place, so the other way returns to it.
        let here = self.visit();
        let mut trail = std::mem::take(&mut self.trail);
        let landed = trail.go(step, here, |visit| self.landing_of(&visit.shown));
        self.trail = trail;
        if let Some((visit, landing)) = landed {
            self.typed_shown = false;
            self.land(landing);
            self.passage = visit.passage;
            if matches!(self.showing(), Showing::Entry(_))
                && let Some(id) = self.current_id()
            {
                let campaign = self
                    .index
                    .as_ref()
                    .and_then(|i| i.campaign.as_ref())
                    .map(|c| c.id);
                self.visits.restore(campaign, id, self.passage);
            }
            self.target = visit.target;
            self.check_passage();
            self.selected = visit.selected;
            self.results_open = self.selected.as_ref().is_some_and(|row| row.open);
            let query = self
                .selected
                .as_ref()
                .map_or_else(String::new, |row| row.query.clone());
            self.show_query_without_opening(&query);
        }
    }

    fn visit(&self) -> Option<Visit> {
        Some(Visit {
            shown: self.shown()?,
            selected: self.selected.clone(),
            passage: self.passage,
            target: self.target.clone(),
        })
    }

    /// What is on screen, by a lasting identity, for Back's trail.
    fn shown(&self) -> Option<Shown> {
        match self.showing() {
            Showing::Generated => Some(Shown::Card),
            Showing::Written(at) => self
                .written
                .get(at)
                .map(|note| Shown::Written(note.place.clone())),
            Showing::Entry(_) => self.current_file().map(Shown::Entry),
            Showing::Choice | Showing::Nothing => None,
        }
    }

    /// Show `landing` in the reader, with no step on the trail.
    fn land(&mut self, landing: Landing) {
        self.passage = 0;
        self.target = None;
        self.selected = None;
        self.highlight = None;
        self.reader.drop_choice();
        match landing {
            Landing::Entry(position) => {
                if let Some(index) = &self.index
                    && let Some(item) = index.items.get(position)
                {
                    self.passage = self
                        .visits
                        .resume(index.campaign.as_ref().map(|c| c.id), item.entry.id);
                }
                self.current = Some(position);
                self.reading_written = None;
                self.generated_shown = false;
                self.transition(Transition::View);
            }
            Landing::Written(at) => {
                self.reading_written = Some(at);
                self.generated_shown = false;
                self.transition(Transition::View);
            }
            Landing::Card => {
                self.cancel_pending_navigation();
                self.generated_shown = true;
            }
        }
    }

    /// The best match of the words being typed. The first one leaves what was on screen on
    /// Back's trail; the next keys only change the match, so one search is one step.
    /// The grouping starts only once a match has replaced what was on screen, so the trail
    /// holds the place the search started from (a first match that is already on screen
    /// records nothing and starts nothing).
    fn show_typed(&mut self, landing: Landing) {
        if self.typed_shown {
            self.land(landing);
        } else {
            self.typed_shown = self.show_now(landing);
        }
    }

    /// Show `landing` and leave what was on screen on Back's trail, unless it is the same.
    /// Whether it was not the same.
    fn show_now(&mut self, landing: Landing) -> bool {
        self.typed_shown = false;
        let here = self.shown();
        let next = match &landing {
            Landing::Entry(position) => self
                .index
                .as_ref()
                .and_then(|index| index.entry_file(*position))
                .map(Shown::Entry),
            Landing::Written(at) => self
                .written
                .get(*at)
                .map(|note| Shown::Written(note.place.clone())),
            Landing::Card => Some(Shown::Card),
        };
        let changed = here != next;
        if changed {
            self.trail.leave(here.map(|shown| Visit {
                shown,
                selected: self.selected.clone(),
                passage: self.passage,
                target: self.target.clone(),
            }));
        }
        self.land(landing);
        changed
    }

    /// What the reader shows: the one answer for the body and for the title line's open
    /// button, so the button never acts on an entry that is not on screen (FL4).
    pub fn showing(&self) -> Showing {
        // A link's choice is the newest thing asked for: every landing ends it (`land`).
        if !self.reader.link_choices().is_empty() {
            Showing::Choice
        } else if self.held.is_held() && self.generated_shown {
            Showing::Generated
        } else if let Some(at) = self.reading_written {
            Showing::Written(at)
        } else if let Some(at) = self.current {
            Showing::Entry(at)
        } else {
            Showing::Nothing
        }
    }

    /// The entry that the title line's open button opens: the entry on screen, when it has a
    /// page to open on. Every World note opens on World, plain notes too (FD4). A found note or
    /// a session note has no such page; it has its own card action.
    fn open_target<'a>(&self, index: &'a ContentIndex) -> Option<&'a Item> {
        let Showing::Entry(at) = self.showing() else {
            return None;
        };
        index
            .items
            .get(at)
            .map(|item| &**item)
            .filter(|item| !item.is_note() || item.is_world_note())
    }

    /// The open action's words for the entry on show: where a press takes it.
    pub fn open_action_label(&self) -> Option<&'static str> {
        if let Showing::Written(at) = self.showing() {
            return Some(match self.written.get(at)?.place {
                WrittenIn::Session(_) => "Open this session",
                WrittenIn::Event(_) => "Open on the timeline",
            });
        }
        let index = self.index.as_ref()?;
        let current = self.open_target(index)?;
        Some(
            if current.entry.kind == "world" || current.is_world_note() {
                "Open in World"
            } else {
                "Open in Library"
            },
        )
    }

    /// Why the open action is locked, from the one fact that locks it: an unsaved Library draft.
    /// The lock, its hover and accessible text, and the painted line take these words.
    pub fn open_reason(&self) -> Option<String> {
        (self.library_draft && self.open_action_label() == Some("Open in Library"))
            .then(|| "To open this in Library, save or discard the Library draft first.".to_owned())
    }

    /// An entry or a found note, which Trackers keeps while it is in view.
    fn holds_something(&self) -> bool {
        self.showing() != Showing::Nothing || !self.query.is_empty()
    }
}

/// A generated NPC with the table facts its card shows.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GeneratedCard {
    /// The campaign whose tables rolled it, and where it will be saved.
    pub campaign: Uuid,
    #[serde(default)]
    pub place: Option<Arc<world::SuggestedPlace>>,
    pub npc: crate::npc_generator::Generated,
    pub problems: Vec<crate::npc_generator::TableProblem>,
    pub sources: Vec<String>,
}

/// The name a New action gives the words the DM typed. It keeps every letter as typed, with
/// one space between words. Only when the DM typed no capital at all does the first letter
/// become one: `toll at the old mill` gives `Toll at the old mill`, and `McTavish` and
/// `d’Arcy` stay as they are. The action's label, the note's file name and its saved name
/// all come from this one name.
fn typed_name(typed: &str) -> String {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().any(char::is_uppercase) {
        return name;
    }
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The World page's words for using the campaign's own names. The marker itself is copied, not
/// shown, because the DM types it in another program.
pub const OWN_NAMES_HELP: &str = "To use your own, add a table of names to a note. Paste the marker on the line above the table. Change 1d6 to the number of names.";
/// The exact line that marks a table of names, for `Copy the marker`.
pub(crate) const NAMES_MARKER: &str = "<!-- splat:rolls key=npc-name dice=1d6 -->";
pub const COPY_MARKER: &str = "Copy the marker";
pub const BUILT_IN_NAMES: &str = "Built-in names.";
pub const USE_OWN_NAMES: &str = "Use your own names";

impl splat_campaign::trackers::RuleSource for ContentIndex {
    fn manifest(&self, campaign: &Campaign) -> Result<String, String> {
        crate::content_workspace::CampaignDocument::load(campaign).map(|document| document.path)
    }

    fn note(&self, id: Uuid) -> Option<(&splat_content::content::Entry, bool)> {
        let item = self.items.iter().find(|item| item.entry.id == id)?;
        Some((&item.entry, item.is_campaign_note()))
    }

    fn loot_sources(&self) -> Arc<splat_campaign::loot::Sources> {
        ContentIndex::loot_sources(self)
    }

    fn generation(&self) -> u64 {
        ContentIndex::generation(self)
    }
}

#[path = "lookup/card.rs"]
pub mod card;
/// What Lookup moves to (`Lookup::transition`): another view, or another campaign.
enum Transition {
    View,
    Campaign(Option<Uuid>),
}

#[path = "lookup/embed.rs"]
pub mod embed;
#[path = "lookup/held.rs"]
mod held;
pub use held::{HeldEnd, HeldNpc};

/// What World's value pickers offer (`ContentIndex::world_lists`): the campaign's World notes
/// in index order (Part of), the same with locations first (Place), and the creatures (Stat
/// block). Each row's key is its note's id; two of one name show their file, or a creature's
/// owner.
#[derive(Clone, Default)]
pub struct WorldLists {
    filter: filtered::Options,
    type_folders: world::TypeFolders,
    pub custom_types: ChoiceList<world::WorldType>,
    /// Template file names, read with the index so previews never read the disk on a frame.
    pub(crate) templates: imbl::OrdMap<String, String>,
    pub notes: Arc<ChoiceList<Uuid>>,
    pub members: Arc<ChoiceList<Uuid>>,
    pub places: Arc<ChoiceList<Uuid>>,
    pub parents: Arc<ChoiceList<Uuid>>,
    pub creatures: Arc<ChoiceList<Uuid>>,
}

impl WorldLists {
    /// The lists of `index`, made from `before` (the last load's): a list whose keys are the
    /// same sets only its changed rows (`ChoiceList::follow`), and only a list whose notes came,
    /// went or moved is made anew.
    fn follow(before: Option<&Self>, index: &ContentIndex) -> Self {
        let row = |at: usize| {
            let entry = &index.items[at].entry;
            (entry.id, entry.name.clone(), Some(entry.path.clone()))
        };
        let notes: Vec<usize> = index
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_private() && item.entry.kind == "world")
            .map(|(at, _)| at)
            .collect();
        let location =
            |at: &usize| world::world_type(&index.items[*at].entry) == world::WorldType::LOCATION;
        let places: Vec<usize> = notes
            .iter()
            .filter(|at| location(at))
            .chain(notes.iter().filter(|at| !location(at)))
            .copied()
            .collect();
        let creatures = index.creatures.iter().map(|&at| {
            let item = &index.items[at];
            (
                item.entry.id,
                item.entry.name.clone(),
                Some(item.owner.clone()),
            )
        });
        let kept = |before: Option<&Arc<ChoiceList<Uuid>>>, rows: Vec<_>| match before {
            Some(before) => Arc::new(ChoiceList::follow(before, rows)),
            None => Arc::new(ChoiceList::new(rows)),
        };
        let type_folders = world::type_folders(notes.iter().map(|&at| {
            let entry = &index.items[at].entry;
            (entry.path.as_str(), world::world_type(entry))
        }));
        let custom = type_folders
            .kinds()
            .filter(|kind| !kind.is_none() && kind.definition().is_none())
            .map(|kind| (kind.clone(), kind.as_str().to_owned(), None));
        let mut templates = imbl::OrdMap::new();
        if let Some(campaign) = &index.campaign {
            let folder = index
                .timeline_folder
                .clone()
                .unwrap_or_else(|| campaign.path.join(crate::session_notes::DEFAULT_FOLDER));
            for template in crate::note_template::stored(&folder) {
                if let Some(file) = template.path.file_name() {
                    templates
                        .entry(template.name.to_ascii_lowercase())
                        .or_insert_with(|| file.to_string_lossy().into_owned());
                }
            }
        }
        Self {
            templates,
            filter: filtered::Options::follow(before.map(|b| &b.filter), index, &places),
            custom_types: match before {
                Some(before) => ChoiceList::follow(&before.custom_types, custom.collect()),
                None => ChoiceList::new(custom),
            },
            type_folders,
            notes: kept(
                before.map(|b| &b.notes),
                notes.iter().map(|&at| row(at)).collect(),
            ),
            members: kept(
                before.map(|b| &b.members),
                notes
                    .iter()
                    .copied()
                    .filter(|&at| {
                        world::world_type(&index.items[at].entry) == world::WorldType::NPC
                    })
                    .map(row)
                    .collect(),
            ),
            parents: kept(
                before.map(|b| &b.parents),
                notes
                    .iter()
                    .copied()
                    .filter(|&at| world::SuggestedPlace::eligible(index, at))
                    .map(row)
                    .collect(),
            ),
            places: kept(
                before.map(|b| &b.places),
                places.iter().map(|&at| row(at)).collect(),
            ),
            creatures: kept(before.map(|b| &b.creatures), creatures.collect()),
        }
    }
}
#[path = "lookup/panel_view.rs"]
pub mod panel_view;

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn repaired_note_has_a_distinct_name_link_and_no_false_mention() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Test", temp.path());
        let before = splat::content::formats::patch_model(
            &crate::library::note_text("Rook", "world", None),
            &[(
                "splat_world",
                Some(serde_yaml_ng::from_str("{type: npc}").unwrap()),
            )],
        )
        .unwrap();
        let original = Entry::parse("Rook.md", &before).unwrap();
        let id = Uuid::new_v4();
        let after =
            crate::content_workspace::new_note_identity(&before, "Rook copy.md", id).unwrap();
        std::fs::write(temp.path().join("Rook.md"), before).unwrap();
        std::fs::write(temp.path().join("Rook copy.md"), after).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(index.items[index.by_id[&id]].entry.name, "Rook copy");
        assert!(index.mentions_of(id).is_empty());
        assert!(
            matches!(index.resolve_link("Rook", None), Go::Item(at, _) if index.items[at].entry.id == original.id)
        );
    }

    #[test]
    fn package_files_are_checked_without_an_active_campaign() {
        use std::fs;
        let folder = tempfile::tempdir().unwrap();
        let modules = vec![Module {
            id: Uuid::new_v4(),
            name: "Watch".into(),
            path: folder.path().to_owned(),
        }];
        let path = folder.path().join("Wolf.md");
        fs::write(&path, "# Wolf\n").unwrap();
        let before = walk_stamps(&modules, None);
        fs::write(&path, "# Wolf\n\nA changed creature.\n").unwrap();
        let edited = walk_stamps(&modules, None);
        assert_ne!(before, edited);
        // A file that moved between a load's first and last stamp keeps no stamp: the next
        // check follows it although it holds the same bytes as at the load's end. One that did
        // not move is not followed.
        let seen = FilesSeen::around(before.clone(), &edited);
        assert_eq!(seen.changed(&edited), vec![path.clone()]);
        assert_eq!(
            FilesSeen::around(edited.clone(), &edited).changed(&edited),
            Vec::<std::path::PathBuf>::new()
        );
        fs::remove_file(path).unwrap();
        assert_ne!(edited, walk_stamps(&modules, None));
    }

    #[test]
    fn a_package_named_campaign_is_not_the_dms_own_entry() {
        let mut item = ContentIndex::load(&[], None).unwrap().items.remove(0);
        let item = Arc::get_mut(&mut item).expect("the only copy");
        item.owner = "Campaign Companion".into();
        item.private = false;
        item.from_sheet = false;
        assert_eq!(item.origin(), Origin::Book, "a package ranks with the book");
        item.owner = "Campaign · Emberfall".into();
        item.private = true;
        assert_eq!(item.origin(), Origin::Own, "the DM's own entry ranks first");
        item.from_sheet = true;
        assert_eq!(item.origin(), Origin::Sheet, "a sheet's copy ranks last");
    }

    fn browsed_lookup() -> Lookup {
        let mut lookup = Lookup {
            open: true,
            index: Some(Arc::new(ContentIndex::load(&[], None).unwrap())),
            ..Default::default()
        };
        lookup.navigate(0);
        lookup.navigate(1);
        lookup
    }

    #[test]
    fn forward_returns_to_what_back_left_until_another_entry() {
        let mut lookup = browsed_lookup();
        lookup.step(Step::Back);
        assert_eq!(lookup.current, Some(0));
        lookup.step(Step::Forward);
        assert_eq!(lookup.current, Some(1));
        lookup.step(Step::Back);
        lookup.navigate(2);
        assert!(
            lookup.trail.peek(Step::Forward).is_none(),
            "a new entry starts a new trail"
        );
        lookup.reading_written = Some(0);
        lookup.step(Step::Forward);
        assert_eq!(
            lookup.reading_written,
            Some(0),
            "nothing ahead keeps the note open"
        );

        // Round 29 (FL4, the lead's packet): Back's trail holds what was ON SCREEN: an entry, a
        // found note or the held NPC's card, each by a lasting identity. Open A, then B, then a
        // found note: Back returns to B, and Forward to the note.
        let notes = || {
            vec![
                Written {
                    title: "Tonight".into(),
                    detail: "Session".into(),
                    text: "The missing captain".into(),
                    place: WrittenIn::Session(Uuid::from_u128(1)),
                },
                Written {
                    title: "Ferry".into(),
                    detail: "Event".into(),
                    text: "The ferry burns".into(),
                    place: WrittenIn::Event("ferry".into()),
                },
            ]
        };
        // A found note is named by where it lives, never by its place among the results: the
        // notes are read again in another order below.
        let tonight = WrittenIn::Session(Uuid::from_u128(1));
        let note_on_screen = |lookup: &Lookup| match lookup.showing() {
            Showing::Written(at) => Some(lookup.written[at].place.clone()),
            _ => None,
        };
        lookup.set_written(notes());
        lookup.navigate(3);
        lookup.navigate(4);
        lookup.show_now(Landing::Written(0));
        lookup.step(Step::Back);
        assert_eq!(
            (lookup.showing(), lookup.current),
            (Showing::Entry(4), Some(4)),
            "Back from the found note returns to B, the entry on screen before it"
        );
        lookup.step(Step::Forward);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "Forward returns to the found note"
        );
        // A changed title and order still leave the same session on the trail.
        let mut reordered = notes();
        reordered[0].title = "Last night".into();
        reordered.reverse();
        lookup.navigate(4);
        lookup.set_written(reordered);
        lookup.step(Step::Back);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "the same note, by identity"
        );
        // Lookup moves between its tile and the side panel and reads the notes again: the note
        // on screen stays on screen, by where it lives (C4 of the step-3 review).
        lookup.set_written(notes());
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "the note read stays open when the notes are read again"
        );

        // Row 17 of the session-cycle design: the held NPC's card is a place on the trail too.
        let tally = || GeneratedCard {
            campaign: Uuid::nil(),
            place: None,
            npc: crate::npc_generator::Generated {
                name: "Tally".into(),
                attributes: Default::default(),
            },
            sources: Vec::new(),
            problems: Vec::new(),
        };
        lookup.held.hold(tally());
        lookup.show_now(Landing::Card);
        assert_eq!(lookup.showing(), Showing::Generated);
        lookup.step(Step::Back);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "Back from the card returns to the found note"
        );
        lookup.step(Step::Forward);
        assert_eq!(
            lookup.showing(),
            Showing::Generated,
            "Forward returns to the card"
        );
        // An entry that opens takes the card's place under the NPC's row; the NPC stays held,
        // and Back returns to its card.
        lookup.open_position(5);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        assert!(lookup.held.is_held());
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Generated);
        lookup
            .reader
            .choose_link(lookup.index.as_ref().unwrap(), vec![0, 1], "Twin", None);
        assert!(!lookup.generated_on_screen());
        assert!(!lookup.can_step(Step::Forward));
        assert!(!lookup.can_return_to_tab());
        lookup.step(Step::Back);
        assert!(lookup.generated_on_screen());
        lookup.step(Step::Forward);
        // The entry on screen, chosen again, is no new step.
        let index = lookup.index.clone().unwrap();
        lookup.preview_result(&index, Hit::Entry(5), None);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        assert_eq!(
            lookup.trail.peek(Step::Back).map(|visit| &visit.shown),
            Some(&Shown::Card)
        );
        // A card no longer held cannot be shown: Back drops it and stays.
        lookup.held.end(HeldEnd::Discarded);
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        lookup.held.hold(tally());

        // Only a change of the notes replaces the snapshot.
        lookup.reading_written = Some(0);
        let revision = lookup.written_revision();
        lookup.toggle();
        lookup.toggle();
        assert_eq!(lookup.written_revision(), revision);
        assert_eq!(lookup.showing(), Showing::Written(0));
        lookup.set_written(Vec::new());
        assert_eq!((lookup.current, lookup.reading_written), (Some(5), None));
        assert!(lookup.trail.peek(Step::Back).is_some() && lookup.held.is_held());
        // Ctrl+T and Ctrl+T again, with Lookup open, give back the found note. The shell passes
        // the notes in when Lookup asks for them, in the same frame.
        lookup.set_written(notes());
        lookup.reading_written = Some(0);
        lookup.toggle_trackers();
        lookup.toggle_trackers();
        assert_eq!((lookup.current, lookup.reading_written), (Some(5), Some(0)));
        // Round 29 FL4: the title line's open button takes the entry on screen. Under the found
        // note, `current` is still an earlier entry; the button must not open it.
        assert_eq!(lookup.showing(), Showing::Written(0));
        assert!(
            lookup.open_target(&index).is_none(),
            "a found note on screen offers no open button for the entry under it"
        );
        lookup.reading_written = None;
        assert_eq!(
            lookup.open_target(&index).map(|item| item.entry.id),
            Some(index.items[5].entry.id),
            "the entry on screen opens"
        );
        lookup.generated_shown = true;
        assert!(
            lookup.open_target(&index).is_none(),
            "the held NPC's card on screen offers no open button for the entry under it"
        );

        // Review of 1f560778: the typed best match goes through the trail too. Open A, then B,
        // then TYPE words whose best match is a found note: Back returns to B, Forward to the
        // note. The words go into the search field as the panel gives them (`set_query`).
        lookup.held.end(HeldEnd::Discarded);
        lookup.set_written(vec![Written {
            title: "Qorvax Landing".into(),
            detail: "Session".into(),
            text: "The pier at Qorvax".into(),
            place: WrittenIn::Session(Uuid::from_u128(9)),
        }]);
        lookup.navigate(6);
        lookup.navigate(7);
        for typed in ["qorvax", "qorvax landing"] {
            lookup.set_query(typed);
        }
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "typing opened the note"
        );
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Entry(7),
            "Back from the typed match returns to B, once for the whole search"
        );
        lookup.step(Step::Forward);
        assert_eq!(lookup.showing(), Showing::Written(0));

        // Review of 8560c943: the first match is the entry already on screen. Open A, then the
        // World note B `Qorvax`; type `qorvax` (B stays), then ` landing`: the found note
        // `Qorvax Landing` opens, and Back returns to B, not A.
        let b_id = Uuid::from_u128(77);
        let (_dir, campaign) =
            campaign_with(&[("NPCs/Qorvax.md", &entry_note(b_id, "Qorvax", "  type: npc"))]);
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let b = index.position(b_id).unwrap();
        let a = (0..index.items.len()).find(|&at| at != b).unwrap();
        lookup.index = Some(index);
        lookup.query.clear();
        lookup.navigate(a);
        lookup.navigate(b);
        lookup.library_draft = true;
        assert_eq!(lookup.open_action_label(), Some("Open in World"));
        assert_eq!(lookup.open_reason(), None);
        lookup.library_draft = false;
        lookup.set_query("qorvax");
        assert_eq!(
            lookup.showing(),
            Showing::Entry(b),
            "B is the best match of `qorvax` and stays on screen"
        );
        lookup.set_query("qorvax landing");
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "the found note opened"
        );
        // #979: the found note's title and the entry's name, in another case, are no new name;
        // a name nothing has is one.
        let campaign_was = lookup.campaign.replace(campaign.clone());
        assert_eq!(lookup.new_name(), None, "the found note has the name");
        lookup.set_query("Qorvax");
        assert_eq!(lookup.new_name(), None, "the entry has the name");
        lookup.set_query("Qorvax Pier");
        assert_eq!(lookup.new_name().as_deref(), Some("Qorvax Pier"));
        lookup.set_query("qorvax landing");
        lookup.campaign = campaign_was;
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Entry(b),
            "Back returns to B, not A"
        );
        lookup.step(Step::Forward);
        assert_eq!(lookup.showing(), Showing::Written(0));

        // Review of 604dd023: keyboard deletion that empties the query ends the typing group,
        // as Clear does. C stays on screen; a new search that opens D records C.
        lookup.set_written(vec![
            Written {
                title: "Qorvax Landing".into(),
                detail: "Session".into(),
                text: "The pier at Qorvax".into(),
                place: WrittenIn::Session(Uuid::from_u128(9)),
            },
            Written {
                title: "Veldrin Tower".into(),
                detail: "Session".into(),
                text: "The tower at Veldrin".into(),
                place: WrittenIn::Session(Uuid::from_u128(10)),
            },
        ]);
        lookup.query.clear();
        lookup.navigate(a);
        lookup.navigate(b);
        for typed in ["qorvax", "qorvax landing"] {
            lookup.set_query(typed);
        }
        assert_eq!(lookup.showing(), Showing::Written(0), "C opened");
        // Select all and Backspace: the field's words become empty.
        lookup.set_query("");
        assert_eq!(lookup.showing(), Showing::Written(0), "C stays");
        lookup.set_query("veldrin tower");
        assert_eq!(lookup.showing(), Showing::Written(1), "D opened");
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "Back returns to C, where the new search started"
        );
        // Returning to D restores its search. Ctrl+K exposes the list, so Back
        // from a link must restore that open list as well as its selected row.
        lookup.step(Step::Forward);
        assert_eq!(lookup.query(), "veldrin tower");
        lookup.refresh_matches();
        assert_eq!(lookup.highlighted(), Some(0));
        assert!(!lookup.results_shown());
        lookup.take_keyboard();
        assert!(lookup.results_shown());
        lookup.open_position(a);
        lookup.step(Step::Back);
        lookup.refresh_matches();
        assert_eq!(lookup.query(), "veldrin tower");
        assert!(lookup.results_shown());
        assert!(lookup.result_row(0).unwrap().selected);
        assert_eq!(lookup.showing(), Showing::Written(1));
        lookup.take_keyboard();
        let previous = lookup.results();
        lookup.set_query("fire");
        assert!(lookup.result_count() > 2);
        assert!(
            !previous.open(&mut lookup, 0),
            "an old click cannot open a new row"
        );
        let results = lookup.results();
        results.preview(&mut lookup, 1);
        results.preview(&mut lookup, 2);
        let chosen = lookup.showing();
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Written(1));
        assert_eq!(lookup.query(), "veldrin tower");
        lookup.step(Step::Forward);
        lookup.refresh_matches();
        assert_eq!(lookup.showing(), chosen);
        assert_eq!(lookup.highlighted(), Some(2));
    }

    #[test]
    fn opening_an_entry_from_elsewhere_clears_the_old_search() {
        let mut lookup = Lookup::default();
        lookup.set_query("captain varra");
        lookup.open_id(Uuid::new_v4());
        assert!(lookup.query.is_empty());
    }

    #[test]
    fn bold_words_open_a_unique_note_and_search_missing_or_ambiguous_names() {
        let (_dir, campaign) = campaign_with(&[
            ("NPCs/Docket.md", "The clerk.\n\n## Ledger\n\nHis book.\n"),
            ("A/Twin.md", "One.\n"),
            ("B/Twin.md", "Two.\n"),
            ("Places/Room.md", "A room.\n\n## 3\n\nThe third.\n"),
            ("Places/Room #3.md", "The third room.\n"),
        ]);
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let op = filters::Op::Mentions;
        assert_eq!(
            index.filter_target(op, "Twin"),
            None,
            "the title alone does not choose between twins"
        );
        let found = index.filter_options(op).find("twin", &[]);
        let choices = op.rows(&index, &found, 0..found.len(), "twin");
        let mut paths = choices
            .iter()
            .map(|choice| {
                let resolved = index
                    .filter_target(op, &choice.value)
                    .map(|at| index.items[at].entry.path.as_str());
                (choice.value.as_str(), choice.detail.as_deref(), resolved)
            })
            .collect::<Vec<_>>();
        paths.sort_unstable();
        assert_eq!(
            paths,
            ["A/Twin.md", "B/Twin.md"].map(|path| (path, Some(path), Some(path))),
            "each choice shows and resolves the exact path it inserts"
        );
        let mut lookup = Lookup {
            index: Some(index.clone()),
            ..Default::default()
        };
        // A bold name is its whole words: **Room #3** is the note `Room #3`, not `Room` at a
        // heading.
        lookup.open_words("Room #3");
        assert_eq!(
            lookup.current,
            index.position(world::note_id("Places/Room #3.md")),
            "a bold name with a # opens the note of that whole name"
        );
        // #1172: a plan's or a session note's link goes by the one link rule (`note_link`), as
        // in World and Lookup: a heading's name alone and a part of a name open nothing, and a
        // name that two notes have is a choice.
        // A link's whole words name a note first, then the note and heading (#1172, P1): from a
        // session (its card and its press), and through `resolve_link`, which World's reader
        // and Lookup follow. With no note of that name, the words split at `#`.
        let room3 = world::note_id("Places/Room #3.md");
        let room = world::note_id("Places/Room.md");
        assert!(
            matches!(index.resolve_link("Room #3", None), Go::Item(at, None) if index.items[at].entry.id == room3),
            "[[Room #3]] opens the note Room #3"
        );
        assert!(
            matches!(index.note_link("Room #3", None), card::Destination::Object { id, .. } if id == room3),
            "a session card of [[Room #3]] shows the note Room #3"
        );
        lookup.current = None;
        assert!(lookup.open_destination(&card::Destination::of_link(Some(&*index), "Room #3")));
        assert_eq!(
            lookup.current,
            index.position(room3),
            "a session link opens Room #3"
        );
        assert!(
            matches!(index.resolve_link("Room#3", None), Go::Item(at, Some(heading)) if index.items[at].entry.id == room && heading == "3"),
            "[[Room#3]] opens heading 3 of Room"
        );
        assert!(lookup.open_destination(&card::Destination::of_link(Some(&*index), "docket")));
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md"))
        );
        assert!(
            !lookup.open_destination(&card::Destination::of_link(Some(&*index), "Ledger")),
            "a heading's name alone opens nothing"
        );
        assert!(
            !lookup.open_destination(&card::Destination::of_link(Some(&*index), "dock")),
            "a part of a name opens nothing"
        );
        assert!(
            lookup.open_destination(&card::Destination::of_link(Some(&*index), "Twin")),
            "a name that two notes have is a choice"
        );
        lookup.set_query("old search");
        lookup.open_words("docket");
        assert!(lookup.open);
        assert!(lookup.query.is_empty());
        assert!(!lookup.results_open);
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md"))
        );
        for words in ["Twin", "Unknown name"] {
            lookup.open_words(words);
            assert!(lookup.open && lookup.results_open);
            assert_eq!(lookup.query(), words);
        }
        // Both words occur in the Trinkets table, on separate rows.
        assert_eq!(index.items[lookup.current.unwrap()].entry.name, "Trinkets");
        const MISSING: &str = "Unknown Zyxthraal";
        lookup.open_words(MISSING);
        assert_eq!(lookup.match_count(), 0);
        // A missing name is one search, as typed: words that find nothing leave no entry on
        // screen under them.
        assert_eq!(
            lookup.current, None,
            "a link to a missing note shows no old entry"
        );
        // What the search left stays on Back's trail: no empty place joins it.
        lookup.step(Step::Back);
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md")),
            "Back after a search that found nothing returns to the entry it left"
        );
        // Moving from Trackers to Lookup does not replace the previous search.
        lookup.set_query("docket");
        lookup.toggle_trackers();
        assert!(lookup.on_trackers());
        lookup.take_keyboard();
        assert_eq!(lookup.query(), "docket");
        lookup.set_query(MISSING);
        assert!(!lookup.on_trackers() && lookup.results_open);
        assert_eq!(lookup.query(), MISSING);
        assert_eq!(
            lookup.current, None,
            "a search after leaving Trackers that finds nothing shows no old entry"
        );
        // A missing name searches at once in a Lookup that has read no found notes yet (a
        // World link followed before Lookup opened): the found notes' empty index is made as
        // any other and finds nothing.
        for (words, least) in [("Twin", 2), ("Unknown name", 1), (MISSING, 0)] {
            let mut fresh = Lookup {
                index: Some(index.clone()),
                ..Default::default()
            };
            fresh.open_words(words);
            assert_eq!(fresh.refresh_matches(), words.to_lowercase());
            assert!(
                fresh.match_count() >= least,
                "{words:?} finds its notes: {}",
                fresh.match_count()
            );
        }
    }

    #[test]
    fn copied_world_notes_stay_visible_in_world_and_lookup() {
        let id = Uuid::new_v4();
        let before = entry_note(id, "Rook", "  type: npc");
        let creature = crate::library::note_text("Guard", "creature", None);
        let (dir, campaign) = campaign_with(&[
            ("Rook.md", &before),
            ("Rook copy.md", &before),
            ("Guard.md", &creature),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let guard = index
            .items
            .iter()
            .find(|item| item.entry.path == "Guard.md")
            .unwrap();
        assert_eq!(guard.subtitle, "Creature · CR 1");
        assert!(
            !guard.result_detail().contains("note"),
            "FD6-neighbour: creature result wording stays unchanged"
        );
        let builtin = |name: &str| {
            index
                .items
                .iter()
                .find(|item| item.is_builtin() && item.entry.name == name)
                .expect("a built-in entry")
                .result_detail()
        };
        assert!(
            builtin("Guard").ends_with(" · SRD")
                && guard.result_detail().ends_with(" · Campaign")
                && !builtin("Fireball").contains("SRD"),
            "only a built-in name shared with another source needs the SRD mark"
        );
        assert_eq!(index.duplicate_world.len(), 2);
        for item in index.items.iter().filter(|item| item.entry.name == "Rook") {
            assert_eq!(
                item.subtitle,
                format!("NPC · {} Same note in two files", icons::WARN)
            );
            assert!(!item.subtitle.contains(&item.entry.path));
            assert!(
                item.result_detail().contains(&item.entry.path),
                "Duplicate search results still need their paths to tell them apart"
            );
        }
        assert_eq!(
            index.world_groups("").values().map(Vec::len).sum::<usize>(),
            2
        );
        assert_eq!(
            index
                .items
                .iter()
                .filter(|item| item.entry.name == "Rook")
                .count(),
            2
        );
        assert!(index.errors.iter().any(|error| {
            error.contains("These two files claim to be the same entry: Rook copy.md and Rook.md.")
        }));
        assert!(index.position(id).is_none());
        assert!(
            matches!(index.follow("Rook", &index.items[index.world[0]]), Go::Many(positions, _) if positions.len() == 2)
        );
        std::fs::write(dir.path().join("Guard copy.md"), &creature).unwrap();
        let copied = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let guards: Vec<_> = copied
            .items
            .iter()
            .filter(|item| ["Guard.md", "Guard copy.md"].contains(&item.entry.path.as_str()))
            .collect();
        assert_eq!(guards.len(), 2);
        for guard in &guards {
            assert_eq!(
                guard.subtitle,
                format!("Creature · CR 1 · {} Same entry in two files", icons::WARN)
            );
            // A link to a heading of its own note (`[[#Ford]]`) stays in the file it is written
            // in, though the index finds the id in only one of the two files.
            let to = copied.note_link("#Ford", Some(&NoteFile::of(&guard.entry)));
            assert!(
                matches!(&to, card::Destination::Object { path, heading: Some(heading), .. }
                    if *path == guard.entry.path && heading == "Ford"),
                "{}: {to:?}",
                guard.entry.path
            );
        }
        std::fs::remove_file(dir.path().join("Guard copy.md")).unwrap();
        std::fs::write(dir.path().join("Rook third.md"), &before).unwrap();
        assert_eq!(
            ContentIndex::load(&[], Some(&campaign))
                .unwrap()
                .duplicate_world
                .len(),
            3
        );
    }

    fn campaign_with(notes: &[(&str, &str)]) -> (tempfile::TempDir, Campaign) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in notes {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        (dir, campaign)
    }

    /// Every table of an index, each as one comparable text by its name: the items as the
    /// index made them, the maps in order, the word and fact postings as what they find. What
    /// belongs to one index alone (its generation, its caches, an item's revision) is left out.
    fn tables(index: &ContentIndex) -> Vec<(&'static str, Vec<String>)> {
        tables_whole(index)
    }

    fn tables_whole(index: &ContentIndex) -> Vec<(&'static str, Vec<String>)> {
        fn sorted<K: Ord + std::fmt::Debug, V: std::fmt::Debug>(
            map: impl IntoIterator<Item = (K, V)>,
        ) -> Vec<String> {
            map.into_iter()
                .collect::<BTreeMap<K, V>>()
                .into_iter()
                .map(|row| format!("{row:?}"))
                .collect()
        }
        fn one(text: String) -> Vec<String> {
            vec![text]
        }
        // Every field by name: a new one does not compile until it is compared here or named
        // as one that belongs to one index alone.
        let ContentIndex {
            campaign,
            timeline_folder,
            modules,
            items,
            locations,
            link_generation: _,
            changed_links: _,
            usable,
            package_owners,
            spelling,
            by_id,
            by_key,
            key_files,
            id_files,
            spells,
            creatures,
            files,
            link_names,
            by_lower,
            // What belongs to one index alone: its number, what changed before it, its caches,
            // and the stamps of its reads (the stamp test checks those).
            generation: _,
            change: _,
            spell_cache: _,
            loot: _,
            files_seen: _,
            // Made from the notes' names, places and groups, which a patch keeps (`identity`).
            mention_matcher: _,
            appended: _,
            // Made from the notes' names, paths and types, which a patch keeps; a patch shares
            // it (`copy_for_change`).
            world_lists: _,
            images,
            world,
            mentions,
            groups,
            members,
            inside,
            residents,
            relationships,
            history,
            place_loop,
            place_loops,
            errors,
            // Compared through what a page reads of them, below.
            link_problems: _,
            note_faults: _,
            broken_world,
            duplicate_world,
            shared_world_names,
            session_names,
            words,
            letters: _,
            body_letters: _,
            short_names: _, // Compared via search_best in the search tests.
            link_words: _,  // Compared through link_words() below.
            bodies: _,
            sections,
            world_words,
            world_facets,
            world_facts,
            world_counts,
            world_choices,
            exact_names,
            world_checks,
            stories,
        } = index;
        let link_problems: BTreeMap<usize, Option<&str>> = index
            .world
            .iter()
            .map(|&at| (at, index.link_problem_words(at)))
            .collect();
        let faults = index.note_faults();
        let mut errors = errors.clone();
        // The order of the errors is the order the files were read in, which says nothing.
        errors.sort();
        vec![
            ("spelling", one(format!("{:?}", spelling.sorted()))),
            (
                "items",
                items
                    .iter()
                    .map(|item| {
                        format!(
                            "{:?}",
                            (
                                {
                                    // The fields by value: a load packs them, a change does not.
                                    let entry = &item.entry;
                                    format!(
                                        "{:?}",
                                        (
                                            (
                                                &entry.path,
                                                entry.id,
                                                &entry.key,
                                                &entry.name,
                                                &entry.kind
                                            ),
                                            &*entry.fields,
                                            &*entry.body,
                                            entry.body_line,
                                            (
                                                &entry.inventory,
                                                &entry.inventory_containers,
                                                &entry.flags
                                            ),
                                        )
                                    )
                                },
                                &item.lower,
                                &item.subtitle,
                                &item.owner,
                                (item.private, item.builtin, item.from_sheet),
                                item.section.label(),
                                &item.source,
                                item.duplicate_identity,
                                item.lower_body.as_str(),
                                item.mention_end,
                                &item.lines,
                                item.source_text,
                            )
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            ("campaign", one(format!("{:?} {:?}", campaign, modules))),
            ("timeline_folder", one(format!("{timeline_folder:?}"))),
            (
                "usable",
                one(format!(
                    "{:?}",
                    usable.as_ref().map(|u| u.iter().collect::<BTreeSet<_>>())
                )),
            ),
            ("locations", sorted(locations.iter())),
            ("package_owners", sorted(package_owners.iter())),
            ("by_id", sorted(by_id.iter())),
            ("by_key", sorted(by_key.iter())),
            ("key_files", sorted(key_files.iter())),
            ("id_files", sorted(id_files.iter())),
            ("spells", one(format!("{:?} {:?}", spells, creatures))),
            ("files", sorted(files.iter())),
            ("link_names", sorted(link_names.iter())),
            ("by_lower", sorted(by_lower.iter())),
            ("images", one(format!("{:?}", images))),
            ("world", one(format!("{:?}", world))),
            ("mentions", sorted(mentions.iter())),
            ("groups", sorted(groups.iter())),
            ("members", sorted(members.iter())),
            ("inside", sorted(inside.iter())),
            ("residents", sorted(residents.iter())),
            ("relationships", one(format!("{relationships:?}"))),
            ("history", sorted(history.iter())),
            (
                "place_loop",
                sorted(place_loop.iter())
                    .into_iter()
                    .chain(one(format!("{:?}", place_loops)))
                    .collect(),
            ),
            ("errors", one(format!("{errors:?}"))),
            ("link_problems", one(format!("{link_problems:?}"))),
            (
                "note_faults",
                one(format!(
                    "{:?} {:?} {}",
                    index
                        .world
                        .iter()
                        .map(|&at| faults.of_note(at))
                        .collect::<Vec<_>>(),
                    faults.listed().collect::<Vec<_>>(),
                    faults.notes()
                )),
            ),
            (
                "broken_world",
                one(format!("{:?} {:?}", broken_world, duplicate_world)),
            ),
            (
                "shared_world_names",
                one(format!(
                    "{:?}",
                    shared_world_names.iter().collect::<BTreeSet<_>>()
                )),
            ),
            ("session_names", sorted(session_names.iter())),
            ("words", words.postings()),
            ("link_words", index.link_words().postings()),
            ("sections", sorted(sections.iter())),
            ("world_words", world_words.postings()),
            ("world_facets", one(format!("{:?}", world_facets))),
            (
                "world_facts",
                world_facts
                    .postings()
                    .iter()
                    .map(|row| format!("{row:?}"))
                    .collect(),
            ),
            ("world_counts", one(format!("{:?}", world_counts.choices()))),
            ("world_choices", one(format!("{:?}", world_choices))),
            ("world_checks", one(format!("{world_checks:?}"))),
            ("stories", one(format!("{stories:?}"))),
            (
                "exact_names",
                one(format!("{:?}", exact_names.iter().collect::<BTreeSet<_>>())),
            ),
        ]
    }

    /// A Splat World note's file.
    fn world_file(id: Uuid, name: &str, world: &str, body: &str) -> String {
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n{world}"
            ),
            body,
        )
        .expect("schema-2 fixture")
    }

    #[test]
    fn a_changed_world_note_is_followed_as_a_load_reads_it() {
        let (mill, ferry, rook, raid, vell) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        let mill_file = |body: &str| {
            world_file(
                mill,
                "Old Mill",
                "  type: location\n  status: Ruined\n",
                body,
            )
        };
        let rook_file = |name: &str, fields: &str| {
            world_file(
                rook,
                name,
                &format!("  type: npc\n{fields}"),
                "Rook keeps the mill.\n",
            )
        };
        // Two events with a fault each (a place that no note has), so a date that moves one
        // moves its row in the menu of faults.
        let raid_file = |when: &str, relations: &str| {
            world_file(
                raid,
                "Raid",
                &format!("  type: event\n  when: {when}\n  in: '[[Lost Pier]]'\n{relations}"),
                "Smugglers raid the [[Old Mill]] and the Ferry.\n",
            )
        };
        let storm = world_file(
            Uuid::new_v4(),
            "Storm",
            "  type: event\n  when: 5 years ago\n  in: '[[Drowned Road]]'\n",
            "A storm floods the road.\n",
        );
        let vell_file = |body: &str| {
            splat::content::formats::fixture(
                "World.md",
                &format!(
                    "splat_id: {vell}\nsplat_kind: world\nsplat_name: Vell\nsplat_requires:\n  - '[[Missing Book]]'\nsplat_world:\n  type: npc\n"
                ),
                body,
            )
            .expect("schema-2 fixture")
        };
        // A package's keyed creature that the campaign has not chosen: a stat block that names
        // it makes it usable (`usable`).
        let shelf = tempfile::tempdir().unwrap();
        let book = Uuid::new_v4();
        std::fs::write(
            shelf.path().join("Module.md"),
            splat::content::formats::fixture(
                "Module.md",
                &format!(
                    "splat_id: {book}\nsplat_kind: package\nsplat_name: Fen Book\nsplat_namespace: fen_book\n"
                ),
                "\n# Fen Book\n",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        std::fs::write(
            shelf.path().join("Gazette.md"),
            splat::content::formats::fixture(
                "Gazette.md",
                &format!("splat_id: {}\nsplat_kind: reference\nsplat_name: Fen Gazette\nsplat_reference: {{source: Fen, category: Places, executable: false}}\n", Uuid::new_v4()),
                "The **Vyrthfen** lies beyond [Kyrrath](zzurl). `zzcode` [[Rook#Brdgezz]] [[Rook|Vyrrax]]",
            ).unwrap(),
        ).unwrap();
        let creature_key = "fen_book:creatures/bog-beast";
        std::fs::create_dir(shelf.path().join("Creatures")).unwrap();
        std::fs::write(
            shelf.path().join("Creatures/Bog Beast.md"),
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: creature\nsplat_key: {creature_key}\nsplat_name: Bog Beast\nsplat_creature: {{}}\n",
                    Uuid::new_v4()
                ),
                "",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        let modules = [Module {
            id: book,
            name: "Fen Book".into(),
            path: shelf.path().to_owned(),
        }];
        let encounter = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Ford\n---\n\n# Ford\n",
            Uuid::new_v4()
        );
        let harbour = |front: &str, body: &str| format!("---\n{front}---\n# Harbour\n\n{body}");
        let session_id = Uuid::new_v4();
        let session = |title: &str, words: &str| {
            format!(
                "---\nsession_id: {session_id}\nsession_title: {title}\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n## What happened\n\n{words}\n"
            )
        };
        let (_dir, campaign) = campaign_with(&[
            (
                "Sessions/Session 1.md",
                &session("Crossing", "[[Rook]] left at dusk."),
            ),
            (
                "Locations/Old Mill.md",
                &mill_file("The smugglers hide crates. See [[Ferry]].\n"),
            ),
            (
                "Locations/Ferry.md",
                &world_file(
                    ferry,
                    "Ferry",
                    "  type: location\n",
                    "A boat crosses here.\n",
                ),
            ),
            (
                "NPCs/Rook.md",
                &rook_file("Rook", "  status: Missing\n  in: '[[Old Mill]]'\n"),
            ),
            ("Events/Raid.md", &raid_file("3 years ago", "")),
            ("Events/Storm.md", &storm),
            ("Encounters/Ford.md", &encounter),
            ("NPCs/Vell.md", &vell_file("Vell sells maps.\n")),
            (
                "Notes/Harbour.md",
                &harbour(
                    "tags: [harbour]\n",
                    "Boats. Rook drinks here.\n\n## Docks\n\nWet.\n",
                ),
            ),
        ]);
        // The campaign's document: with it the load works out which Library entries the
        // campaign's notes require (`usable`), as a stat block does.
        crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
        let mut index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        assert!(
            index.spelling.contains("vyrthfen") && index.spelling.contains("kyrrath"),
            "reference pages without a Lookup row"
        );
        assert!(index.spelling.contains("vyrrax") && !index.spelling.contains("brdgezz"));
        assert!(!index.spelling.contains("zzurl") && !index.spelling.contains("zzcode"));
        assert!(
            index.spelling.contains("tremorsense"),
            "built-in reference prose"
        );
        assert!(index.spelling.contains("rook") && index.spelling.contains("harbour"));
        assert!(
            !index.spelling.contains("smugglers"),
            "note prose cannot teach itself"
        );
        // A package save, then an outside change of the same file. Each keeps unrelated
        // entries, even when a campaign has notes with unresolved requirements.
        let beast = "Creatures/Bog Beast.md";
        let beast_file = modules[0].path.join(beast);
        let mill_at = index.position(mill).unwrap();
        for (saved, words) in [(true, "Swims. Zylvark."), (false, "Returns to shore.")] {
            let mut source = std::fs::read_to_string(&beast_file).unwrap();
            source = source.replace("Zylvark.", "");
            source.push_str(words);
            std::fs::write(&beast_file, source).unwrap();
            let next = if saved {
                index
                    .follow_files(&BTreeSet::from([(
                        crate::library::OwnerKey::Package(book),
                        beast.into(),
                    )]))
                    .unwrap()
            } else {
                let previous = Arc::new(index);
                let checked = previous.checked().unwrap();
                index = Arc::try_unwrap(previous).ok().unwrap();
                Arc::try_unwrap(checked).ok().unwrap()
            };
            assert!(
                index.items[mill_at].revision() == next.items[mill_at].revision(),
                "a package edit keeps the mill"
            );
            assert!(
                next.items[next.by_key[creature_key]]
                    .entry
                    .body
                    .contains(words)
            );
            assert_eq!(
                next.spelling.contains("zylvark"),
                saved,
                "package words follow edits"
            );
            for (snapshot, expected) in [(&index, !saved), (&next, saved)] {
                assert_eq!(
                    snapshot
                        .search("zylvark")
                        .contains(&snapshot.by_key[creature_key]),
                    expected,
                    "each snapshot searches its own package prose"
                );
                assert_eq!(
                    snapshot
                        .match_line(snapshot.by_key[creature_key], &["zylvark".into()])
                        .is_some(),
                    expected,
                    "each snapshot previews its own package prose"
                );
            }
            let fresh = ContentIndex::load(&modules, Some(&campaign)).unwrap();
            assert!(
                tables(&next) == tables(&fresh),
                "a package edit agrees with a load"
            );
            index = next;
        }
        // A sync can restore an old roster. Only the campaign reader converts the table.
        let roster = "Encounters/Ford.md";
        let former = format!(
            "{encounter}\n## Roster\n\n| Side | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| enemies | [[Rook]] | Rook | | |\n"
        );
        std::fs::write(campaign.path.join(roster), former).unwrap();
        index = index
            .followed(&BTreeSet::from([roster.to_owned()]))
            .unwrap();
        assert!(
            std::fs::read_to_string(campaign.path.join(roster))
                .unwrap()
                .contains("Count"),
            "the campaign reader converted the roster"
        );
        assert!(
            tables(&index) == tables(&ContentIndex::load(&modules, Some(&campaign)).unwrap()),
            "the converted roster agrees with a load"
        );
        let patch = true;
        let load = false;
        for (what, path, text, follows) in [
            (
                "a session's words",
                "Sessions/Session 1.md",
                session("Crossing", "[[Rook]] left at dawn."),
                patch,
            ),
            (
                "a session's mentions and tasks",
                "Sessions/Session 1.md",
                session("Crossing", "- [ ] Find [[Lost Pier]]."),
                patch,
            ),
            (
                "a session's restored words",
                "Sessions/Session 1.md",
                session("Crossing", "[[Rook]] left at dusk."),
                patch,
            ),
            (
                "a session's title",
                "Sessions/Session 1.md",
                session("Departure", "[[Rook]] left at dusk."),
                load,
            ),
            (
                "body words",
                "Locations/Old Mill.md",
                mill_file(
                    "The smugglers stack barrels. See [[Ferry]].\n\n- [ ] Who owns the barrels?\n",
                ),
                patch,
            ),
            (
                "a fact",
                "NPCs/Rook.md",
                rook_file("Rook", "  status: Found\n  in: '[[Old Mill]]'\n"),
                patch,
            ),
            (
                "a participant and a named relationship",
                "Events/Raid.md",
                raid_file(
                    "3 years ago",
                    "  participants: ['[[Rook]]']\n  relationships: ['Prompted [[Storm]]']\n",
                ),
                patch,
            ),
            (
                "a different participant and no named relationship",
                "Events/Raid.md",
                raid_file("3 years ago", "  participants: ['[[Vell]]']\n"),
                patch,
            ),
            (
                "a controller",
                "Locations/Old Mill.md",
                world_file(
                    mill,
                    "Old Mill",
                    "  type: location\n  status: Ruined\n  controlled_by: '[[Rook]]'\n",
                    "The smugglers hide crates.\n",
                ),
                patch,
            ),
            (
                "a tag",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour, smugglers]\n",
                    "Boats. Rook drinks here.\n\n## Docks\n\nWet.\n",
                ),
                patch,
            ),
            (
                "a link added",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels. See [[Ferry]] and [[Rook]].\n"),
                patch,
            ),
            (
                "a link removed",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels. Ask [[Rook]].\n"),
                patch,
            ),
            (
                "a heading in a Splat note",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels.\n\n## Cellar\n\nAsk [[Rook]].\n"),
                patch,
            ),
            (
                "a heading in a plain note",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour, smugglers]\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                load,
            ),
            (
                "an empty note",
                "Locations/Ferry.md",
                world_file(ferry, "Ferry", "  type: location\n", ""),
                patch,
            ),
            (
                "a date",
                "Events/Raid.md",
                raid_file("9 years ago", ""),
                load,
            ),
            (
                "a plain note that stops parsing",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                patch,
            ),
            (
                "a plain note that parses again",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour]\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                patch,
            ),
            (
                "a name",
                "NPCs/Rook.md",
                rook_file("Rook Ambry", "  status: Found\n  in: '[[Old Mill]]'\n"),
                load,
            ),
            (
                "a place",
                "NPCs/Rook.md",
                rook_file("Rook Ambry", "  status: Found\n  in: '[[Ferry]]'\n"),
                load,
            ),
            (
                "a body edit in a note with requirements",
                "NPCs/Vell.md",
                vell_file("Vell sells old maps.\n"),
                load,
            ),
            (
                "a stat block chosen",
                "NPCs/Rook.md",
                rook_file(
                    "Rook Ambry",
                    &format!(
                        "  status: Found\n  in: '[[Ferry]]'\n  creature: {{key: {creature_key}}}\n"
                    ),
                ),
                load,
            ),
            (
                "a fact of a note with a stat block",
                "NPCs/Rook.md",
                rook_file(
                    "Rook Ambry",
                    &format!(
                        "  status: Lost\n  in: '[[Ferry]]'\n  creature: {{key: {creature_key}}}\n"
                    ),
                ),
                patch,
            ),
            (
                "a Splat note that stops parsing",
                "Locations/Ferry.md",
                "---\nsplat_schema: 2\nsplat_id: [\n---\n".to_owned(),
                load,
            ),
            (
                "a Splat note that parses again",
                "Locations/Ferry.md",
                world_file(ferry, "Ferry", "  type: location\n", "Back again.\n"),
                load,
            ),
        ] {
            std::fs::write(campaign.path.join(path), text).unwrap();
            // The answers a page asked for already follow the change too.
            let _ = index.note_faults();
            let _ = index.link_problem_words(index.world[0]);
            let followed = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
            let loaded = ContentIndex::load(&modules, Some(&campaign)).unwrap();
            for ((table, followed), (_, loaded)) in
                tables(&followed).into_iter().zip(tables(&loaded))
            {
                let differs = followed
                    .iter()
                    .zip(&loaded)
                    .find(|(followed, loaded)| followed != loaded);
                assert!(
                    differs.is_none() && followed.len() == loaded.len(),
                    "{what}: the {table} table follows as a load reads it ({} and {} rows): {differs:#?}",
                    followed.len(),
                    loaded.len()
                );
            }
            // The table above is the proof; the step says which way each case went.
            let step = index.follow_step(crate::library::OwnerKey::Campaign(campaign.id), path);
            assert_eq!(
                matches!(step, FollowStep::Patch { .. }),
                follows,
                "{what}: {}",
                match step {
                    FollowStep::FullLoad(why) | FollowStep::ReloadNote { why, .. } => why,
                    FollowStep::Patch { .. } => "followed",
                }
            );
            index = followed;
        }
        // A folder walk ignores symbolic links. A file replaced by one has left the
        // package even if following the link would give the same words as before.
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            let moved = other.path().join("Beast.md");
            std::fs::rename(&beast_file, &moved).unwrap();
            std::os::unix::fs::symlink(moved, &beast_file).unwrap();
            let checked = Arc::new(index).checked().unwrap();
            assert!(
                !checked.by_key.contains_key(creature_key),
                "a symbolic link is not a package file"
            );
            assert!(
                tables(&checked) == tables(&ContentIndex::load(&modules, Some(&campaign)).unwrap())
            );
        }
    }

    #[test]
    fn backlinks_follow_relative_paths_and_aliases_to_plain_notes() {
        let quay = "Notes/Quay.md";
        let ford = "Places/Old Ford.md";
        let text = "Cross [[../Places/Old Ford|the bridge]].\n\n\
                    Cross [the bridge](../Places/Old%20Ford.md).\n\n\
                    Ask [[Ford Alias|the ferryman]].\n\n\
                    Pass [[Ford Alias]] and [return](../Places/Old%20Ford.md).\n";
        let (dir, campaign) = campaign_with(&[(quay, text)]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let before = load();
        std::fs::create_dir_all(dir.path().join("Places")).unwrap();
        std::fs::write(
            dir.path().join(ford),
            "---\naliases: [Ford Alias]\n---\n# Old Ford\n",
        )
        .unwrap();
        let reads = ITEMS_MADE.get();
        let updated = before.followed(&BTreeSet::from([ford.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - reads, 1, "only read the new note");
        for index in [&updated, &load()] {
            let source = index.at_path(quay).unwrap();
            let target = &index.items[index.at_path(ford).unwrap()];
            assert_eq!(
                index.lines_about(target.entry.id),
                [0, 1, 2, 3].map(|line| Mention {
                    source,
                    line: Some(line)
                }),
                "one backlink for each source paragraph"
            );
            let facts = world::related::related_facts(target, index);
            assert_eq!(facts.from.len(), 1);
            assert!(!facts.from[0].mentions, "show the paragraphs as links");
            assert_eq!(facts.from[0].count, 4);
        }
        std::fs::write(dir.path().join(quay), "The crossing is closed.\n").unwrap();
        let edited = updated
            .followed(&BTreeSet::from([quay.to_owned()]))
            .unwrap();
        assert!(edited.lines_about(world::note_id(ford)).is_empty());
    }

    #[test]
    fn timeline_place_suggestions_include_new_locations_in_world_order() {
        let location = |name| world_file(Uuid::new_v4(), name, "  type: location\n", "A quay.\n");
        let (dir, campaign) = campaign_with(&[
            ("River 1.md", &location("River 1")),
            ("River 3.md", &location("River 3")),
            ("River 4.md", &location("River 4")),
            ("River 5.md", &location("River 5")),
            ("River 10.md", &location("River 10")),
        ]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let before = load();
        let path = "River 2.md";
        std::fs::write(dir.path().join(path), location("River 2")).unwrap();
        let updated = before.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert!(!updated.appended.is_empty());
        for index in [&updated, &load()] {
            assert_eq!(
                index.place_suggestions("river").take(5).collect::<Vec<_>>(),
                ["River 1", "River 2", "River 3", "River 4", "River 5"]
            );
        }
    }

    #[test]
    fn a_created_moved_or_restored_note_agrees_with_a_load() {
        let (place, scout) = (Uuid::new_v4(), Uuid::new_v4());
        let location = |name: &str| {
            world_file(
                place,
                name,
                "  type: location\n  aliases: [Lanternwatch]\n",
                "The [[Scout]] waits here.\n",
            )
        };
        let scout_file = |name: &str| {
            world_file(
                scout,
                "Scout",
                &format!("  type: npc\n  in: '[[{name}]]'\n"),
                &format!("Meet at [[{name}]], also called Lanternwatch.\n"),
            )
        };
        // These names sort after the built-in rules, keeping positions identical, so even
        // the tables that store positions can be compared with a new load.
        let (dir, campaign) = campaign_with(&[
            ("Scout.md", &scout_file("霧城")),
            ("Other.md", "# Other\nOff duty.\n"),
        ]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let follow = |index: &ContentIndex, paths: &[&str], reads: usize| {
            index.link_words();
            index.note_faults();
            let scans = FAULT_SCANS.get();
            let before = ITEMS_MADE.get();
            let next = index
                .followed(&paths.iter().map(|s| (*s).to_owned()).collect())
                .unwrap();
            assert_eq!(
                ITEMS_MADE.get() - before,
                reads,
                "read changed files only: {paths:?}"
            );
            assert!(!next.notes_moved(), "the file stamps follow {paths:?}");
            assert_eq!(next.note_faults().notes(), next.world.len());
            assert_eq!(FAULT_SCANS.get(), scans, "kept unrelated fault records");
            let fresh = load();
            let past = WrittenNotes::default();
            for key in ["s", "l", "w"] {
                let (hits, _) = past.find(&next, key);
                assert!(
                    hits.iter().eq(past.ranked_hits(&fresh, key)),
                    "updated order for {key} after {paths:?}"
                );
            }
            for ((table, actual), (_, expected)) in tables(&next).into_iter().zip(tables(&fresh)) {
                assert!(
                    actual == expected,
                    "{paths:?} changed {table}: {:?}",
                    actual.iter().zip(&expected).find(|(a, b)| a != b)
                );
            }
            next
        };
        let initial = load();
        let old = "霧城.md";
        std::fs::write(dir.path().join(old), location("霧城")).unwrap();
        let added = follow(&initial, &[old], 1);
        assert!(!initial.names_exactly("lanternwatch"));
        assert!(added.names_exactly("lanternwatch"));
        assert_eq!(added.place_of(scout), added.position(place));
        assert_eq!(
            added.world_lists.places.place(&place),
            Some(0),
            "places come before NPCs"
        );
        let places = &added.world_lists.places;
        let names = places.find("霧", &[]);
        assert_eq!(places.rows(&names, 0..1)[0].key, place);
        assert_eq!(places.position(&names, &place), Some(0));
        assert_eq!(initial.world_lists.places.place(&scout), Some(0));
        assert_eq!(
            added.world_lists.parents.place(&scout),
            None,
            "exclude the NPC from new-note places"
        );
        assert_eq!(
            added.world_lists.parents.place(&place),
            Some(0),
            "offer the new location"
        );
        let new = "霧塔.md";
        std::fs::rename(dir.path().join(old), dir.path().join(new)).unwrap();
        std::fs::write(dir.path().join(new), location("霧塔")).unwrap();
        std::fs::write(dir.path().join("Scout.md"), scout_file("霧塔")).unwrap();
        let moved = follow(&added, &[old, new, "Scout.md"], 2);
        assert!(!moved.names_exactly("霧城"));
        assert_eq!(moved.place_of(scout), moved.position(place));
        std::fs::remove_file(dir.path().join(new)).unwrap();
        let deleted = moved.followed(&BTreeSet::from([new.to_owned()])).unwrap();
        assert!(deleted.position(place).is_none());
        assert_eq!(deleted.place_of(scout), None);
        std::fs::write(dir.path().join(new), location("霧塔")).unwrap();
        let restored = follow(&deleted, &[new], 1);
        let plain = "霧港.md";
        std::fs::write(dir.path().join(plain), "# 霧港\n[[霧塔]]\n").unwrap();
        let with_plain = follow(&restored, &[plain], 1);
        let copy = "Copy.md";
        std::fs::copy(dir.path().join(new), dir.path().join(copy)).unwrap();
        let duplicate = with_plain
            .followed(&BTreeSet::from([copy.to_owned()]))
            .unwrap();
        assert_eq!(duplicate.duplicate_world.len(), 2);
        assert!(duplicate.position(place).is_none());
        std::fs::copy(dir.path().join(new), dir.path().join("Third.md")).unwrap();
        let third = duplicate
            .followed(&BTreeSet::from(["Third.md".into()]))
            .unwrap();
        assert_eq!(third.duplicate_world.len(), 3);
        assert!(third.position(place).is_none());

        // Either file can be the last copy left. Recover the surviving ID, alias and search row.
        // The Scout's place field names the original file, so it needs that path.
        let change = |index: &ContentIndex, path: &str| {
            index.note_faults();
            index.link_words();
            index.followed(&BTreeSet::from([path.to_owned()])).unwrap()
        };
        let remove = |path: &str| std::fs::remove_file(dir.path().join(path)).unwrap();
        let check_survivor = |index: &ContentIndex, path: &str| {
            let at = index
                .position(place)
                .expect("one copy owns the entry again");
            assert_eq!(index.items[at].entry.path, path);
            assert!(index.duplicate_world.is_empty());
            assert_eq!(index.place_of(scout), (path == new).then_some(at));
            assert!(
                matches!(index.resolve_link("Lanternwatch", None), Go::Item(target, _) if target == at)
            );
            assert!(index.search("lanternwatch").contains(&at));
        };
        remove("Third.md");
        let pair = change(&third, "Third.md");
        remove(copy);
        let original = change(&pair, copy);
        check_survivor(&original, new);
        std::fs::copy(dir.path().join(new), dir.path().join(copy)).unwrap();
        let pair = change(&original, copy);
        remove(new);
        let last_copy = change(&pair, new);
        for index in [&last_copy, &load()] {
            check_survivor(index, copy);
        }
    }

    #[test]
    fn creating_a_popular_target_resolves_its_requests_together() {
        use world::checks::REQUESTS_COUNTED;
        let (dir, campaign) = campaign_with(&[]);
        let count = 128;
        for n in 0..count {
            let name = format!("Guard {n}");
            let text = world_file(
                Uuid::new_v4(),
                &name,
                "  type: npc\n  in: '[[霧城]]'\n",
                "Go to [[霧城]].\n",
            );
            std::fs::write(dir.path().join(format!("{name}.md")), text).unwrap();
        }
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let id = Uuid::new_v4();
        let path = "霧城.md";
        std::fs::write(
            dir.path().join(path),
            world_file(id, "霧城", "  type: location\n", "A city gate.\n"),
        )
        .unwrap();
        let made = ITEMS_MADE.get();
        let requests = REQUESTS_COUNTED.get();
        let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - made, 1);
        assert!(REQUESTS_COUNTED.get() - requests <= count);
        assert_eq!(next.mentions_of(id).len(), count);
        assert_eq!(next.contents(id, false).len(), count);
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(next.world_checks, fresh.world_checks);
    }

    #[test]
    fn one_create_checks_only_the_notes_that_name_it_at_campaign_scale() {
        let (dir, campaign) = campaign_with(&[("Scout.md", "[[Zorava]]\n")]);
        let mut items: Vec<Item> = (0..100_000)
            .map(|n| entry_item(&format!("Book {n}"), "Library text."))
            .chain((0..19_999).map(|n| note_item(&format!("Place {n}"), "Local detail.")))
            .collect();
        items.push(note_item("Scout", "[[Zorava]]\n"));
        let mut index = index_of(items);
        index.campaign = Some(campaign);
        index.usable = Some(Default::default());
        index.link_words();
        index.world_lists = Arc::new(WorldLists::follow(None, &index));
        for query in ["p", "pl", "pla"] {
            let all = index.search(query);
            assert_eq!(all.len(), 19_999);
            let before = RANKED.get();
            let (hits, total) = index.search_best(query, 8);
            assert!(RANKED.get() - before <= 8, "ranked eight names for {query}");
            assert_eq!(hits, &all[..8]);
            assert_eq!(total, all.len());
        }
        let path = "Zorava.md";
        let place = Uuid::new_v4();
        std::fs::write(
            dir.path().join(path),
            world_file(place, "Zorava", "  type: location\n", "A pier.\n"),
        )
        .unwrap();
        #[cfg(target_os = "linux")]
        let mut watch = {
            let watch = inotify::Inotify::init().unwrap();
            watch
                .watches()
                .add(dir.path(), inotify::WatchMask::ACCESS)
                .unwrap();
            watch
        };
        let made = ITEMS_MADE.get();
        let pages = world::checks::PAGES_CHECKED.get();
        let words = crate::matching::DOCUMENTS_TOKENISED.get();
        let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - made, 1);
        assert_eq!(world::checks::PAGES_CHECKED.get() - pages, 2);
        assert!(crate::matching::DOCUMENTS_TOKENISED.get() - words <= 10);
        assert_eq!(next.mentions_of(place), [119_999]);
        assert_eq!(next.world.len(), 20_001);
        let before = RANKED.get();
        for _ in 0..20 {
            let rows = index.world_files("");
            assert_eq!(
                rows.path(&index, 0).as_deref(),
                Some("Place 0.md"),
                "first blank key"
            );
            assert_eq!(
                rows.position(&index, 119_999),
                Some(19_999),
                "last of 20,000 campaign files"
            );
        }
        let common = index.world_files("p");
        assert_eq!(common.len(), 19_999, "one row per common title");
        assert_eq!(
            common.path(&index, common.len() - 1).as_deref(),
            Some("Place 19998.md"),
            "last common key"
        );
        assert_eq!(
            next.world_files("").at(20_000),
            next.position(place).unwrap(),
            "new last file"
        );
        assert_eq!(
            RANKED.get(),
            before,
            "no full candidate walk for blank or first letter"
        );
        let exact = next.world_files("Zorava");
        assert_eq!(
            exact.at(0),
            next.position(place).unwrap(),
            "the exact title precedes prose"
        );
        #[cfg(target_os = "linux")]
        {
            let mut buf = [0; 16384];
            let files: Vec<_> = watch
                .read_events(&mut buf)
                .unwrap()
                .filter_map(|event| event.name.map(ToOwned::to_owned))
                .collect();
            assert_eq!(files, [std::ffi::OsString::from(path)]);
        }
    }

    #[test]
    fn a_changed_world_note_reads_only_itself() {
        // Notes each named in the next one's text: a change of one note's words reads that
        // note alone, at 20 notes and at 400 (#1168). A load reads every note.
        let mut read = Vec::new();
        for count in [20, 400] {
            let ids: Vec<Uuid> = (0..count).map(|_| Uuid::new_v4()).collect();
            let file = |at: usize, words: &str| {
                world_file(
                    ids[at],
                    &format!("Place {at}"),
                    "  type: location\n  status: Open\n",
                    &format!("{words} Next to Place {}.\n", (at + 1) % count),
                )
            };
            let notes: Vec<(String, String)> = (0..count)
                .map(|at| (format!("Places/Place {at}.md"), file(at, "A quiet place.")))
                .collect();
            let notes: Vec<(&str, &str)> = notes
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&notes);
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            // Measure an edit with the same indexes the app builds on load.
            assert!(index.linking_candidates("loud").is_empty());
            let path = "Places/Place 7.md";
            std::fs::write(campaign.path.join(path), file(7, "A loud place.")).unwrap();
            let counts = || {
                (
                    ITEMS_MADE.with(std::cell::Cell::get),
                    TEXTS_READ.with(std::cell::Cell::get),
                    crate::matching::DOCUMENTS_TOKENISED.with(std::cell::Cell::get),
                )
            };
            #[cfg(target_os = "linux")]
            let watched = {
                let watch = inotify::Inotify::init().unwrap();
                watch
                    .watches()
                    .add(campaign.path.join("Places"), inotify::WatchMask::ACCESS)
                    .unwrap();
                watch
            };
            let pages = world::checks::PAGES_CHECKED.get();
            let before = counts();
            let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
            assert_eq!(
                next.linking_candidates("loud"),
                [next.position(ids[7]).unwrap()]
            );
            let after = counts();
            #[cfg(target_os = "linux")]
            {
                let mut watch = watched;
                let mut buf = [0; 16384];
                let files: BTreeSet<_> = watch
                    .read_events(&mut buf)
                    .unwrap()
                    .filter_map(|event| {
                        assert!(!event.mask.contains(inotify::EventMask::Q_OVERFLOW));
                        event.name.map(ToOwned::to_owned)
                    })
                    .collect();
                assert_eq!(
                    files,
                    BTreeSet::from([std::ffi::OsString::from("Place 7.md")]),
                    "only the saved file was read"
                );
            }
            assert_eq!(
                world::checks::PAGES_CHECKED.get() - pages,
                1,
                "only the saved page was checked"
            );
            read.push((after.0 - before.0, after.1 - before.1, after.2 - before.2));
            assert!(
                next.world_words.holding_phrase("loud").contains(
                    &next
                        .world
                        .binary_search(&next.position(ids[7]).unwrap())
                        .unwrap()
                ),
                "the changed words are found"
            );
            assert!(
                index.world_words.holding_phrase("loud").is_empty(),
                "the earlier view keeps its words"
            );
            // An image Splat saved, then removed: the image table follows it alone, no note is
            // read, and an embed finds it at once.
            let image = "Art/map.png";
            std::fs::create_dir_all(campaign.path.join("Art")).unwrap();
            std::fs::write(campaign.path.join(image), b"\x89PNG\r\n\x1a\n").unwrap();
            let before = counts();
            let next = next.followed(&BTreeSet::from([image.to_owned()])).unwrap();
            assert_eq!(counts(), before, "an image reads no note");
            assert!(matches!(next.image(image), world::ImageFound::Found(_)));
            assert!(matches!(next.image("map.png"), world::ImageFound::Found(_)));
            std::fs::remove_file(campaign.path.join(image)).unwrap();
            let next = next.followed(&BTreeSet::from([image.to_owned()])).unwrap();
            assert_eq!(counts(), before, "an image reads no note");
            assert_eq!(next.image("map.png"), world::ImageFound::Missing);
        }
        assert_eq!(
            read[0], read[1],
            "a change reads the same notes at 20 notes and at 400: (items made, texts scanned for mentions, documents split into words) {read:?}"
        );
        assert_eq!(read[0].0, 1, "one item is made again: {read:?}");
    }

    #[test]
    fn a_write_while_a_read_runs_lands_in_the_next_index() {
        // `Lookup::next` owns what the next index must take in. A save that arrives while a
        // follow or a full load is being read waits there, and lands after it (#1168). An
        // outside change is found by the next files check, whatever was followed before it.
        let ids: Vec<Uuid> = (0..5).map(|_| Uuid::new_v4()).collect();
        let file = |at: usize, words: &str| {
            world_file(
                ids[at],
                &format!("Place {at}"),
                "  type: location\n  status: Open\n",
                &format!("{words}\n"),
            )
        };
        let path = |at: usize| format!("Places/Place {at}.md");
        let notes: Vec<(String, String)> = (0..5)
            .map(|at| (path(at), file(at, "A quiet place.")))
            .collect();
        let notes: Vec<(&str, &str)> = notes
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let (dir, campaign) = campaign_with(&notes);
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        campaigns.open_for_test(&campaign);
        let ctx = StateContext::new();
        let loading = || Lookup {
            campaign: Some(campaign.clone()),
            ..Lookup::default()
        };
        let mut lookup = loading();
        let settle = |lookup: &mut Lookup| {
            lookup.poll(&ctx, &campaigns);
            while lookup.wait_for_load() {
                lookup.poll(&ctx, &campaigns);
            }
            assert_eq!(lookup.next, Changed::Nothing, "nothing is left to take in");
        };
        // Hold the first read until after the link press. Only the latest
        // request should open, and a search or closing the panel cancels it.
        let link = card::Destination::of_link(None, "Place 1");
        assert_eq!(
            card::Destination::of_link(None, "Timeline#^dawn|the oath"),
            card::Destination::Timeline("dawn".into()),
            "an event does not wait for the index"
        );
        assert!(
            lookup.open_destination(&link),
            "a link can open before the first read"
        );
        assert!(lookup.drawn());
        let superseded = lookup.link_visit();
        lookup.open_note_link("Place 2", None, &ctx);
        let visit = lookup.link_visit();
        settle(&mut lookup);
        assert_eq!(
            lookup.current_id(),
            Some(ids[2]),
            "open the last requested link"
        );
        assert_eq!(visit.id(), Some(ids[2]), "Back follows the resolved link");
        assert_eq!(superseded.id(), None);
        let mut sibling = loading();
        crate::markdown_view::send_relative_link(
            &ctx,
            "./Place%204.md".into(),
            Some(NoteFile::new(ids[0], &path(0))),
        );
        sibling.open_destination(&crate::markdown_view::take_destination(&ctx).unwrap());
        settle(&mut sibling);
        assert_eq!(
            sibling.current_id(),
            Some(ids[4]),
            "resolve a sibling after loading"
        );
        let mut missing = loading();
        missing.open_note_link("Place", None, &ctx);
        settle(&mut missing);
        assert_eq!(
            missing.take_focus_search(),
            SearchFocus::Keep,
            "keep typing in the note"
        );
        assert_eq!(missing.current_id(), None, "never open a loose match");
        assert_eq!(missing.query(), "Place");
        for close in [false, true] {
            let mut other = loading();
            other.open_destination(&link);
            if close {
                other.close();
            } else {
                other.set_query("Place 3");
            }
            settle(&mut other);
            assert_ne!(other.current_id(), Some(ids[1]), "cancel the pending link");
            assert_eq!(other.drawn(), !close);
            if !close {
                assert_eq!(other.current_id(), Some(ids[3]), "show the new search");
            }
        }
        // The read in flight has finished reading, and its result is held until the test lets
        // it land: a write after this is certain to be newer than what the read holds.
        let hold = |lookup: &mut Lookup| {
            let (tx, held) = mpsc::channel();
            let running = lookup.pending.replace(held).expect("a read runs");
            let result = running.recv().unwrap();
            move || tx.send(result).unwrap()
        };
        let outside = |at: usize, words: &str| {
            std::fs::write(dir.path().join(path(at)), file(at, words)).unwrap();
        };
        let save = |lookup: &mut Lookup, at: usize, words: &str| {
            std::fs::write(dir.path().join(path(at)), file(at, words)).unwrap();
            lookup.files_written(Changed::note(campaign.id, &path(at)));
        };
        let finds = |lookup: &Lookup, word: &str, at: usize| {
            let index = lookup.index().unwrap();
            let world = index.world.binary_search(&index.position(ids[at]).unwrap());
            index
                .world_words
                .holding_phrase(word)
                .contains(&world.unwrap())
        };
        // Two fast saves of two notes: the second arrives while the first is followed.
        save(&mut lookup, 0, "A loud place.");
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        save(&mut lookup, 1, "A bright place.");
        lookup.poll(&ctx, &campaigns);
        assert_eq!(
            lookup.next,
            Changed::note(campaign.id, &path(1)),
            "the second save waits for the first"
        );
        land();
        settle(&mut lookup);
        assert!(finds(&lookup, "loud", 0), "the first save landed");
        assert!(finds(&lookup, "bright", 1), "the second save landed");
        // A sync changes note 3 before the DM saves note 0, and note 4 after the save was read.
        // The patch reads note 0 alone; the next files check follows 3 and 4.
        outside(3, "A windy place, far from the road.");
        save(&mut lookup, 0, "A loud place again.");
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        outside(4, "A misty place, far from the road.");
        land();
        settle(&mut lookup);
        assert!(
            !finds(&lookup, "windy", 3),
            "the patch reads only the saved note"
        );
        lookup.check_files();
        settle(&mut lookup);
        assert!(
            finds(&lookup, "windy", 3),
            "the files check follows a note changed before the patch"
        );
        assert!(
            finds(&lookup, "misty", 4),
            "the files check follows a note changed after the patch read"
        );
        // A save during a full load waits for it, and is followed in the index it makes.
        lookup.refresh();
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        save(&mut lookup, 2, "A cold place.");
        lookup.poll(&ctx, &campaigns);
        assert_eq!(lookup.next, Changed::note(campaign.id, &path(2)));
        land();
        settle(&mut lookup);
        assert!(finds(&lookup, "cold", 2), "the save during the load landed");
        // A first rename after a save must use the changed note.
        let index = lookup.index().unwrap();
        #[cfg(feature = "test-support")]
        assert!(index.link_words.get().is_none());
        assert_eq!(
            index.linking_candidates("cold"),
            [index.position(ids[2]).unwrap()]
        );
        let load = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            tables(&index) == tables(&load),
            "the index after the saves is the one a load of the files makes"
        );
    }

    fn entry_note(id: Uuid, name: &str, world: &str) -> String {
        splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n{world}\n"
            ),
            "",
        )
        .expect("schema-2 fixture")
    }

    #[test]
    fn moved_world_entries_keep_stat_block_place_and_npc_ids() {
        let npc = Uuid::new_v4();
        let place = Uuid::new_v4();
        let block = crate::library::note_text("Guard", "creature", None);
        let block_id = crate::content_workspace::note_id(&block).unwrap();
        let guard = |id, name, body| {
            world_file(
                id,
                name,
                &format!("  type: npc\n  in: {{id: {place}}}\n  creature: {{id: {block_id}}}\n"),
                body,
            )
        };
        let npc_text = guard(npc, "Rook", "Nightwatch at the west gate.");
        let twin = Uuid::new_v4();
        let place_text = entry_note(place, "Watch House", "  type: location");
        let (_dir, campaign) = campaign_with(&[
            ("Rook.md", &npc_text),
            ("Marl.md", &guard(twin, "Marl", "Nightwatch at the pier.")),
            ("Watch House.md", &place_text),
            ("Guard.md", &block),
        ]);
        std::fs::create_dir(campaign.path.join("Moved")).unwrap();
        for file in ["Rook.md", "Watch House.md", "Guard.md"] {
            std::fs::rename(
                campaign.path.join(file),
                campaign.path.join("Moved").join(file),
            )
            .unwrap();
        }
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(npc).unwrap()];
        assert_eq!(item.entry.path, "Moved/Rook.md");
        assert_eq!(index.items[index.place_of(npc).unwrap()].entry.id, place);
        let block_at = index
            .position(block_id)
            .expect("the moved stat block still exists");
        assert_eq!(
            index.position_of(&splat::content::Reference::Id(block_id)),
            Some(block_at)
        );
        let catalogue = crate::content_workspace::Catalogue::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            catalogue
                .resolve_ref(&crate::content_workspace::EntryRef::id(block_id))
                .unwrap(),
            block_id
        );
        assert_eq!(
            item.entry.fields["splat_world"]["creature"]["id"].as_str(),
            Some(block_id.to_string().as_str())
        );
        assert_eq!(
            std::fs::read_to_string(campaign.path.join("Moved/Rook.md")).unwrap(),
            npc_text
        );

        // The two names and previews belong to the NPCs, even though both
        // entries use the same creature. A rename can reorder the catalogue.
        let file = "Moved/Rook.md";
        std::fs::write(
            campaign.path.join(file),
            guard(npc, "Ashven", "Nightwatch at the east gate."),
        )
        .unwrap();
        let next = index.followed(&BTreeSet::from([file.into()])).unwrap();
        for (snapshot, title, excerpt) in [
            (index, "Rook", "Nightwatch at the west gate."),
            (next, "Ashven", "Nightwatch at the east gate."),
        ] {
            let mut lookup = Lookup {
                index: Some(Arc::new(snapshot)),
                ..Default::default()
            };
            lookup.set_query("nightwatch");
            let rows = lookup
                .result_rows()
                .into_iter()
                .enumerate()
                .map(|(at, row)| (lookup.result_file(at).unwrap().id, (row.title, row.line)))
                .collect::<HashMap<_, _>>();
            assert_eq!(
                rows,
                HashMap::from([
                    (npc, (title.to_owned(), Some(excerpt.to_owned()))),
                    (
                        twin,
                        ("Marl".into(), Some("Nightwatch at the pier.".into()))
                    ),
                ]),
                "each NPC has its own preview in each snapshot"
            );
        }
    }

    #[test]
    fn fmt_f1_world_references_use_file_key_id_then_unique_name() {
        let block = crate::library::note_text("Vault Guard", "creature", None);
        let block =
            splat::content::patch_fields(&block, &[("splat_key", Some("pack:guard".into()))])
                .unwrap();
        let block_id = crate::content_workspace::note_id(&block).unwrap();
        let (_dir, campaign) = campaign_with(&[("Moved/Guard.md", &block)]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for reference in [
            "[[Moved/Guard|The Guard]]".into(),
            "pack:guard".into(),
            block_id.to_string(),
            "Vault Guard".into(),
        ] {
            let mut npc = crate::world::note_entry("Rook.md", "Rook", String::new());
            npc.fields.insert(
                "splat_world".into(),
                serde_yaml_ng::from_str(&format!("{{type: npc, creature: '{reference}'}}"))
                    .unwrap(),
            );
            assert_eq!(
                index
                    .world_target(&npc, "creature")
                    .map(|at| index.items[at].entry.id),
                Some(block_id),
                "{reference}"
            );
        }
        let mut npc = crate::world::note_entry("Rook.md", "Rook", String::new());
        npc.fields.insert(
            "splat_world".into(),
            serde_yaml_ng::from_str("{type: npc, creature: '[[Tuogh]]'}").unwrap(),
        );
        assert!(index.world_target(&npc, "creature").is_none());
    }

    #[test]
    fn moved_plain_note_changes_ephemeral_id_but_name_links_still_resolve() {
        let npc = Uuid::new_v4();
        let text = entry_note(npc, "Rook", "  type: npc\n  in: '[[Watch House]]'");
        let (_dir, campaign) =
            campaign_with(&[("Rook.md", &text), ("Watch House.md", "# Watch House\n")]);
        let before = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let old_id = before.items[before.place_of(npc).unwrap()].entry.id;
        std::fs::create_dir(campaign.path.join("Moved")).unwrap();
        std::fs::rename(
            campaign.path.join("Watch House.md"),
            campaign.path.join("Moved/Watch House.md"),
        )
        .unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let place = &index.items[index.place_of(npc).unwrap()].entry;
        assert_ne!(place.id, old_id);
        assert_eq!(place.path, "Moved/Watch House.md");
        let from = NoteFile::of(&index.items[index.position(npc).unwrap()].entry);
        assert!(matches!(
            index.resolve_link("Watch House", Some(&from)),
            Go::Item(..)
        ));
        std::fs::write(campaign.path.join("Watch House.md"), "Second place\n").unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(index.place_choices(npc).len(), 2);
        // A place that waits for a choice needs fixing, but it is not missing.
        assert_eq!(
            world::broken_links(&index.items[index.position(npc).unwrap()], &index),
            [world::LinkProblem::PlaceMatches(2)]
        );
    }

    #[test]
    fn broken_link_count_ignores_resolved_and_ambiguous_links() {
        let (_dir, campaign) = campaign_with(&[("A/Twin.md", "One\n"), ("B/Twin.md", "Two\n")]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            index.broken_link_count(
                "[[Gone]] and [[Twin]] and [[A/Twin]]",
                &NoteFile::new(Uuid::nil(), "Note.md")
            ),
            1
        );
        // A Library save reaches the header before the new Lookup snapshot. When a
        // different note acquires the missing name only its linking source needs a scan.
        use crate::library::{LINKS_CHECKED, Loaded, Note, Owner};
        let id = Uuid::new_v4();
        let target = |name: &str| world_file(id, name, "  type: location\n", "A shop.\n");
        let path = "Shop.md";
        std::fs::write(campaign.path.join(path), target("Bakery")).unwrap();
        let before = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let source = |name: &str| {
            let text = world_file(Uuid::new_v4(), name, "  type: npc\n", "A trader.\n");
            Note::from_entry(
                Entry::parse(&format!("{name}.md"), &text).unwrap(),
                text,
                Owner::Campaign(campaign.clone()),
            )
        };
        let mut library = Loaded::fixture(vec![source("Jane"), source("Sally")]);
        library.refresh_diagnostics();
        assert!(library.broken_link_notes(&before).is_empty());
        library.edit(0, |note| {
            note.entry.as_mut().unwrap().body = "[[MiLl.md#Door]]".into()
        });
        let stale = library
            .issue_rows(Some(&before))
            .links
            .iter()
            .next()
            .unwrap()
            .0;
        let changed = |index: &ContentIndex, words: &str| {
            std::fs::write(campaign.path.join(path), words).unwrap();
            Arc::new(index.followed(&BTreeSet::from([path.to_owned()])).unwrap())
        };
        let body = changed(&before, &format!("{}More words.\n", target("Bakery")));
        LINKS_CHECKED.set(0);
        assert_eq!(library.broken_link_notes(&body), [(0, 1)]);
        assert_eq!(
            LINKS_CHECKED.replace(0),
            0,
            "a body edit keeps the link answers"
        );
        let renamed = changed(&body, &target("Mill"));
        assert!(
            library.broken_link_notes(&renamed).is_empty(),
            "the new name fixed Jane’s link"
        );
        assert_eq!(
            LINKS_CHECKED.replace(0),
            1,
            "only Jane links to the new name"
        );
        assert!(library.issue_note(stale, Some(&renamed)).is_none());
        let back = changed(&renamed, &target("Bakery"));
        assert_eq!(library.broken_link_notes(&back), [(0, 1)]);
        assert_eq!(LINKS_CHECKED.get(), 1, "only Jane lost the link");
    }

    #[test]
    fn campaign_aboleth_copy_has_no_false_broken_links() {
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let mut entry = splat::content::Entry::parse("Creatures/Watch Aboleth.md", source).unwrap();
        entry.id = Uuid::new_v4();
        entry.key = None;
        let (_dir, campaign) = campaign_with(&[]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let from = NoteFile::of(&entry);
        assert_eq!(index.broken_link_count(&entry.body, &from), 0);
        assert_eq!(
            index.broken_link_count("[[../../srd-5.2.1/pages/258|page 258]]", &from),
            0
        );
        assert_eq!(
            index.broken_link_count(&format!("{}\n[[A truly missing note]]", entry.body), &from),
            1
        );
    }

    #[test]
    fn a_note_a_heading_and_past_play_are_all_found() {
        let keep = world_file(
            Uuid::new_v4(),
            "Keep",
            "  type: location\n  aliases: [Iron Door]",
            "## Iron Door\n\nLocked.\n",
        );
        let (_dir, campaign) = campaign_with(&[
            ("Keep.md", &keep),
            (
                "West Bank.md",
                "---\naliases: [Iron Door]\n---\n# West Bank\n",
            ),
            (
                "Gate Mechanics.md",
                "# Gate Mechanics\n\n## Reliability\n\nA failure range of quartz.\n\n## Gate\n\n## Azu\n",
            ),
            (
                "Western Arch.md",
                "---\naliases: [Gate, Azu]\n---\n# Western Arch\n",
            ),
            (
                "Sessions/Session 1.md",
                "---\nsession_id: x\n---\nThe clerk said quartz.\n",
            ),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let names = |query: &str| -> Vec<String> {
            index
                .search(query)
                .into_iter()
                .map(|at| index.items[at].entry.name.clone())
                .collect()
        };
        assert_eq!(names("gate mechanics")[0], "Gate Mechanics");
        assert_eq!(names("reliability")[0], "Reliability");
        let arch = index.position(world::note_id("Western Arch.md")).unwrap();
        for query in ["gate", "azu"] {
            assert_eq!(names(query)[0], "Western Arch");
            let (best, _) = index.search_best(query, 1);
            assert_eq!(best, [arch], "a heading cannot displace an exact alias");
            let found = index.search(query);
            let heading = found
                .iter()
                .find(|&&at| index.items[at].is_heading())
                .unwrap();
            assert!(
                index.items[*heading].name_match(query).is_none(),
                "a heading is no second file"
            );
        }
        // A body match comes after every name match. A session note has its own results.
        assert_eq!(
            names("quartz"),
            ["Gate Mechanics", "Necklace of Prayer Beads", "Wall of Ice"]
        );
        // The link picker finds a session note by its name.
        assert!(
            index
                .search_best("session 1", 8)
                .0
                .iter()
                .any(|&at| index.items[at].note_role() == Some(Role::Session)),
            "the link picker finds the session note"
        );
        let past = WrittenNotes::default();
        for query in ["g", "i", "r", "w"] {
            let (hits, _) = past.find(&index, query);
            assert!(
                hits.iter().eq(past.ranked_hits(&index, query)),
                "aliases and headings for {query}"
            );
        }
        let (hits, _) = WrittenNotes::default().find(&index, "iron door");
        let hits: Vec<_> = hits.iter().collect();
        assert!(
            matches!(hits.as_slice(), [Hit::Entry(a), Hit::Entry(b), Hit::Heading(c, _), ..]
            if index.items[*a].entry.name == "Keep" && index.items[*b].entry.name == "West Bank" && a == c),
            "both exact aliases precede a typed note's matching heading: {hits:?}"
        );
        let hit = index.search("reliability")[0];
        let (note, heading) = index.target_of(hit);
        assert_eq!(index.items[note].entry.name, "Gate Mechanics");
        assert_eq!(heading.as_deref(), Some("Reliability"));
        assert!(
            !index.names_exactly("reliability"),
            "a heading leaves the note name available"
        );
    }

    #[test]
    fn links_resolve_as_obsidian_does_and_do_not_guess() {
        let (_dir, campaign) = campaign_with(&[
            ("Setting.md", "See [[Verori#Culture]] and [[Twin]].\n"),
            ("Powers/Verori.md", "# Verori\n\n## Culture\n"),
            ("A/Twin.md", "One\n"),
            ("B/Twin.md", "Two\n"),
            ("NPCs/Rook.md", "Upper\n"),
            ("NPCs/rook.md", "Lower\n"),
            ("Lore/Gate.md", "Gate\n"),
            ("Lore/Gate.md.md", "Gate twice\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        // A path names its note exactly; another case only when it names one note.
        let path_of = |path: &str| {
            index
                .at_path(path)
                .map(|at| index.items[at].entry.path.clone())
        };
        assert_eq!(path_of("NPCs/Rook.md").as_deref(), Some("NPCs/Rook.md"));
        assert_eq!(path_of("NPCs/rook").as_deref(), Some("NPCs/rook.md"));
        assert_eq!(path_of("npcs/ROOK.md"), None, "two notes match: neither");
        // `Gate.md` and `Gate.md.md`: each path names its own note; another case takes at most
        // one `.md` off.
        assert_eq!(path_of("Lore/Gate.md").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(path_of("Lore/Gate").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(
            path_of("Lore/Gate.md.md").as_deref(),
            Some("Lore/Gate.md.md"),
            "the exact path names the note"
        );
        assert_eq!(
            path_of("lore/gate.md.md").as_deref(),
            Some("Lore/Gate.md.md"),
            "another case takes one .md off, and names one note"
        );
        assert_eq!(path_of("lore/gate").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(
            path_of("powers/verori.md").as_deref(),
            Some("Powers/Verori.md")
        );
        let at = index.position(world::note_id("Setting.md")).unwrap();
        let from = &index.items[at];
        match index.follow("Verori#Culture", from) {
            Go::Item(position, heading) => {
                assert_eq!(index.items[position].entry.path, "Powers/Verori.md");
                assert_eq!(heading.as_deref(), Some("Culture"));
            }
            _ => panic!("the note exists"),
        }
        assert!(matches!(index.follow("powers/verori", from), Go::Item(..)));
        assert!(matches!(index.follow("Twin", from), Go::Many(found, _) if found.len() == 2));
        assert!(matches!(index.follow("A/Twin", from), Go::Item(..)));
        assert!(
            matches!(index.follow("Ashori Deepcut", from), Go::Missing(name) if name == "Ashori Deepcut")
        );
        assert!(matches!(index.follow("Timeline#^t-1", from), Go::Timeline(id) if id == "t-1"));
        assert!(
            matches!(index.follow("#Anywhere", from), Go::Own(Some(heading)) if heading == "Anywhere")
        );
        // Who links to a note is listed on it.
        let verori = index.position(world::note_id("Powers/Verori.md")).unwrap();
        assert_eq!(index.mentions_of(index.items[verori].entry.id), [at]);
    }

    #[test]
    fn link_choices_belong_to_one_source_and_index() {
        let (_dir, campaign) = campaign_with(&[
            ("A/Twin.md", "## 3\n"),
            ("B/Twin.md", "## 3\n"),
            ("A/Room #3.md", "## 3\n"),
            ("B/Room #3.md", "## 3\n"),
            ("Source.md", "[[Room #3]]\n"),
            ("Other.md", "Another note.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let source = &index.items[index.at_path("Source.md").unwrap()];
        let other = &index.items[index.at_path("Other.md").unwrap()];
        let reader = &mut world::Reader::default();
        reader.open_item(source);
        let follow = |reader: &mut world::Reader, words| {
            reader.follow_to(&index, &index.note_link(words, None));
            reader.link_choices()[1]
        };
        let second = follow(reader, "Room #3");
        reader.choose_many(&index, second).unwrap();
        assert_eq!(
            reader.requested_passage(),
            None,
            "a literal # is part of the name"
        );
        let second = follow(reader, "Twin#3");
        reader.choose_many(&index, second).unwrap();
        assert_eq!(
            reader.requested_passage().and_then(world::Passage::heading),
            Some("3"),
            "an explicit heading survives the choice"
        );
        follow(reader, "Room #3");
        reader.open_item(other);
        assert!(
            reader.link_choices().is_empty(),
            "changing the source ends its choice"
        );
        let stale = follow(reader, "Room #3");
        std::fs::write(campaign.path.join("AAA.md"), "An earlier note.").unwrap();
        let added = ContentIndex::load(&[], Some(&campaign)).unwrap();
        reader.refresh_choice(&added);
        assert!(
            reader.link_choices().is_empty(),
            "insertion ends a choice before drawing"
        );
        follow(reader, "Room #3");
        std::fs::remove_file(campaign.path.join("B/Room #3.md")).unwrap();
        let changed = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            reader.choose_many(&changed, stale).is_none(),
            "reload invalidates the old row"
        );
    }

    #[test]
    fn hidden_comments_do_not_supply_search_hits() {
        let (_dir, campaign) = campaign_with(&[(
            "Source.md",
            "The gate.\n\n<!-- vesperbell -->\n%% vesperbell %%\n",
        )]);
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for exposed in [false, true, false] {
            let hits = index.search("vesperbell");
            assert_eq!(
                hits.len(),
                usize::from(exposed),
                "only visible prose matches"
            );
            if exposed {
                assert!(
                    matches!(index.world_excerpt(hits[0], &["vesperbell".to_owned()], ""),
                        Some((_, Some(world::Passage::Excerpt(_, Some(term))))) if term == "vesperbell"),
                    "exposed prose supplies a passage"
                );
            }
            std::fs::write(
                campaign.path.join("Source.md"),
                if exposed {
                    "%% vesperbell %%\n"
                } else {
                    "A vesperbell rang.\n"
                },
            )
            .unwrap();
            index = index
                .followed(&BTreeSet::from(["Source.md".into()]))
                .unwrap();
        }
    }

    #[test]
    fn the_generator_reads_world_notes_and_not_session_notes() {
        let table = |name: &str| {
            format!(
                "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | {name} |\n"
            )
        };
        let session = format!(
            "---\nsession_id: {}\nsession_title: ''\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n{}",
            Uuid::new_v4(),
            table("Session Name")
        );
        let world = table("World Name");
        let (_dir, campaign) = campaign_with(&[
            ("Sessions/Session 1.md", session.as_str()),
            ("NPC Tables.md", world.as_str()),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let tables = index.npc_tables();
        let npc =
            crate::npc_generator::generate(&tables, &mut splat::execution::dice::Random::seeded(1))
                .unwrap();
        assert_eq!(npc.name, "World Name");
        let lookup = || Lookup {
            campaign: Some(campaign.clone()),
            ..Lookup::default()
        };
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        let mut first = lookup();
        first.held.hold(GeneratedCard {
            campaign: campaign.id,
            place: None,
            npc: npc.clone(),
            sources: tables.sources.clone(),
            problems: tables.problems.clone(),
        });
        first.recover(&mut drafts);
        drafts.restart();
        let mut second = lookup();
        second.recover(&mut drafts);
        assert_eq!(second.generated(), Some(&npc));
        assert_eq!(second.generator_facts().0, tables.sources.as_slice());

        // The table moved outside the app. Undo restores the original card's source.
        std::fs::rename(
            campaign.path.join("NPC Tables.md"),
            campaign.path.join("New Tables.md"),
        )
        .unwrap();
        second.index = Some(Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()));
        second.show_card();
        use crate::npc_generator::{Part, Reroll};
        for action in [Reroll::Part(Part::Name), Reroll::All] {
            second.reroll_generated(action);
            assert_eq!(second.generator_facts().0, ["npc-name: New Tables.md"]);
            second.undo_reroll_generated();
            assert_eq!(second.generated(), Some(&npc));
            assert_eq!(second.generator_facts().0, tables.sources.as_slice());
        }
        second.discard_generated();
        second.recover(&mut drafts);
        assert!(drafts.is_empty());

        // Review of PR 355: a link's words and the note it opens agree. A session's name
        // (`Session 1: The Crossing`) shows only on a link that opens that session: by its path,
        // or by its bare stem when no other note has that stem.
        let crossing = format!(
            "---\nsession_id: {}\nsession_title: The Crossing\nsession_date: 2026-01-01\nsession_number: 1\n---\n\nWe crossed.\n",
            Uuid::new_v4()
        );
        let links = "[[Sessions/Session 1]] · [[Notes/Session 1]] · [[Session 1]]\n";
        let words = |index: &ContentIndex| -> Vec<(String, String)> {
            let at = index.position(world::note_id("Links.md")).unwrap();
            let item = &index.items[at];
            world::each_link(links)
                .into_iter()
                .map(|(_, _, target, _)| {
                    let opens = match index.follow(&target, item) {
                        Go::Item(position, _) => index.items[position].entry.path.clone(),
                        _ => String::new(),
                    };
                    let shown = world::link_words(&target, index.session_names());
                    (shown, opens)
                })
                .collect()
        };
        let pair = |shown: &str, opens: &str| (shown.to_owned(), opens.to_owned());
        let (_dir, both) = campaign_with(&[
            ("Sessions/Session 1.md", crossing.as_str()),
            ("Notes/Session 1.md", "A note, not a session.\n"),
            ("Links.md", links),
        ]);
        let index = ContentIndex::load(&[], Some(&both)).unwrap();
        let shown = words(&index);
        assert_eq!(
            shown[..2],
            [
                pair("Session 1: The Crossing", "Sessions/Session 1.md"),
                pair("Notes/Session 1", "Notes/Session 1.md"),
            ]
        );
        // Two notes have the stem: the bare link keeps its own words.
        assert_eq!(shown[2].0, "Session 1");
        // The reader's markdown says the same.
        let body = &index.items[index.position(world::note_id("Links.md")).unwrap()]
            .entry
            .body;
        assert!(body.contains("[Session 1: The Crossing]("), "{body}");
        assert!(body.contains("[Notes/Session 1]("), "{body}");
        let (_dir, one) = campaign_with(&[
            ("Sessions/Session 1.md", crossing.as_str()),
            ("Links.md", links),
        ]);
        let index = ContentIndex::load(&[], Some(&one)).unwrap();
        assert_eq!(
            words(&index)[2],
            pair("Session 1: The Crossing", "Sessions/Session 1.md")
        );
    }

    #[test]
    fn world_entries_form_a_tree_and_name_themselves_in_mentions() {
        let city = Uuid::new_v4();
        let city_note = entry_note(
            city,
            "Ixdoash",
            "  type: location\n  aliases: [Port, Old Port, Dock, Pit]",
        );
        let pit = entry_note(
            Uuid::new_v4(),
            "The Pit",
            &format!("  type: location\n  in: {{id: {city}}}\n  aliases: [Dock]"),
        );
        let gravel = world_file(
            Uuid::new_v4(),
            "Gravel",
            "  type: npc\n  aliases: [Champion]\n  status: alive\n  in: '[[The Pit]]'",
            "He keeps the reliquary.",
        );
        let (_dir, campaign) = campaign_with(&[
            ("Locations/Ixdoash.md", city_note.as_str()),
            ("Locations/The Pit.md", pit.as_str()),
            ("NPCs/Gravel.md", gravel.as_str()),
            (
                "Sessions/Session 1.md",
                "---\nsession_id: x\n---\nThe champion waved.\n",
            ),
            ("Rumours.md", "Talk in the tavern.\n"),
            ("Notes/Old.md", "Old talk.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(index.errors.is_empty(), "{:?}", index.errors);
        let groups = index.world_groups("");
        // Row 35: a note in the campaign folder itself is in the root group (the empty path),
        // never in a folder called `Notes`; a real `Notes` folder is a group of its own.
        let names = |key: &str| -> Vec<&str> {
            groups[&(3, key.to_owned())]
                .iter()
                .map(|&(at, _)| index.items[at].entry.name.as_str())
                .collect()
        };
        assert_eq!(names(""), ["Rumours"]);
        assert_eq!(names("Notes"), ["Old"]);
        let locations = &groups[&(1, "Locations".to_owned())];
        let rows: Vec<_> = locations
            .iter()
            .map(|&(at, depth)| (index.items[at].entry.name.as_str(), depth))
            .collect();
        assert_eq!(rows, [("Ixdoash", 0), ("The Pit", 1)]);
        let at = index.position(city).unwrap();
        let inside = index.inside(&index.items[at].entry);
        assert_eq!(index.items[inside[0]].entry.name, "The Pit");
        let gravel = groups[&(0, "NPCs".to_owned())][0].0;
        let mentions = index.mentions_of(index.items[gravel].entry.id);
        assert_eq!(index.items[mentions[0]].entry.name, "Session 1");
        assert_eq!(index.place_suggestions("").count(), 2);
        assert_eq!(index.place_named("old port").unwrap().id, city);
        assert!(index.place_named("locations/ixdoash").is_none(), "a path");
        assert!(index.place_named("dock").is_none(), "two locations");
        let dock = index.search("type:location dock");
        assert_eq!(dock.len(), 2);
        assert!(
            !index.unique_first(&dock, "dock"),
            "a shared alias needs a choice"
        );
        assert_eq!(index.items[at].matched_alias("pit"), Some("Pit"));
        assert!(
            index.names_exactly("old port"),
            "an alias is an existing name"
        );
        assert_eq!(
            index.search_best("pit", 1).0,
            [at],
            "rank aliases before the link limit"
        );
        assert_eq!(
            index.search("type:location pit"),
            [at, inside[0]],
            "an exact alias beats a word in another title"
        );
        assert!(index.place_named("champion").is_none(), "an NPC");
        assert_eq!(index.place_suggestions("por").collect::<Vec<_>>(), ["Port"]);
        // Search narrows the page, and a whole note's words count.
        assert_eq!(index.world_groups("champion").len(), 1);

        let op = filters::Op::In;
        let found = index.filter_options(op).find("old port", &[]);
        let rows = op.rows(&index, &found, 0..found.len(), "old port");
        assert_eq!(
            rows.iter()
                .map(|row| (
                    row.label.as_str(),
                    row.value.as_str(),
                    row.detail.as_deref()
                ))
                .collect::<Vec<_>>(),
            [("Old Port → Ixdoash", "Ixdoash", None)],
            "an alias offers its owner and inserts the canonical name without a redundant path"
        );
        let mixed = "in:\"Old Port\" TYPE:Npc RELIQUARY";
        assert!(
            index.search(mixed) == [gravel]
                && index.world_groups(mixed)[&(0, "NPCs".into())] == [(gravel, 0)],
            "Lookup and World apply the same nested Place, alias, type and words"
        );
        assert!(
            index.search("in:Ixdoash type:npc missing").is_empty()
                && index.search("in:Ixdoash type:npc type:location").is_empty(),
            "every predicate must match, including repeated types and the free text"
        );
        assert!(
            index.search("mentions:Champion").is_empty(),
            "the session is outside World"
        );

        // A plain note gains a mention by alias and a link to another plain note.
        let path = "Notes/Old.md";
        std::fs::write(
            campaign.path.join(path),
            "The champion spoke.\n\n[[Rumours]]\n",
        )
        .unwrap();
        let edited = index
            .followed(&[path.to_owned()].into_iter().collect())
            .unwrap();
        let old = edited.position(world::note_id(path)).unwrap();
        assert!(
            edited.search("mentions:Gravel mentions:Rumours") == [old]
                && edited.search("mentions:Gravel in:Ixdoash").is_empty(),
            "the edited plain note mentions both targets without acquiring a Place"
        );

        let mut lookup = Lookup {
            campaign: Some(campaign),
            index: Some(Arc::new(edited)),
            ..Default::default()
        };
        lookup.set_query("Pit");
        assert_eq!(
            lookup.current,
            Some(at),
            "the literal alias opens its owner"
        );
        assert_eq!(
            lookup.result_row(0).unwrap().line.as_deref(),
            Some("Alias · Pit")
        );
        assert_eq!(
            lookup.new_name(),
            None,
            "no duplicate creation from an alias"
        );
        lookup.set_query("type:location Dock");
        assert_eq!((lookup.current, lookup.highlighted()), (None, None));
        lookup.close_results();
        assert!(
            lookup.results_shown(),
            "Enter waits for a choice between aliases"
        );
        assert_eq!(lookup.result_count(), 2);
        for row in lookup.result_rows() {
            assert!(row.detail.contains(&format!("Locations/{}.md", row.title)));
            assert_eq!(row.line.as_deref(), Some("Alias · Dock"));
        }
        assert!(lookup.results().open(&mut lookup, 1));
        assert_eq!(lookup.highlighted(), Some(1));
        lookup.set_query(mixed);
        assert!(
            lookup.current == Some(gravel) && lookup.result_row(0).unwrap().terms == ["reliquary"],
            "Lookup opens the match and marks only the free words"
        );
        for query in [
            "in:Dock",
            "in:\"Old Port",
            "type:",
            "mentions:Gravel absent",
        ] {
            lookup.set_query(query);
            assert_eq!(
                (lookup.match_count(), lookup.new_name()),
                (0, None),
                "{query} offers no result and no new title"
            );
        }
    }

    fn flat_note(name: &str, fields: &str, body: &str) -> String {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}",
            Uuid::new_v4()
        )
    }

    #[test]
    fn a_fact_has_one_home_and_shows_on_every_page_it_concerns() {
        let zarel = flat_note(
            "Zarel",
            "splat_type: npc\nsplat_in: '[[The Arena]]'\nsplat_part_of:\n- '[[Arena Guild]]'\n- '[[Nobody]]'",
            "Tiefling. The Games-Master.\n\n- **Look:** Gilded [[Horn Rings|horn rings]], loud and new.\n- **Says:** \"Filed!\"\n\nSee [[Horn Rings]].\n",
        );
        let rings = flat_note("Horn Rings", "splat_type: lore", "Rings on horns.\n");
        let guild = flat_note(
            "Arena Guild",
            "splat_type: faction\nsplat_leader: '[[Zarel]]'",
            "The organizers.\n",
        );
        let arena = flat_note(
            "The Arena",
            "splat_type: location\nsplat_controlled_by: '[[Arena Guild]]'",
            "- A list first.\n",
        );
        let massacre = flat_note(
            "The Massacre",
            "splat_type: event\nsplat_when: about 120 years ago\nsplat_participants: ['[[Rook]]', '[[Rook|The guard]]']",
            "Soldiers fired at [[The Arena]].\n",
        );
        let revolt = flat_note(
            "The Revolt",
            "splat_type: war\nsplat_when: 90 years ago\nsplat_until: 85 years ago",
            "The Arena fell.\n",
        );
        let undated = flat_note("The Feast", "splat_type: event", "At the Arena.\n");
        // The DM wrote these types by hand, in other cases: they are the types above.
        let rook = flat_note(
            "Rook",
            "splat_type: NPC\nsplat_occupation: Lamplighter\ntags: [westgate, Zarel]\nsplat_relationships: ['Mentor of [[Watches/Night Watch|Watch]]']",
            "Keeps the gate.\n",
        );
        let watch = flat_note("Night Watch", "splat_type: City Guard", "Lamps.\n");
        let bells = flat_note("Bell Watch", "splat_type: city  guard", "Bells.\n");
        let (_dir, campaign) = campaign_with(&[
            ("NPCs/Zarel.md", zarel.as_str()),
            ("NPCs/Rook.md", rook.as_str()),
            ("Watches/Night Watch.md", watch.as_str()),
            ("Watches/Bell Watch.md", bells.as_str()),
            ("Lore/Horn Rings.md", rings.as_str()),
            ("Factions/Arena Guild.md", guild.as_str()),
            ("Places/The Arena.md", arena.as_str()),
            ("History/The Revolt.md", revolt.as_str()),
            ("History/The Massacre.md", massacre.as_str()),
            ("History/The Feast.md", undated.as_str()),
            ("Setting.md", "```\n[[Horn Rings]]\n```\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(index.errors.is_empty(), "{:?}", index.errors);
        let named = |name: &str| {
            index
                .items
                .iter()
                .position(|item| item.entry.name == name)
                .unwrap()
        };
        let id = |name: &str| index.items[named(name)].entry.id;
        let names = |positions: &[usize]| -> Vec<String> {
            positions
                .iter()
                .map(|&at| index.items[at].entry.name.clone())
                .collect()
        };

        // Lines: the fact, then the line of links. Code holds no line, only the page.
        let about = index.lines_about(id("Horn Rings"));
        let lines: Vec<_> = about
            .iter()
            .map(|mention| {
                let from = &index.items[mention.source];
                (
                    from.entry.name.as_str(),
                    mention
                        .line
                        .map(|line| (from.lines[line].words(), from.lines[line].bare)),
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                ("Setting", None),
                (
                    "Zarel",
                    Some(("Look: Gilded horn rings, loud and new.".to_owned(), false))
                ),
                ("Zarel", Some(("See Horn Rings.".to_owned(), true))),
            ]
        );
        assert_eq!(
            names(&index.mentions_of(id("Horn Rings"))),
            ["Setting", "Zarel"]
        );
        assert_eq!(
            names(&index.search("mentions:\"Horn Rings\"")),
            ["Setting", "Zarel"],
            "the filter lists each source from World lines once"
        );
        assert_eq!(
            names(&index.search("type:\"CITY guard\"")),
            ["Bell Watch", "Night Watch"],
            "type matches both spellings of this custom type"
        );
        assert_eq!(
            names(&index.search("in:\"The Arena\" mentions:\"Horn Rings\" type:npc")),
            ["Zarel"],
            "all three filters can select a single note without a text query"
        );

        // Summary: the first paragraph, in Lookup rows and under a link.
        let item = &index.items[named("Zarel")];
        assert_eq!(item.summary(), "Tiefling. The Games-Master.");
        assert!(
            item.result_detail()
                .ends_with("· Tiefling. The Games-Master.")
        );
        assert_eq!(index.items[named("The Arena")].summary(), "");

        // Relations: written on the smaller subject, shown from both ends.
        assert_eq!(names(index.members(id("Arena Guild"))), ["Zarel"]);
        let arena = &index.items[named("The Arena")].entry;
        assert!(names(&index.inside(arena)).contains(&"Zarel".to_owned()));
        let groups = index.groups_of(&item.entry);
        assert_eq!(
            groups[0],
            ("Arena Guild".to_owned(), Some(named("Arena Guild")))
        );
        assert_eq!(groups[1], ("Nobody".to_owned(), None));

        // One link per note, with a direction even for a label the DM wrote.
        let connections = |name: &str| {
            world::related::related_facts(&index.items[named(name)], &index)
                .relationships
                .into_iter()
                .map(|page| (page.name, page.detail))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            connections("Zarel"),
            [("Arena Guild".into(), "Leads".into())]
        );
        assert_eq!(
            connections("Arena Guild"),
            [("The Arena".into(), "Controls".into())]
        );
        let role = "Rook · Mentor of Night Watch";
        assert_eq!(connections("Night Watch"), [("Rook".into(), role.into())]);
        assert_eq!(
            connections("Rook"),
            [
                ("Night Watch".into(), role.into()),
                ("The Massacre".into(), "Participated in".into()),
            ]
        );
        assert!(!index.world_checks().alone.contains(&named("Night Watch")));
        assert_eq!(names(index.history_of(id("Rook"))), ["The Massacre"]);
        for word in ["lamplighter", "westgate", "mentor"] {
            assert!(index.search(word).contains(&named("Rook")), "{word}");
            assert!(
                index.world_groups(word)[&(0, "NPCs".into())].contains(&(named("Rook"), 0)),
                "{word}"
            );
        }
        assert_eq!(
            index
                .match_line(named("Rook"), &["lamplighter".into()])
                .as_deref(),
            Some("Occupation · Lamplighter")
        );
        assert!(
            !index.mentions_of(id("Zarel")).contains(&named("Rook")),
            "a tag is not a mention"
        );

        // Events: any dated entry, oldest first, on each page it concerns.
        assert_eq!(
            names(index.history_of(id("The Arena"))),
            ["The Massacre", "The Revolt"]
        );
        let groups = index.world_groups("");
        let history: Vec<usize> = groups[&(2, HISTORY.to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(names(&history), ["The Massacre", "The Revolt"]);
        assert!(groups.contains_key(&(2, "Lore".to_owned())));
        assert!(groups.contains_key(&(2, "Events".to_owned())));
        // `NPC` and `npc` are one type: one group, and both NPCs can join a fight. A type
        // written with two spaces is the type with one.
        let npcs: Vec<usize> = groups[&(0, "NPCs".to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(names(&npcs), ["Rook", "Zarel"], "{groups:?}");
        for npc in ["Rook", "Zarel"] {
            let entry = &index.items[named(npc)].entry;
            assert!(world::fights(entry), "{npc} can join a fight");
            assert_eq!(world::type_label(&world::world_type(entry)), "NPC");
        }
        let watches: Vec<usize> = groups[&(2, "City guards".to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(
            names(&watches),
            ["Bell Watch", "Night Watch"],
            "one group for one type: {groups:?}"
        );

        // Folders belong to the DM: a new entry goes where its type already is.
        assert_eq!(
            index.type_folder(&world::WorldType::LOCATION).as_deref(),
            Some("Places")
        );
        assert_eq!(
            index.type_folder(&world::WorldType::from_words("quest")),
            None
        );
        world::create_entry(&campaign, "Watch House", &crate::world::WorldType::LOCATION).unwrap();
        assert!(campaign.path.join("Places/Watch House.md").exists());
        world::create_entry(
            &campaign,
            "Find the Key",
            &crate::world::WorldType::from_words("quest"),
        )
        .unwrap();
        assert!(campaign.path.join("Quests/Find the Key.md").exists());
    }

    #[test]
    fn a_place_inside_itself_is_reported_and_still_listed() {
        let note = |id: Uuid, name: &str, parent: Uuid| {
            entry_note(
                id,
                name,
                &format!("  type: location\n  in: {{id: {parent}}}"),
            )
        };
        // A and B are each in the other; a chain of rooms leads into the loop, each in the one
        // before. Each note is walked once, whatever the chain's length (#1100). As many notes
        // name a place that no note has: each name is looked for among its own items only.
        let mut walked = Vec::new();
        let mut visited = Vec::new();
        for rooms in [10, 200] {
            let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
            let ids: Vec<Uuid> = (0..rooms).map(|_| Uuid::new_v4()).collect();
            let mut notes = vec![
                ("Locations/A.md".to_owned(), note(a, "A", b)),
                ("Locations/B.md".to_owned(), note(b, "B", a)),
            ];
            for (at, id) in ids.iter().enumerate() {
                let parent = if at == 0 { a } else { ids[at - 1] };
                notes.push((
                    format!("Locations/Room {at}.md"),
                    note(*id, &format!("Room {at}"), parent),
                ));
                notes.push((
                    format!("Locations/Lost {at}.md"),
                    entry_note(
                        Uuid::new_v4(),
                        &format!("Lost {at}"),
                        &format!("  type: location\n  in: '[[Nowhere {at}]]'"),
                    ),
                ));
            }
            let notes: Vec<(&str, &str)> = notes
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&notes);
            let before = PLACES_WALKED.with(std::cell::Cell::get);
            let looked = TARGETS_VISITED_BY_NAME.with(std::cell::Cell::get);
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            walked.push(PLACES_WALKED.with(std::cell::Cell::get) - before);
            visited.push(TARGETS_VISITED_BY_NAME.with(std::cell::Cell::get) - looked);
            // The reader makes the loop's warning once for the note and the index, however
            // many frames draw it.
            let made = LOOP_WORDS_MADE.with(std::cell::Cell::get);
            let mut reader = crate::world::Reader::default();
            let item = &index.items[index.position(a).unwrap()];
            for _ in 0..3 {
                let facts = reader.body_facts(item, &index, Some(&campaign));
                assert!(
                    facts
                        .warnings
                        .iter()
                        .any(|words| words.starts_with("A is in B")),
                    "the reader shows the loop: {:?}",
                    facts.warnings
                );
            }
            assert_eq!(
                LOOP_WORDS_MADE.with(std::cell::Cell::get) - made,
                1,
                "the warning is made once, not in each frame"
            );
            assert!(index.errors.is_empty(), "{:?}", index.errors);
            assert_eq!(
                index.place_loop_words(a).as_deref(),
                Some("A is in B, and B is in A. Change one of them."),
                "each note's warning starts at the note"
            );
            assert_eq!(
                index.place_loop_words(b).as_deref(),
                Some("B is in A, and A is in B. Change one of them.")
            );
            assert!(
                ids.iter().all(|&id| !index.in_place_loop(id)),
                "a room that leads into the loop is not in it"
            );
            assert_eq!(
                index.world_groups("")[&(1, "Locations".to_owned())].len(),
                2 * rooms + 2,
                "the loop, the rooms and the notes with a missing place are all listed"
            );
        }
        // Each note is stepped on once, and a walk that meets one again steps once more.
        assert!(
            walked
                .iter()
                .zip([10, 200])
                .all(|(&walked, rooms)| walked <= 2 * (2 * rooms + 2)),
            "the place check walks each note a bounded number of times: {walked:?}"
        );
        assert!(
            visited
                .iter()
                .zip([10, 200])
                .all(|(&visited, rooms)| visited <= 2 * rooms),
            "a name no note has is looked for among its own items, not among all: {visited:?}"
        );
    }

    #[test]
    fn a_new_name_keeps_the_dms_letters() {
        // iter-21-T-FT1: only the first letter becomes a capital, and only with no capital typed.
        for (typed, name) in [
            ("toll at the old mill", "Toll at the old mill"),
            ("  toll   at the  old mill ", "Toll at the old mill"),
            ("McTavish", "McTavish"),
            ("old McTavish", "old McTavish"),
            ("d’Arcy", "d’Arcy"),
            ("d’arcy", "D’arcy"),
            ("éowyn of rohan", "Éowyn of rohan"),
            ("3 crows inn", "3 crows inn"),
            ("   ", ""),
        ] {
            assert_eq!(typed_name(typed), name, "typed {typed:?}");
        }
        // Round 29 FK9: a typed word that is an entry's name without its kind tag names that
        // entry, so it is no new name.
        for (name, typed, names) in [
            ("Frightened [Condition]", "frightened", true),
            ("Frightened [Condition]", "frightened [condition]", true),
            ("Guard", "guard", true),
            ("Élan", "élan", true),
            ("Élan [Condition]", "élan", true),
            ("Frightened [Condition]", "fright", false),
            ("[Condition]", "condition", false),
            // Words in brackets that are no kind tag are part of the name.
            ("Mara [North]", "mara", false),
            ("Mara [North]", "mara [north]", true),
            ("Prone [Condition]", "prone", true),
            ("Cloud [Area of Effect]", "cloud", true),
        ] {
            assert_eq!(
                exact_names(name).iter().any(|exact| exact == typed),
                names,
                "{name:?} for {typed:?}"
            );
        }
        // The file name, the saved name and the heading are the name the action shows.
        let (_dir, campaign) = campaign_with(&[]);
        let name = typed_name("toll at the old mill");
        let id = world::create_entry(&campaign, &name, &crate::world::WorldType::NPC).unwrap();
        let text = std::fs::read_to_string(campaign.path.join("NPCs/Toll at the old mill.md"))
            .expect("the file is named as the action said");
        let (entries, _) = splat::content::read_directory(&campaign.path).unwrap();
        let entry = entries.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.name, "Toll at the old mill");
        assert!(
            text.contains("\nsplat_name: Toll at the old mill\n"),
            "{text}"
        );
        assert!(text.contains("\n# Toll at the old mill\n"), "{text}");
    }

    #[test]
    fn names_match_whole_words_only() {
        assert!(names_word(
            "The cultist casts Ashfall, using Wisdom",
            "Ashfall"
        ));
        assert!(!names_word("The Ashfallen", "Ashfall"));
        assert!(names_word("casts fire bolt.", "Fire Bolt"));
        assert!(!names_word("anything", ""));
    }

    #[test]
    fn search_ranks_exact_then_prefix_then_word_and_covers_built_in_content() {
        let index = ContentIndex::load(&[], None).unwrap();
        let octopus = index
            .items
            .iter()
            .position(|item| item.entry.name == "Giant Octopus")
            .unwrap();
        let library = crate::library::load(None).unwrap();
        let at = library
            .notes
            .iter()
            .position(|note| note.name() == "Giant Octopus")
            .unwrap();
        for (q, typo) in [("grapple", false), ("ink cloud", false), ("grppled", true)] {
            assert!(
                index.search_typos(q).contains(&(octopus, typo)),
                "Lookup {q}"
            );
            let found = library.index().find(
                &library,
                (crate::library::Scope::All, presentation::Section::All, None),
                q,
                &Default::default(),
            );
            let row = found.row_of(at).expect("Library finds the action");
            assert_eq!(row >= found.typo_from(), typo, "Library {q}");
        }
        assert!(
            index
                .match_line(octopus, &["grapple".into()])
                .unwrap()
                .to_lowercase()
                .contains("grapple")
        );
        assert!(
            !index
                .search_best("grapple", usize::MAX)
                .0
                .contains(&octopus)
        );
        let arrow = index.search("powdered rhubarb leaf")[0];
        assert_eq!(index.items[arrow].entry.name, "Acid Arrow");
        assert!(
            index
                .match_line(arrow, &["rhubarb".into()])
                .unwrap()
                .contains("powdered rhubarb leaf")
        );
        assert!(index.match_line(arrow, &["description".into()]).is_none());
        let mut spells = 0;
        for (at, item) in index.items.iter().enumerate() {
            let Some(spell) = item.entry.spell() else {
                continue;
            };
            let Some(card::Card::Object(card)) = index.card(&index.result_destination(at)) else {
                panic!("missing card for {}", item.entry.name);
            };
            let display = card.spell.as_ref().expect("a spell has a description");
            let words = &*display.description;
            assert!(
                !words.is_empty() && !card.line.is_empty(),
                "{}",
                item.entry.name
            );
            assert_eq!(words, presentation::spell_markdown(spell.description, true));
            assert!(
                card.facts().iter().any(|(name, _)| name == "Range"),
                "{}",
                item.entry.name
            );
            assert!(!words.contains("Original layout:") && !words.contains("<!-- splat:"));
            if item.entry.name == "Prestidigitation" {
                assert!(card.line.starts_with("You create a magical effect"));
                assert!(card.facts().contains(&("Components".into(), "V, S".into())));
                for effect in [
                    "Sensory Effect",
                    "Fire Play",
                    "Clean or Soil",
                    "Minor Sensation",
                    "Magic Mark",
                    "Minor Creation",
                ] {
                    assert!(words.contains(effect), "{effect}");
                }
                assert!(words.ends_with("has no monetary worth."));
            }
            spells += 1;
        }
        assert_eq!(spells, 339);
        let results = index.search("fireball");
        assert_eq!(index.items[results[0]].entry.name, "Fireball");
        let fireball = index.match_line(results[0], &["fireball".into()]);
        let goblin = index.match_line(index.search("goblin warrior")[0], &["goblin".into()]);
        assert!(
            fireball.is_none()
                && goblin
                    .as_deref()
                    .is_some_and(|line| line.contains("goblin takes")),
            "show the creature’s action and leave a title-only match quiet: {fireball:?}, {goblin:?}"
        );
        let wolves = index.search("wolf");
        assert_eq!(index.items[wolves[0]].entry.name, "Wolf");
        assert!(wolves.len() > 1);
        // M3, mixed kinds: a creature ranks in the one creature order (a word and a name that
        // only holds the search are one tier), every other kind keeps its word tiers, and
        // results of one tier sort by origin (the campaign's first) and then by name.
        let creature = |name: &str| {
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{}}\n",
                    Uuid::new_v4()
                ),
                "",
            )
            .expect("schema-2 fixture")
        };
        let (_dir, campaign) = campaign_with(&[
            ("Creatures/Ashwolf.md", &creature("Ashwolf")),
            ("Bad Wolf.md", "# Bad Wolf\n\nA story.\n"),
            ("Werewolf Lore.md", "# Werewolf Lore\n\nSilver.\n"),
        ]);
        // A package that the campaign does not use, for `unused_creatures`: five names that hold
        // `fenstalker` sort before the exact name.
        let fens = tempfile::tempdir().unwrap();
        let book = Uuid::new_v4();
        std::fs::write(
            fens.path().join("Module.md"),
            splat::content::formats::fixture(
                "Module.md",
                &format!(
                    "splat_id: {book}\nsplat_kind: package\nsplat_name: Fen Book\nsplat_namespace: fen_book\n"
                ),
                "\n# Fen Book\n",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        std::fs::create_dir(fens.path().join("Creatures")).unwrap();
        for name in [
            "Ancient Fenstalker",
            "Bog Fenstalker",
            "Cave Fenstalker",
            "Dread Fenstalker",
            "Elder Fenstalker",
            "Fenstalker",
        ] {
            std::fs::write(
                fens.path().join(format!("Creatures/{name}.md")),
                creature(name),
            )
            .unwrap();
        }
        let modules = [Module {
            id: book,
            name: "Fen Book".into(),
            path: fens.path().to_owned(),
        }];
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        let kinds: Vec<(&str, &str)> = index
            .search("wolf")
            .into_iter()
            .map(|at| &index.items[at].entry)
            .map(|entry| (entry.name.as_str(), entry.kind.as_str()))
            .filter(|(name, _)| {
                [
                    "Wolf",
                    "Ashwolf",
                    "Bad Wolf",
                    "Dire Wolf",
                    "Werewolf",
                    "Winter Wolf",
                    "Werewolf Lore",
                ]
                .contains(name)
            })
            .collect();
        let names: Vec<&str> = kinds.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                // The exact name.
                "Wolf",
                // One tier: the campaign's creature that holds the search inside a word, and its
                // note that holds it as a word, by name; then the book's creatures, by name.
                "Ashwolf",
                "Bad Wolf",
                "Dire Wolf",
                "Werewolf",
                "Winter Wolf",
                // A note's name that holds the search inside a word keeps its later tier.
                "Werewolf Lore",
            ],
            "{kinds:?}"
        );
        assert_ne!(
            kinds[1].1, kinds[2].1,
            "the tie is between two kinds: {kinds:?}"
        );
        // F1 (review of PR 450): the encounter search's `Use it` offers an unused package's
        // creatures in the same order, ranked before it takes five, so the exact name is first
        // also after five names that hold it. The campaign's own Ashwolf is in use, never offered.
        let unused = |query: &str| -> Vec<String> {
            index
                .unused_creatures(query)
                .into_iter()
                .map(|(_, _, name, _)| name)
                .collect()
        };
        assert_eq!(
            unused("fenstalker"),
            [
                "Fenstalker",
                "Ancient Fenstalker",
                "Bog Fenstalker",
                "Cave Fenstalker",
                "Dread Fenstalker",
            ]
        );
        assert_eq!(
            unused("wolf"),
            [
                "Wolf",
                "Dire Wolf",
                "Giant Wolf Spider",
                "Werewolf",
                "Winter Wolf"
            ]
        );
        // P2 of the review of PR 450: the encounter search keeps its five for its view. A
        // repaint with the same words and the same index visits no name; new words rank again,
        // as typed only (no typo compared); another load of the index ranks again.
        let names = || UNUSED_NAMES.get();
        let typos = crate::matching::typo_checks;
        let ctx = StateContext::new();
        let view = "search";
        let kept = |index: &ContentIndex, query: &str| {
            index
                .unused_creatures_kept(&ctx, view, query)
                .iter()
                .map(|(_, _, name, _)| name.clone())
                .collect::<Vec<_>>()
        };
        assert!(kept(&index, "fenstalker").contains(&"Fenstalker".to_owned()));
        let (visited, compared) = (names(), typos());
        for _ in 0..5 {
            kept(&index, "fenstalker");
        }
        assert_eq!(names(), visited, "an unchanged repaint visits no name");
        let wolves = kept(&index, "wolf");
        assert!(names() > visited, "new words rank again");
        assert_eq!(typos(), compared, "as typed only: no typo is compared");
        assert!(wolves.contains(&"Winter Wolf".to_owned()));
        let visited = names();
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        kept(&index, "wolf");
        assert!(names() > visited, "another load of the index ranks again");
    }
    #[test]
    fn words_find_a_name_in_any_order_and_with_a_typo() {
        let index = ContentIndex::load(&[], None).unwrap();
        let first = |query: &str| index.items[index.search(query)[0]].entry.name.clone();
        let potion = first("potion of healing");
        assert!(potion.starts_with("Potion of Healing"), "{potion}");
        for query in ["healing potion", "potion healing", "potoin of healng"] {
            assert_eq!(first(query), potion, "{query}");
        }
        assert!(
            index
                .search("healing")
                .into_iter()
                .any(|at| index.items[at].entry.name == potion)
        );
        // A typo comes after every name that has the word as typed.
        let fire = index.search("fire");
        let typo = fire
            .iter()
            .position(|&at| !index.items[at].lower.contains("fire"))
            .unwrap_or(fire.len());
        assert!(
            fire[typo..]
                .iter()
                .all(|&at| !index.items[at].lower.contains("fire"))
        );
    }

    #[test]
    fn what_the_dm_wrote_ranks_as_typed_before_a_typo() {
        let written = |title: &str, text: &str| Written {
            title: title.into(),
            detail: String::new(),
            text: text.into(),
            place: WrittenIn::Event(String::new()),
        };
        let mut lookup = Lookup {
            index: Some(Arc::new(index_of(vec![note_item(
                "Road",
                "Lanterns burn here.",
            )]))),
            ..Default::default()
        };
        lookup.set_written(vec![written("Lanterns", "[[hidden-token|Harbour Watch]]")]);
        lookup.set_query("lanterns");
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "the exact event title wins"
        );
        lookup.set_query("hidden-token");
        assert_eq!(lookup.match_count(), 0);
        lookup.set_query("harbour");
        assert_eq!(lookup.match_count(), 1);
        let earlier = lookup.written.clone();
        assert!(lookup.replace_written(vec![written("Beacon", "West gate")]));
        lookup.refresh_matches();
        assert_eq!(lookup.match_count(), 0, "the replaced words left the index");
        lookup.set_query("beacon");
        assert_eq!(lookup.match_count(), 1);
        lookup.set_query("west gate");
        let mut previous = Lookup {
            index: lookup.index(),
            written: earlier,
            ..Default::default()
        };
        previous.set_query("harbour");
        for (panel, title, line) in [
            (&previous, "Lanterns", "Harbour Watch"),
            (&lookup, "Beacon", "West gate"),
        ] {
            let row = panel.result_row(0).unwrap();
            assert_eq!(
                (row.title.as_str(), row.line.as_deref()),
                (title, Some(line)),
                "a written hit and preview share one revision"
            );
        }
        let before = lookup.results();
        lookup.replace_written(vec![written("Beacon", "West gate")]);
        assert!(
            before.open(&mut lookup, 0),
            "unchanged words keep their result"
        );
        let open = lookup.reader_target().unwrap();
        let mut session = written("Beacon", "Another watch");
        session.place = WrittenIn::Session(Uuid::from_u128(9));
        lookup.set_written(vec![session, written("Beacon", "West gate")]);
        lookup.press_open(&open, None);
        assert_eq!(
            lookup.open_written.take(),
            Some((WrittenIn::Event(String::new()), None)),
            "the press follows the event past a namesake"
        );
        lookup.set_query("another watch");
        lookup.press_open(&open, None);
        assert_eq!(
            lookup.open_written, None,
            "an old reader button cannot open a different note"
        );
        let notes = WrittenSearches::new(&[
            written("Session 3", "The smuglers paid."),
            written("Session 2", "Smugglers hid at the mill."),
            written("Smugglers at the mill", ""),
            written("Mill smugglers", ""),
        ]);
        assert_eq!(
            search_written(&notes, "smugglers"),
            [(2, false), (3, false), (1, false), (0, true)]
        );
        assert_eq!(
            search_written(&notes, "mill smugglers"),
            [(3, false), (2, false), (1, false)]
        );
    }

    /// A small generator, so a generated library is the same on each run.
    struct Seed(u64);

    impl Seed {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % below
        }

        fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
            from[self.next(from.len())]
        }
    }

    /// A World note in memory, as the index keeps one: for a library of any size without files.
    fn note_item(name: &str, body: &str) -> Item {
        let lower = name.to_lowercase();
        let lower_body = body.to_lowercase();
        Item {
            entry: world::note_entry(&format!("{name}.md"), name, body.to_owned()),
            lower,
            subtitle: String::new(),
            owner: String::new(),
            private: true,
            section: presentation::Section::World,
            builtin: None,
            from_sheet: false,
            source: Source::Note(Role::World, None),
            duplicate_identity: false,
            mention_end: lower_body.len(),
            lower_body,
            lines: Vec::new(),
            source_text: None,
            reminders: Vec::new(),
            revision: design::memo::Revised::new(()).revision(),
            reading: std::sync::OnceLock::new(),
            card: std::sync::OnceLock::new(),
            properties: None,
            outline: Default::default(),
        }
    }

    /// A package's entry in memory: an item of Lookup, not of the World list.
    fn entry_item(name: &str, body: &str) -> Item {
        let mut item = note_item(name, body);
        item.source = Source::Entry;
        item.entry.kind = "creature".into();
        item.private = false;
        item
    }

    /// An index of `items` alone, with the search's index made as a load makes it.
    fn index_of(items: Vec<Item>) -> ContentIndex {
        let mut index = ContentIndex {
            items: items.into_iter().map(Arc::new).collect(),
            ..Default::default()
        };
        index.world = Arc::new(
            (0..index.items.len())
                .filter(|&at| index.items[at].in_world())
                .collect(),
        );
        index.index_words();
        index
    }

    #[test]
    fn a_result_shows_the_readable_table_row() {
        let index = index_of(vec![entry_item(
            "Forest",
            "# Forest\n\n<!-- secret\nWolf -->\n\n%% Wolf %%\n\n\
             %%\n## Wolf secret\nHidden words.\n%%\n\n\
             | Roll | Visitor |\n| --- | --- |\n| 4 | **Wolf** |\n\n\
             > [!note]- Splat data (edit in Splat)\n> reason: import\n\n\
             ## Generated\n\n<!-- splat:rolls key=forest dice=1d6 -->\n\nImport record.\n",
        )]);
        assert_eq!(
            (
                index.match_line(0, &["wolf".into()]),
                index.match_line(0, &["import".into()])
            ),
            (Some("4 · Wolf".into()), None)
        );
    }

    /// #1016: the indexed search gives every query the list that ranking every item gives, in
    /// the same order: the built-in content and a generated campaign, for queries of each kind
    /// the ranking knows (a whole name, its start, a word, letters inside a word, words in any
    /// order, a typo in a name or in a note's words, a phrase of a note, marks, a section's
    /// name, one or two letters). The found notes' search is held to its own the same way.
    #[test]
    fn the_indexed_search_finds_what_ranking_every_item_finds() {
        const WORDS: [&str; 24] = [
            "harbor",
            "smugglers",
            "mill",
            "the",
            "of",
            "wolf",
            "werewolf",
            "winter",
            "Ashen",
            "keep",
            "river-gate",
            "(old)",
            "tower",
            "crossing",
            "fire",
            "fireball",
            "Æther",
            "café",
            "x-ray",
            "bridge",
            "salt",
            "storm",
            "wolves",
            "a",
        ];
        let mut seed = Seed(1016);
        let phrase = |seed: &mut Seed, words: usize| -> String {
            (0..words)
                .map(|_| seed.pick(&WORDS))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut notes = Vec::new();
        for at in 0..160 {
            let words = 1 + seed.next(3);
            let name = format!("{} {at}", phrase(&mut seed, words));
            let body = (0..4)
                .map(|_| phrase(&mut seed, 6))
                .collect::<Vec<_>>()
                .join(". ");
            notes.push((
                format!("{}.md", name.replace(['(', ')'], "")),
                format!("# {name}\n\n{body}\n"),
            ));
        }
        let paths: Vec<(&str, &str)> = notes
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let (_dir, campaign) = campaign_with(&paths);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut queries: Vec<String> = [
            "",
            "a",
            "w",
            "wo",
            "wolf",
            "Wolf",
            "werewolf",
            "olf",
            "wolf winter",
            "wintr wolf",
            "fireball",
            "fire ball",
            "firebal",
            "potion of healing",
            "healing potion",
            "potoin of healng",
            "the",
            "of the",
            "dragon a",
            "smugglers hide",
            "smuglers",
            "harbor smugglers",
            "-",
            "(",
            "(old",
            "river-",
            "-gate",
            "x-ray",
            "æther",
            "cafe",
            "café",
            "spells",
            "creatures",
            "rules",
            "world",
            "zzzz",
            "  ",
            "harbor 12",
            "12",
        ]
        .iter()
        .map(|query| (*query).to_owned())
        .collect();
        for _ in 0..60 {
            let item = &index.items[seed.next(index.items.len())];
            let name = item.lower.clone();
            let chars: Vec<char> = name.chars().collect();
            let from = seed.next(chars.len().max(1));
            let to = (from + 1 + seed.next(6)).min(chars.len());
            queries.push(name.clone());
            queries.push(chars[from..to].iter().collect());
            queries.push(chars[..to].iter().collect());
            // One letter swapped with the next: a typo.
            let mut typo = chars.clone();
            if typo.len() > 2 {
                let at = from.min(typo.len() - 2);
                typo.swap(at, at + 1);
            }
            queries.push(typo.iter().collect());
            let mut words: Vec<_> = matching::words(&item.lower_body).collect();
            words.sort_unstable();
            words.dedup();
            if let Some(word) = words.get(seed.next(words.len().max(1))) {
                queries.push(format!("{word} {}", name.split(' ').next().unwrap_or("")));
            }
        }
        let mut found = 0;
        let prose: Vec<_> = index
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.source == Source::Entry
                    && !matches!(
                        item.entry.kind.as_str(),
                        "world" | "package" | "campaign" | "reference"
                    )
            })
            .map(|(at, item)| (at, crate::body_search::prose(&item.entry).to_lowercase()))
            .collect();
        for query in &queries {
            let every = index.search_typos_every(query, &prose);
            assert_eq!(index.search_typos(query), every, "the query {query:?}");
            found += every.len();
        }
        assert!(found > 1_000, "the queries find something: {found}");
        // The World page's list reads the same index for its words.
        for query in &queries {
            let query = query.trim().to_lowercase();
            assert_eq!(
                index.world_groups(&query),
                index.world_groups_every(&query, &creature_filter::Filter::default()),
                "the World list for {query:?}"
            );
        }
        let written: Vec<Written> = (0..200)
            .map(|at| Written {
                title: format!("Session {at}: {}", phrase(&mut seed, 2)),
                detail: String::new(),
                text: phrase(&mut seed, 30).into(),
                place: WrittenIn::Event(at.to_string()),
            })
            .collect();
        let mut panel = Lookup::default();
        panel.set_written(written.clone());
        let mut changed = written[0].clone();
        changed.title = "A".into();
        changed.text = "No sailors".into();
        for round in 0..2 {
            if round == 1 {
                assert!(panel.replace_written(vec![changed.clone()]));
            }
            for key in ('a'..='z').chain('0'..='9') {
                let query = key.to_string();
                let expected = panel.written.ranked_hits(&index, &query);
                let before = RANKED.get();
                let (hits, _) = panel.written.find(&index, &query);
                assert!(
                    hits.iter().eq(expected),
                    "same hits for {query} including positions and rank"
                );
                assert_eq!(before, RANKED.get(), "no reranking for {query}");
            }
        }
        let written = WrittenSearches::new(&written);
        for query in &queries {
            assert_eq!(
                search_written(&written, query),
                search_written_every(&written, query),
                "the found notes for {query:?}"
            );
        }
    }

    /// #1016, #979: a search ranks only what its words can match. Libraries of one size and of
    /// the design size (100,000 notes; 1,500 sessions and 30,000 timeline events for the found
    /// notes) that differ only in notes the words do not match rank the same results, and no
    /// more: Lookup's search, the found notes' search, and the World page's list.
    #[test]
    fn a_search_ranks_only_what_its_words_can_match() {
        const OTHER: [&str; 8] = ["qzv", "kjx", "vvq", "zkk", "jqqz", "xvk", "qqjj", "zxv"];
        let ranked = |query: &str, search: &dyn Fn(&str) -> usize| {
            let before = RANKED.get();
            let found = search(query);
            (RANKED.get() - before, found)
        };
        let mut counts = Vec::new();
        for (notes, written) in [(1_000, 300), (100_000, 31_500)] {
            let mut seed = Seed(979);
            let other = |seed: &mut Seed| {
                format!(
                    "{}{} {}",
                    seed.pick(&OTHER),
                    seed.next(100),
                    seed.pick(&OTHER)
                )
            };
            // The World list stays at ten notes; only the package entries grow, and every one
            // has a word the World search below also has (`wheel`).
            let mut items: Vec<Item> = (0..notes)
                .map(|_| entry_item(&format!("{} wheel", other(&mut seed)), &other(&mut seed)))
                .collect();
            items.extend((0..6).map(|_| note_item(&other(&mut seed), &other(&mut seed))));
            items.push(note_item("Wheelwright Yard", "Spokes."));
            items.push(note_item("Harbor of Smugglers", "Salt and rope."));
            items.push(note_item("Old Mill", "The smugglers hide here."));
            items.push(note_item("Market", "Smuglers sell here."));
            items.sort_by_cached_key(Item::name_order);
            let index = index_of(items);
            // Link completion needs just the first eight names even when the
            // first letters occur throughout the library. Keep its total exact.
            for query in ["q", "qz", "qzv"] {
                let all = index.search(query);
                let before = RANKED.get();
                let (hits, total) = index.search_best(query, 8);
                let examined = RANKED.get() - before;
                assert!(all.len() > 8);
                assert_eq!(hits, &all[..8], "{query}: the same first eight");
                assert_eq!(total, all.len(), "{query}: include prose matches");
                assert!(
                    examined <= 8,
                    "{query}: ranked {examined} rows for eight names"
                );
            }
            let mut list: Vec<Written> = (0..written)
                .map(|at| Written {
                    title: other(&mut seed),
                    detail: String::new(),
                    text: other(&mut seed).into(),
                    place: WrittenIn::Event(at.to_string()),
                })
                .collect();
            list.push(Written {
                title: "Session 4".into(),
                detail: String::new(),
                text: "The smugglers paid at the mill.".into(),
                place: WrittenIn::Event(String::new()),
            });
            let written = WrittenSearches::new(&list);
            let mut row = Vec::new();
            for query in [
                "smugglers",
                "smuglers",
                "mill",
                "harb",
                "smugglers hide",
                "ill",
            ] {
                let (count, results) = ranked(query, &|query| index.search(query).len());
                assert!(results > 0, "{query:?} finds the notes that have it");
                // The note editor's link picker: the same matches ranked, all counted, and only
                // its best kept, in the search's order.
                let (best_count, all) = ranked(query, &|query| index.search_best(query, 2).1);
                assert_eq!(
                    (best_count, all),
                    (count, results),
                    "{query:?}: the link picker's search ranks the same matches"
                );
                assert_eq!(
                    index.search_best(query, 2).0,
                    index.search(query).into_iter().take(2).collect::<Vec<_>>(),
                    "{query:?}: the link picker keeps the best, in order"
                );
                let (listed, groups) = ranked(query, &|query| {
                    index.world_groups(query).values().map(Vec::len).sum()
                });
                assert!(
                    listed <= 3,
                    "{query:?}: the World list reads its matches only: {listed}"
                );
                let (written_count, written_results) =
                    ranked(query, &|query| search_written(&written, query).len());
                row.push((
                    query,
                    count,
                    results,
                    written_count,
                    written_results,
                    groups,
                ));
            }
            // The World list reads the World notes only: an empty search reads its ten, and a
            // word that every package entry has reads the one World note that has it.
            for (search, most) in [("", 10), ("wheel", 1)] {
                let (listed, _) = ranked(search, &|search| {
                    index.world_groups(search).values().map(Vec::len).sum()
                });
                assert_eq!(
                    listed, most,
                    "{search:?}: the World list reads World notes only"
                );
            }
            if notes == 100_000 {
                let mut panel = Lookup {
                    index: Some(Arc::new(index)),
                    search_context: Some(StateContext::new()),
                    files_checked: true,
                    ..Default::default()
                };
                list.last_mut().unwrap().text = "The old mill".into();
                panel.set_written(list);
                assert!(panel.written.search.get().is_none());
                panel.prepare_written(&StateContext::new());
                panel.open_results();
                panel.set_query("q");
                assert!(panel.search_pending());
                let mut changed = panel.written[0].clone();
                changed.title = "Q".to_owned();
                assert!(panel.replace_written(vec![changed]));
                panel
                    .preparing_written
                    .take()
                    .expect("index past play before typing")
                    .recv()
                    .unwrap();
                panel.wait_for_load();
                panel.finish_search();
                assert!(panel.written.search.get().is_some());
                assert_eq!(
                    panel.reading_written,
                    Some(0),
                    "the pending query followed the new title"
                );
                let panel_view::search_words::SearchState::Ready(matches) = &panel.query.state
                else {
                    panic!("first query finished")
                };
                assert!(matches.hits.len() > 10_000);
                assert!(
                    matches.hits.iter().eq(panel
                        .written
                        .ranked_hits(panel.index.as_deref().unwrap(), "q"))
                );
                assert_eq!(
                    matches.ranked, 0,
                    "even on the worker the first letter uses indexed rows"
                );
                let last = matches.hits.len() - 1;
                assert_eq!(
                    matches
                        .hits
                        .position(&matches.source.index, matches.hits.get(last).unwrap()),
                    Some(last),
                    "restore the last indexed row"
                );
                panel.show_all_results();
                assert!(panel.result_row(panel.match_count() - 1).is_some());
                panel.set_query("wheel");
                panel.set_query("old mill");
                panel.set_written(Vec::new());
                assert!(panel.busy());
                assert!(
                    !panel.results_shown(),
                    "the pending search is not an empty result"
                );
                assert!(panel.search_pending());
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.match_count(),
                    1,
                    "the earlier session result was discarded"
                );
                let at = panel.current.unwrap();
                assert_eq!(
                    panel.index.as_ref().unwrap().items[at].entry.name,
                    "Old Mill"
                );
                panel.set_query("wheel");
                panel.accept_search();
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    (
                        panel.match_count() > 1,
                        panel.results_shown(),
                        panel.take_focus_search()
                    ),
                    (true, false, SearchFocus::Reader),
                    "Enter waits for the new reader and folds the matching rows"
                );
                panel.set_query("old mill");
                panel.accept_search();
                panel.set_query("smugglers");
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    (panel.results_shown(), panel.take_focus_search()),
                    (true, SearchFocus::Keep),
                    "replacement cancels Enter"
                );
                panel.set_query("old mill");
                panel.accept_search();
                assert!(panel.cancel_accept());
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.take_focus_search(),
                    SearchFocus::Keep,
                    "Escape cancels Enter"
                );
                panel.set_query("wheel");
                assert!(panel.search_pending() && !panel.results_shown());
                panel.navigate(at + 1);
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(panel.current, Some(at + 1));
                assert!(panel.match_count() > 0);
                // A file refresh while a query is pending replaces the positions
                // but must still open the best match in the new snapshot.
                panel.set_query("old mill");
                panel.index = Some(Arc::new(panel.index.as_ref().unwrap().copy_for_change()));
                panel.finish_search();
                assert!(panel.busy(), "the pending query follows a file refresh");
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(panel.current, Some(at));
                panel.set_query("zzzxqnomatch");
                panel.accept_search();
                assert!(panel.search_pending());
                panel.show();
                panel.close();
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.current,
                    Some(at),
                    "a closed search cannot move the reader"
                );
                panel.set_query("mill");
                panel.clear_search();
                assert!(!panel.busy());
                panel.finish_search();
                assert!(panel.current.is_none());
                panel.set_query("zzzxqnomatch");
                panel.accept_search();
                panel.wait_for_load();
                panel.finish_search();
                assert!(panel.results_shown() && panel.match_count() == 0);
                assert!(!panel.search_pending());
            }
            counts.push(row);
        }
        for (
            (query, small, results, w_small, w_results, groups),
            (_, big, big_results, w_big, w_big_results, big_groups),
        ) in counts[0].iter().zip(&counts[1])
        {
            assert_eq!(
                (big, big_results, w_big, w_big_results, big_groups),
                (small, results, w_small, w_results, groups),
                "{query:?}: notes its words do not match cost nothing more"
            );
            assert!(
                *small <= 3 && *w_small <= 1,
                "{query:?} ranks its matches only: {small}, {w_small}"
            );
        }
        // The World list's filter reads only the notes of its narrowest fact, and its choices
        // come from the facts' index: lists of 100 and of 20,000 World notes that differ only in
        // notes of another type, each with a tag of its own, read the same three notes, alone
        // and with a search, and look up the same fact values. A status in three spellings is one
        // value.
        let mut reads = Vec::new();
        let mut values_read = Vec::new();
        let with = |mut item: Item, status: Option<&str>, tag: String| {
            use serde_yaml_ng::{Mapping, Value};
            let mut world = Mapping::new();
            world.insert(
                "type".into(),
                crate::world::world_type(&item.entry).as_str().into(),
            );
            if let Some(status) = status {
                world.insert("status".into(), status.into());
            }
            let mut fields = Mapping::new();
            fields.insert("splat_world".into(), world.into());
            fields.insert("tags".into(), vec![Value::from(tag)].into());
            item.entry.fields = fields.into();
            item
        };
        for others in [100, 20_000] {
            let mut items: Vec<Item> = (0..others)
                .map(|at| {
                    let item = typed_item(&format!("Banner {at}"), "Keeps the gate.", "faction");
                    with(item, None, format!("banner-{at}"))
                })
                .collect();
            items.extend((0..3).map(|at| {
                let item = typed_item(&format!("Guard {at}"), "Keeps the gate.", "npc");
                let status = ["Missing", "missing ", "MISSING"][at];
                with(item, Some(status), "guard".to_owned())
            }));
            let index = index_of(items);
            let mut filter = creature_filter::Filter::default();
            filter.toggle(creature_filter::Facet::WorldType, "NPC");
            filter.toggle(creature_filter::Facet::WorldTag, "Guard");
            let looked_up = || creature_filter::FACT_VALUES_READ.with(std::cell::Cell::get);
            let from = looked_up();
            assert_eq!(
                ranked("type:npc gate", &|query| index.search(query).len()),
                (3, 3),
                "a typed filter reads only the three guards, even for a word every note contains"
            );
            let mut row = Vec::new();
            for search in ["", "gate"] {
                let (read, found) = ranked(search, &|search| {
                    index
                        .world_groups_filtered(search, &filter)
                        .values()
                        .map(Vec::len)
                        .sum()
                });
                assert_eq!(found, 3, "{search:?}: the filter keeps the three guards");
                assert_eq!(
                    index.world_groups_filtered(search, &filter),
                    index.world_groups_every(search, &filter),
                    "{search:?}: the indexed filter finds what reading every note finds"
                );
                row.push(read);
            }
            assert_eq!(
                index.world_choices()[&creature_filter::Facet::WorldType],
                [("Faction".to_owned(), others), ("NPC".to_owned(), 3)],
                "the choices count each type's notes"
            );
            assert_eq!(
                *index.world_choices(),
                creature_filter::choices(&index.world_facets),
                "the index's choices are those of every note's facts"
            );
            values_read.push(looked_up() - from);
            assert_eq!(
                index.world_choices()[&creature_filter::Facet::WorldStatus],
                [("Missing".to_owned(), 3)],
                "one status in three spellings is one choice"
            );
            let mut missing = creature_filter::Filter::default();
            missing.toggle(creature_filter::Facet::WorldStatus, "Missing");
            assert_eq!(
                index
                    .world_groups_filtered("", &missing)
                    .values()
                    .map(Vec::len)
                    .sum::<usize>(),
                3,
                "the one status keeps the three guards"
            );
            reads.push(row);
        }
        assert_eq!(
            values_read[0], values_read[1],
            "a chosen value is looked up, not found in a walk of every value: {values_read:?}"
        );
        assert_eq!(
            reads[0], reads[1],
            "notes of another type cost nothing more"
        );
        assert!(
            reads[0].iter().all(|&read| read == 3),
            "the filter reads its three notes: {reads:?}"
        );
    }

    /// A World entry of type `kind` in memory, as the World list reads one.
    fn typed_item(name: &str, body: &str, kind: &str) -> Item {
        let mut item = note_item(name, body);
        item.entry.kind = "world".into();
        let mut world = serde_yaml_ng::Mapping::new();
        world.insert("type".into(), kind.into());
        let mut fields = serde_yaml_ng::Mapping::new();
        fields.insert("splat_world".into(), world.into());
        item.entry.fields = fields.into();
        item
    }

    #[test]
    fn plain_properties_follow_the_front_matter() {
        use world::properties::PARSED;
        let path = "Pier.md";
        let (_dir, campaign) = campaign_with(&[(path, "---\ntags: [old]\n---\nPort.\n")]);
        let start = PARSED.get();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let read = |index: &ContentIndex| {
            let item = &index.items[index.at_path(path).unwrap()];
            item.properties()
                .map(|properties| properties.rows().to_vec())
                .unwrap_or_default()
        };
        let write = |tags: &str| {
            std::fs::write(
                campaign.path.join(path),
                format!("---\ntags: {tags}\n---\nQuay.\n"),
            )
            .unwrap();
        };
        write("[old]");
        let index = ContentIndex::load_after(&[], Some(&campaign), Some(&index)).unwrap();
        assert_eq!(read(&index)[0].1, ["old"]);
        assert_eq!(
            PARSED.get() - start,
            1,
            "a body edit reuses the parsed properties"
        );
        let follow = |index: &ContentIndex| {
            index
                .followed(&[path.to_owned()].into_iter().collect())
                .unwrap()
        };
        write("[new]");
        let index = follow(&index);
        assert_eq!(read(&index)[0].1, ["new"]);
        let index = follow(&index);
        assert_eq!(PARSED.get() - start, 2, "a repeated follow reads no YAML");
        write("[bad");
        let index = follow(&index);
        assert!(read(&index).is_empty());
        let index = ContentIndex::load_after(&[], Some(&campaign), Some(&index)).unwrap();
        assert_eq!(PARSED.get() - start, 3, "the failed parse is kept too");
        write("[new]");
        let index = follow(&index);
        assert_eq!(read(&index)[0].1, ["new"]);
        assert_eq!(PARSED.get() - start, 4);
        write("[new]\naliases: [Quay]");
        let index = follow(&index);
        assert_eq!(read(&index)[1].1, ["Quay"]);
        assert_eq!(
            PARSED.get() - start,
            5,
            "a changed alias reloads without a second parse"
        );
    }

    /// World's picker lists are made with the index, from the last load's: a body edit indexes
    /// no name of them, and a rename sets only its rows and is found by its
    /// new name, at two sizes.
    #[test]
    fn world_picker_lists_follow_the_last_load() {
        use splat_content::matching::NAMES_TESTED;
        let note = |n: usize, name: &str, body: &str| {
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: npc\n---\n\n# {name}\n\n{body}\n",
                Uuid::from_u128(n as u128 + 1)
            )
        };
        let indexed = || NAMES_TESTED.with(std::cell::Cell::get);
        for size in [40, 400] {
            let texts: Vec<(String, String)> = (0..size)
                .map(|n| {
                    (
                        format!("NPCs/Npc {n}.md"),
                        note(n, &format!("Npc {n}"), "Keeps the yard."),
                    )
                })
                .collect();
            let refs: Vec<(&str, &str)> = texts
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&refs);
            let at = indexed();
            let first = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let fresh = indexed() - at;
            let lists = |index: &ContentIndex| {
                let choices = index.world_lists();
                let filters: usize = filters::Op::ALL
                    .iter()
                    .map(|&op| index.filter_options(op).len())
                    .sum();
                choices.notes.len()
                    + choices.members.len()
                    + choices.places.len()
                    + choices.creatures.len()
                    + filters
            };
            assert_eq!(first.world_lists().notes.len(), size);
            // World and equally ranked Lookup hits share the Library's number order.
            let expected: Vec<_> = (0..size).map(|n| format!("Npc {n}")).collect();
            let name = |at: usize| first.items[at].entry.name.as_str();
            let world: Vec<_> = first.world_groups("npc")[&(0, "NPCs".into())]
                .iter()
                .map(|&(at, _)| name(at))
                .collect();
            let lookup: Vec<_> = first
                .search("npc")
                .into_iter()
                .filter(|&at| first.items[at].is_private())
                .map(name)
                .collect();
            assert_eq!(world, expected);
            assert_eq!(lookup, expected);
            let write = |name: &str, body: &str| {
                std::fs::write(campaign.path.join("NPCs/Npc 3.md"), note(3, name, body)).unwrap();
            };
            write("Npc 3", "Keeps the gate now.");
            let at = indexed();
            let second = ContentIndex::load_after(&[], Some(&campaign), Some(&first)).unwrap();
            assert_eq!(
                fresh - (indexed() - at),
                lists(&second),
                "{size}: a body edit indexes no name of the picker lists"
            );
            // A name that keeps the note's place in the name order (`Npc 3 Renamed` still sorts
            // before `Npc 4`); one that moves it makes the list again, once, on this thread.
            write("Npc 3 Renamed", "Keeps the gate now.");
            let at = indexed();
            let third = ContentIndex::load_after(&[], Some(&campaign), Some(&second)).unwrap();
            assert_eq!(
                fresh - (indexed() - at),
                lists(&third),
                "{size}: a rename sets its rows and indexes no other name"
            );
            let found = third.world_lists().notes.find("renamed", &[]);
            assert_eq!(found.len(), 1, "{size}: the new name is found");
        }
    }

    #[test]
    fn the_creature_picker_puts_a_typo_last() {
        let index = ContentIndex::load(&[], None).unwrap();
        let names: Vec<String> = index
            .creatures_matching("wolf", 50)
            .into_iter()
            .map(|at| index.items[at].entry.name.clone())
            .collect();
        assert_eq!(names[0], "Wolf");
        // M3: World's creature pickers list the one creature order: Werewolf before Winter
        // Wolf, as Lookup and the encounter editor list them.
        let held: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| ["Dire Wolf", "Werewolf", "Winter Wolf"].contains(name))
            .collect();
        assert_eq!(held, ["Dire Wolf", "Werewolf", "Winter Wolf"]);
        let typo = names
            .iter()
            .position(|name| !name.to_lowercase().contains("wolf"));
        if let Some(typo) = typo {
            assert!(
                names[typo..]
                    .iter()
                    .all(|name| !name.to_lowercase().contains("wolf"))
            );
        }
        let typo = index.creatures_matching("wolff", 5);
        assert!(index.items[typo[0]].entry.name.contains("Wolf"));
    }

    #[test]
    fn a_typo_in_note_text_comes_last() {
        let (_dir, campaign) = campaign_with(&[
            ("Harbor.md", "# Harbor\n\nThe smugglers hide here.\n"),
            ("Smuggler Den.md", "# Smuggler Den\n\nA quiet room.\n"),
            ("Market.md", "# Market\n\nSmuglers sell here.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let names = |query: &str| -> Vec<String> {
            index
                .search(query)
                .into_iter()
                .filter(|&at| index.items[at].is_private())
                .map(|at| index.items[at].entry.name.clone())
                .collect()
        };
        // Words as typed in a note, then a typo in a name, then a typo in a note.
        assert_eq!(names("smugglers"), ["Harbor", "Smuggler Den", "Market"]);
        assert_eq!(names("hide smugglers"), ["Harbor"]);
    }

    #[test]
    fn wiki_links_share_campaign_scope_aliases_headings_and_reference_keys() {
        let (dir, campaign) = campaign_with(&[
            ("Place.md", "# Place\n\n## Door\n"),
            ("Other/Place.md", "# Place\n"),
        ]);
        let text = crate::library::note_text("Campaign rule", "rule", None);
        let rule = Entry::parse("Rule.md", &text).unwrap();
        std::fs::write(dir.path().join("Rule.md"), text).unwrap();
        let aliased = entry_note(
            Uuid::new_v4(),
            "Harbour",
            "  type: location\n  aliases: [Docks]",
        );
        std::fs::write(dir.path().join("Harbour.md"), aliased).unwrap();
        // Plain notes, which Splat did not write: one alias as one string, a tag, and a second
        // note whose properties do not parse.
        std::fs::write(
            dir.path().join("Gull Tower.md"),
            "---\naliases: Lighthouse\ntags: [saltwatch]\n---\n# Gull Tower\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Broken.md"),
            "---\naliases: Lighthouse\ntags: harbor: north\n---\n# Broken\nKept words.\n",
        )
        .unwrap();
        for image in ["Maps/Old/keep.png", "Cellar/map.png", "Castle/map.png"] {
            let file = dir.path().join(image);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"png").unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            matches!(index.resolve_link("Docks", None), Go::Item(at, _) if index.items[at].entry.name == "Harbour")
        );
        assert!(
            matches!(index.resolve_link("lighthouse", None), Go::Item(at, _) if index.items[at].entry.name == "Gull Tower"),
            "a plain note's alias names it"
        );
        let found: Vec<&str> = index
            .search("saltwatch")
            .into_iter()
            .map(|at| index.items[at].entry.name.as_str())
            .collect();
        assert_eq!(found, ["Gull Tower"], "a plain note's tag is found");
        // The note whose properties do not parse opens, and its fault names it.
        let broken = index
            .items
            .iter()
            .find(|item| item.entry.name == "Broken")
            .unwrap();
        assert!(broken.entry.body.contains("Kept words."));
        assert_eq!(
            index
                .errors
                .iter()
                .filter(|error| error.starts_with(
                    "Broken.md: The properties at the top of this note cannot be read (line 3)."
                ))
                .count(),
            1,
            "{:?}",
            index.errors
        );
        assert!(
            matches!(index.resolve_link("#Door", Some(&NoteFile::of(&rule))), Go::Own(Some(heading)) if heading == "Door"),
            "a link to a heading keeps it"
        );
        assert!(
            matches!(index.resolve_link("#^door-1", Some(&NoteFile::of(&rule))), Go::Own(Some(heading)) if heading == "^door-1")
        );
        assert!(
            matches!(index.resolve_link("Place#Door", Some(&NoteFile::of(&rule))), Go::Many(found, _) if found.len() == 2)
        );
        assert!(matches!(
            index.resolve_link("Campaign rule|these words", None),
            Go::Item(..)
        ));
        assert!(matches!(
            index.resolve_link("dnd2024:spells/fire_bolt", None),
            Go::Item(..)
        ));
        let at = index
            .items
            .iter()
            .position(|item| item.entry.name == "Campaign rule")
            .unwrap();
        index.usable.as_mut().unwrap().remove(&rule.id);
        assert!(matches!(
            index.resolve_link("Campaign rule", None),
            Go::Missing(_)
        ));
        assert!(
            matches!(index.resolve_link(&rule.id.to_string(), None), Go::Item(position, _) if position == at)
        );
        // The link picker still finds such a Library entry (one the campaign does not use), and
        // the link it writes reads back to it, by its key or id.
        assert!(index.search_best("campaign rule", 8).0.contains(&at));
        let link = index.link_to(at);
        let target = link
            .trim_start_matches("[[")
            .split(['|', ']'])
            .next()
            .unwrap();
        assert!(
            matches!(index.resolve_link(target, None), Go::Item(position, _) if position == at),
            "{link} reads back to the Library entry"
        );
        // A wiki link to nothing goes to `splat-missing:`, one to a note to the note.
        let destination = |target: &str| match index.wiki_link(target, false, None) {
            WikiLink::Link { destination, .. } => destination,
            WikiLink::Words(words) => panic!("{target} is a link, not {words}"),
        };
        assert_eq!(destination("Gone"), "splat-missing:Gone");
        assert_eq!(destination("Lost"), "splat-missing:Lost");
        assert_eq!(destination("Place#Door"), "splat-note:Place#Door");
        // An embedded image is found as the saved rewrite finds it: a short name that one image
        // has shows that image; one that two have, or none, says so.
        assert_eq!(
            index.wiki_link("keep.png", true, None),
            WikiLink::Link {
                destination: format!(
                    "splat-file:{}",
                    dir.path().join("Maps/Old/keep.png").display()
                ),
                words: "image".into(),
            },
            "a short embed shows the one image with that name"
        );
        assert_eq!(
            index.wiki_link("map.png", true, None),
            WikiLink::Words("(Two images are named map.png. Write the folder in the link.)".into())
        );
        assert_eq!(
            index.wiki_link("Attic/map.png", true, None),
            WikiLink::Words("(Image not found: Attic/map.png)".into())
        );
        // A destination written in the note itself to nothing is marked the same way.
        assert_eq!(
            index.reader_destination("splat-note:Gone", None),
            "splat-missing:Gone"
        );
        assert_eq!(
            index.reader_destination("splat-note:Place", None),
            "splat-note:Place"
        );
    }

    /// #1095, #1148: one rule says which note a link's words lead to. One table of link forms
    /// goes through Lookup (and the rename writer, which asks it) and through the use index,
    /// and each gives the same note. A name that a campaign copy and its original share
    /// opens the copy.
    #[test]
    fn one_link_rule_for_lookup_and_the_use_index() {
        use crate::content_workspace::{EntryRef, PackageSelection, Selection};
        let (dir, campaign) = campaign_with(&[]);
        let plain = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let original = plain
            .items
            .iter()
            .find(|item| item.entry.name == "Wolf" && item.entry.kind == "creature")
            .map(|item| item.entry.clone())
            .unwrap();
        let key = original.key.clone().unwrap();
        let copy = splat::content::formats::patch_model(
            &crate::library::note_text("Wolf", "creature", None),
            &[
                (
                    "splat_origin",
                    Some(serde_yaml_ng::from_str(&format!("{{key: '{key}'}}")).unwrap()),
                ),
                (
                    "aliases",
                    Some(serde_yaml_ng::from_str("[Pack Hunter, Écho Runner]").unwrap()),
                ),
            ],
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("Beasts")).unwrap();
        std::fs::write(dir.path().join("Beasts/Grey Wolf.md"), &copy).unwrap();
        let copy = Entry::parse("Beasts/Grey Wolf.md", &copy).unwrap();
        let forms = [
            ("By id", format!("[[{}]]", original.id), original.id),
            ("By key", format!("[[{key}|the wolf]]"), original.id),
            ("By name", "[[Wolf]]".to_owned(), copy.id),
            ("By heading", "[[wolf#Actions]]".to_owned(), copy.id),
            ("By embed", "![[Wolf]]".to_owned(), copy.id),
            ("By file name", "[[Grey Wolf]]".to_owned(), copy.id),
            ("By path", "[[Beasts/Grey Wolf.md]]".to_owned(), copy.id),
            ("By alias", "[[pack hunter]]".to_owned(), copy.id),
            // #1172: one case fold for link words and aliases, also for a capital outside ASCII.
            (
                "By alias in other case",
                "[[écho RUNNER]]".to_owned(),
                copy.id,
            ),
            ("Copy by id", format!("[[{}]]", copy.id), copy.id),
        ];
        for (name, link, _) in &forms {
            std::fs::write(
                dir.path().join(format!("{name}.md")),
                format!("# {name}\n\nSee {link}.\n"),
            )
            .unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        // The campaign can use the original too, so its name is a link target.
        index.usable.as_mut().unwrap().insert(original.id);
        let index = Arc::new(index);
        let mut lookup = Lookup {
            index: Some(Arc::clone(&index)),
            ..Default::default()
        };
        for (name, link, expected) in &forms {
            let target = link.trim_start_matches('!');
            let target = &target[2..target.len() - 2];
            assert!(
                matches!(index.resolve_link(target, None), Go::Item(at, _) if index.items[at].entry.id == *expected),
                "{name}: {target} leads to another note, or to none or several"
            );
            // #1172: a session's or a plan's link press (`Destination::of_link`) opens the same
            // note.
            lookup.current = None;
            assert!(
                lookup.open_destination(&card::Destination::of_link(Some(&*index), target)),
                "{name}: a session link opens nothing"
            );
            assert_eq!(
                lookup.current.map(|at| index.items[at].entry.id),
                Some(*expected),
                "{name}: from a session, {target} opens another note"
            );
        }
        // A requirement by that alias, read by a load (`formats::Readable`), folds the same way.
        let needs = splat::content::formats::patch_model(
            &crate::library::note_text("Runner Trail", "rule", None),
            &[(
                "splat_requires",
                Some(serde_yaml_ng::from_str("['[[ÉCHO runner]]']").unwrap()),
            )],
        )
        .unwrap();
        let needs_id = Entry::parse("Runner Trail.md", &needs).unwrap().id;
        std::fs::write(dir.path().join("Runner Trail.md"), needs).unwrap();
        let loaded = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert!(
            matches!(
                splat::content::required_references(&loaded.entries[&needs_id].entry),
                splat::content::Requirements::Known(found) if found == [splat::content::Reference::Id(copy.id)]
            ),
            "a requirement by a non-ASCII alias in another case finds the copy"
        );
        std::fs::remove_file(dir.path().join("Runner Trail.md")).unwrap();
        // The reverse: the DM shares a campaign entry into a package under the same name, and
        // the package's copy names it as its origin. Only the campaign's own copy wins, so
        // the name is a choice of both.
        let watch = crate::library::note_text("Watch House", "creature", None);
        let watch_id = Entry::parse("Watch House.md", &watch).unwrap().id;
        std::fs::write(dir.path().join("Watch House.md"), &watch).unwrap();
        let shelf = tempfile::tempdir().unwrap();
        let book = Uuid::new_v4();
        std::fs::write(
            shelf.path().join("Module.md"),
            splat::content::formats::fixture(
                "Module.md",
                &format!(
                    "splat_id: {book}\nsplat_kind: package\nsplat_name: Harbor Book\nsplat_namespace: harbor_book\n"
                ),
                "\n# Harbor Book\n",
            )
            .unwrap(),
        )
        .unwrap();
        let shared = splat::content::formats::patch_model(
            &crate::library::note_text("Watch House", "creature", None),
            &[(
                "splat_origin",
                Some(serde_yaml_ng::from_str(&format!("{{id: '{watch_id}'}}")).unwrap()),
            )],
        )
        .unwrap();
        let shared_id = Entry::parse("Watch House.md", &shared).unwrap().id;
        std::fs::write(shelf.path().join("Watch House.md"), shared).unwrap();
        let modules = [Module {
            id: book,
            name: "Harbor Book".into(),
            path: shelf.path().to_owned(),
        }];
        let mut shelved = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        shelved.usable.as_mut().unwrap().insert(shared_id);
        let Go::Many(found, _) = shelved.resolve_link("Watch House", None) else {
            panic!("a package's copy and the campaign's entry are a choice");
        };
        let mut found: Vec<Uuid> = found.iter().map(|&at| shelved.items[at].entry.id).collect();
        found.sort();
        let mut both = vec![watch_id, shared_id];
        both.sort();
        assert_eq!(found, both);
        std::fs::remove_file(dir.path().join("Watch House.md")).unwrap();

        // The use index: the notes that use the original are those whose link leads to it.
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let selection = PackageSelection {
            name: None,
            package: EntryRef::id(catalogue.entries[&original.id].owner),
            selection: Selection::Selected {
                entries: vec![EntryRef::id(original.id)],
            },
        };
        let users = selection.campaign_users(&catalogue, catalogue.campaign_files.as_deref(), None);
        let users: Vec<&str> = users.notes.iter().map(|(_, name)| name.as_str()).collect();
        let expected: Vec<&str> = forms
            .iter()
            .filter(|(_, _, leads)| *leads == original.id)
            .map(|(name, _, _)| *name)
            .collect();
        assert_eq!(users, expected);
    }

    /// Link names come from a map built with the index. They must find exactly what a search
    /// of every item found, whatever the case, file name, alias or campaign scope.
    #[test]
    fn link_names_find_what_a_search_of_every_item_finds() {
        fn search(index: &ContentIndex, key: &str) -> Vec<usize> {
            index
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    if matches!(item.source, Source::Heading(..)) {
                        return false;
                    }
                    if !item.is_world_note()
                        && index
                            .usable
                            .as_ref()
                            .is_some_and(|usable| !usable.contains(&item.entry.id))
                    {
                        return false;
                    }
                    item.lower == key
                        || item.file_keys().contains(&key.to_owned())
                        || world::aliases(&item.entry)
                            .iter()
                            // #1172: the one case fold (`ÉLAN` is `élan`).
                            .any(|alias| splat::content::links::fold(alias) == *key)
                })
                .map(|(at, _)| at)
                .collect()
        }
        let (dir, campaign) = campaign_with(&[
            ("Place.md", "# Place\n\n## Door\n"),
            ("Other/Place.md", "# Place\n"),
            ("Wolf.md", "# Wolf\n\nOur own wolf.\n"),
        ]);
        let text = crate::library::note_text("Campaign rule", "rule", None);
        let rule = Entry::parse("Rule.md", &text).unwrap();
        std::fs::write(dir.path().join("Rule.md"), text).unwrap();
        for (name, aliases) in [
            ("Harbour", "[Docks, The OLD Quay]"),
            ("Élan Keep", "[ÉLAN, Keep of Élan]"),
            ("Twin", "[Harbour]"),
        ] {
            std::fs::write(
                dir.path().join(format!("{name}.md")),
                entry_note(
                    Uuid::new_v4(),
                    name,
                    &format!("  type: location\n  aliases: {aliases}"),
                ),
            )
            .unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        index.usable.as_mut().unwrap().remove(&rule.id);
        let mut keys = vec![
            "missing".to_owned(),
            "door".to_owned(),
            "élan".to_owned(),
            "the old quay".to_owned(),
        ];
        for item in &index.items {
            keys.push(item.lower.clone());
            keys.extend(item.file_keys());
            keys.extend(
                world::aliases(&item.entry)
                    .into_iter()
                    .map(str::to_lowercase),
            );
        }
        let mut shared = 0;
        for key in &keys {
            let found = index.named(key);
            assert_eq!(found, search(&index, key), "{key:?}");
            shared += usize::from(found.len() > 1);
        }
        assert!(shared > 0, "Some names must lead to more than one item");
        assert!(index.named("campaign rule").is_empty());
        assert!(index.named("door").is_empty());
    }

    /// An entry a row hands on is found again by its folder and file (`at_entry_file`): of two
    /// packages that hold one path under one id, only the copy the index reads is that entry,
    /// and the other says why; of two campaign copies of one World note, each file is its own;
    /// a heading's file and heading find that heading's item.
    #[test]
    fn an_entry_file_finds_its_own_file_or_says_why() {
        let id = Uuid::new_v4();
        let guard = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: Guard\nsplat_creature: {{size: medium, type: humanoid}}\nsplat_stats:\n  max_hp: {{value: 11}}\n  armor_class: {{value: 16}}\n"
            ),
            "",
        )
        .expect("schema-2 fixture");
        let shelves = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let modules: Vec<Module> = shelves
            .iter()
            .enumerate()
            .map(|(n, shelf)| {
                std::fs::create_dir_all(shelf.path().join("Creatures")).unwrap();
                std::fs::write(shelf.path().join("Creatures/Guard.md"), &guard).unwrap();
                Module {
                    id: Uuid::new_v4(),
                    name: format!("Shelf {n}"),
                    path: shelf.path().to_owned(),
                }
            })
            .collect();
        let note = Uuid::new_v4();
        let keep = world_file(note, "Keep", "  type: location\n", "Stone walls.\n");
        let (_dir, campaign) = campaign_with(&[
            ("Keep.md", &keep),
            ("Keep copy.md", &keep),
            ("Gate.md", "# Gate\n\n## Floodgate\n\nRust.\n"),
        ]);
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        let file = |folder: Folder, path: &str, heading: Option<&str>| EntryFile {
            folder,
            path: path.to_owned(),
            id: match path {
                "Gate.md" => world::note_id(path),
                "Keep.md" | "Keep copy.md" => note,
                _ => id,
            },
            heading: heading.map(str::to_owned),
        };
        let found: Vec<Result<usize, String>> = modules
            .iter()
            .map(|module| {
                index.at_entry_file(&file(
                    Folder::Package(module.id),
                    "Creatures/Guard.md",
                    None,
                ))
            })
            .collect();
        let read = found
            .iter()
            .filter_map(|found| found.as_ref().ok())
            .collect::<Vec<_>>();
        assert_eq!(read.len(), 1, "one package's copy is the entry: {found:?}");
        assert_eq!(index.items[*read[0]].entry.id, id);
        assert!(
            found.iter().any(|found| found
                .as_ref()
                .is_err_and(|why| why.starts_with("Another file claims"))),
            "the other copy says why: {found:?}"
        );
        for path in ["Keep.md", "Keep copy.md"] {
            let at = index
                .at_entry_file(&file(Folder::Campaign, path, None))
                .unwrap_or_else(|why| panic!("{path}: {why}"));
            assert_eq!(
                index.items[at].entry.path, path,
                "each copy is its own file"
            );
        }
        let mut replaced = file(Folder::Campaign, "Gate.md", None);
        replaced.id = note;
        assert!(
            index.at_entry_file(&replaced).is_err(),
            "a path cannot transfer an old press to a different file"
        );
        let heading = index
            .at_entry_file(&file(Folder::Campaign, "Gate.md", Some("Floodgate")))
            .unwrap_or_else(|why| panic!("Gate.md#Floodgate: {why}"));
        assert_eq!(
            index
                .entry_file(heading)
                .map(|again| (again.path, again.heading)),
            Some(("Gate.md".to_owned(), Some("Floodgate".to_owned()))),
            "a heading's item hands on its own note's file and heading"
        );
        assert!(
            index
                .at_entry_file(&file(Folder::Campaign, "Gate.md", Some("Gone")))
                .is_err_and(|why| why.contains("Gone")),
            "a heading that is gone says so"
        );
        let mut lookup = Lookup {
            index: Some(Arc::new(index)),
            campaign: Some(campaign.clone()),
            ..Default::default()
        };
        lookup.set_query("Floodgate");
        let target = lookup.reader_target().expect("the matching section");
        lookup.press_open(&target, None);
        let opened = lookup.open_in_library.take().expect("Open in World").file;
        assert_eq!(opened, file(Folder::Campaign, "Gate.md", Some("Floodgate")));
        lookup.clear_search();
        std::fs::write(campaign.path.join("Gate.md"), "# Gate\n\nRust.\n").unwrap();
        lookup.index = Some(Arc::new(
            ContentIndex::load(&modules, Some(&campaign)).unwrap(),
        ));
        lookup.go(Step::Back);
        assert_eq!(
            lookup.reading_file(),
            Some(file(Folder::Campaign, "Gate.md", None))
        );
        lookup.press_open(&target, None);
        assert!(
            lookup.open_in_library.is_none(),
            "a stale press cannot transfer the lost section"
        );
    }

    #[test]
    fn a_result_links_by_name_when_that_finds_it_and_exactly_when_not() {
        let (_dir, campaign) = campaign_with(&[
            (
                "Powers/Verori.md",
                "# Verori\n\n## Culture\n\n## Fire | Ice\n\n## Room #3\n\n## [Secret] door\n\n## Bell ^ref\n\n## Rest:  Day\u{a0}2\n\n## Straße #1|b\n\n## #\n",
            ),
            ("A/Twin.md", "One\n"),
            ("B/Twin.md", "Two\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let link = |query: &str| index.link_to(index.search(query)[0]);
        assert_eq!(link("verori"), "[[Verori]]");
        assert_eq!(link("culture"), "[[Verori#Culture]]");
        // A heading a link cannot hold as it is is named by its link words, and reads back.
        assert_eq!(
            index.items[index.search("fire | ice")[0]].entry.name,
            "Fire | Ice"
        );
        assert_eq!(link("fire | ice"), "[[Verori#Fire Ice]]");
        // Round trip, by the Reader's rule: every heading's link leads to its note, and its
        // heading's key is the heading's own (`LinkHeading`, what the Reader's jump compares).
        // A heading of link breaks only (`#`) links to its note.
        use crate::note_draft::headings::LinkHeading;
        let verori = index.position(world::note_id("Powers/Verori.md")).unwrap();
        let mut checked = 0;
        for heading in [
            "Culture",
            "Fire | Ice",
            "Room #3",
            "[Secret] door",
            "Bell ^ref",
            "Rest:  Day\u{a0}2",
            "Straße #1|b",
            "#",
        ] {
            let Some(at) = (0..index.items.len()).find(|&at| {
                matches!(&index.items[at].source, Source::Heading(_, words) if words == heading)
            }) else {
                continue;
            };
            checked += 1;
            let link = index.link_to(at);
            let (target, _) = link
                .trim_start_matches("[[")
                .trim_end_matches("]]")
                .split_once('|')
                .unwrap_or((link.trim_start_matches("[[").trim_end_matches("]]"), ""));
            match index.resolve_link(target, None) {
                Go::Item(found, None) if heading == "#" => assert_eq!(found, verori, "{link}"),
                Go::Item(found, Some(words)) => {
                    assert_eq!(found, verori, "{link}");
                    assert_eq!(
                        LinkHeading::of_link(&words),
                        LinkHeading::heading(heading),
                        "{link} reads back to the heading {heading:?}"
                    );
                }
                _ => panic!("{link} does not lead to {heading:?}"),
            }
        }
        assert!(checked >= 7, "the headings were found as items: {checked}");
        // Links already in the DM's notes, as Obsidian writes them for these headings, jump to
        // them: the marks a link cannot hold are blanks there too.
        for (written, heading) in [
            ("Verori#Room 3", "Room #3"),
            ("Verori#Fire Ice", "Fire | Ice"),
            ("Verori#Secret door", "[Secret] door"),
            ("verori#room 3", "Room #3"),
        ] {
            match index.resolve_link(written, None) {
                Go::Item(found, Some(words)) => {
                    assert_eq!(found, verori, "{written}");
                    assert_eq!(
                        LinkHeading::of_link(&words),
                        LinkHeading::heading(heading),
                        "[[{written}]] jumps to {heading:?}"
                    );
                }
                _ => panic!("[[{written}]] does not lead to Verori"),
            }
        }
        let twin = index.position(world::note_id("A/Twin.md")).unwrap();
        assert_eq!(index.link_to(twin), "[[A/Twin|Twin]]");
        // Every result's link leads back to it, a book's too.
        for query in [
            "verori", "culture", "room", "twin", "fireball", "wolf", "goblin",
        ] {
            for position in index.search(query).into_iter().take(5) {
                let link = index.link_to(position);
                let target = link.trim_start_matches("[[").trim_end_matches("]]");
                let target = target.split('|').next().unwrap_or(target);
                let (want, heading) = index.target_of(position);
                let key =
                    |heading: Option<String>| heading.map(|words| LinkHeading::of_link(&words));
                match index.resolve_link(target, None) {
                    Go::Item(at, found) => {
                        assert_eq!((at, key(found)), (want, key(heading)), "{link}");
                    }
                    _ => panic!("{link} does not lead to its result"),
                }
            }
        }
    }

    /// The mention rule read the plain way: each target against each source. Too slow for a
    /// campaign (O(targets × sources)); it holds `find_mentions` to the same results.
    fn mentions_by_pairs(index: &ContentIndex) -> HashMap<Uuid, Vec<Mention>> {
        let mut found: HashMap<Uuid, Vec<Mention>> = HashMap::new();
        let sources: Vec<(usize, Vec<String>)> = (0..index.items.len())
            .filter(|&at| index.items[at].mention_end != 0)
            .map(|at| {
                let item = &index.items[at];
                (at, world::links_in(&item.lower_body[..item.mention_end]))
            })
            .collect();
        let sessions =
            (0..index.items.len()).filter(|&at| index.items[at].note_role() == Some(Role::Session));
        for target in index.world.iter().copied().chain(sessions) {
            let item = &index.items[target];
            let keys = item.file_keys();
            let mut names = Vec::new();
            if item.entry.kind == "world" {
                names.push(item.entry.name.to_lowercase());
                names.extend(world::aliases(&item.entry).iter().map(|a| a.to_lowercase()));
            }
            for &(source, ref links) in &sources {
                text_read();
                let from = &index.items[source];
                if source == target
                    || !(links.iter().any(|link| keys.contains(link))
                        || names.iter().any(|name| {
                            names_lower_word(&from.lower_body[..from.mention_end], name)
                        }))
                {
                    continue;
                }
                let mentions = found.entry(item.entry.id).or_default();
                let before = mentions.len();
                mentions.extend(
                    from.lines
                        .iter()
                        .enumerate()
                        .filter(|(_, line)| {
                            line.links_to(&keys) || names.iter().any(|name| line.names(name))
                        })
                        .map(|(line, _)| Mention {
                            source,
                            line: Some(line),
                        }),
                );
                if mentions.len() == before {
                    mentions.push(Mention { source, line: None });
                }
            }
        }
        found
    }

    /// A World entry of kind `world` at `path`, with its lines and `aliases`, as a load makes
    /// one.
    fn world_item(path: &str, name: &str, aliases: &[&str], body: &str) -> Item {
        let mut item = note_item(name, body);
        item.entry = world::note_entry(path, name, body.to_owned());
        item.entry.kind = "world".into();
        let mut fields = serde_yaml_ng::Mapping::new();
        let aliases: Vec<serde_yaml_ng::Value> = aliases.iter().map(|&a| a.into()).collect();
        fields.insert("aliases".into(), aliases.into());
        item.entry.fields = fields.into();
        item.lines = world::lines::lines(body, name, &HashMap::new());
        item
    }

    /// R1: the mention scan reads each text once, whatever the number of names. At the
    /// product bound (20,000 World notes with short bodies) it reads each body and each line of
    /// a body that mentions something once; a scan of each body for each name reads 4×10⁸.
    /// On a generated campaign whose names overlap (`Gate`, `Gatehouse`, `The Gate`), with
    /// aliases, two notes with one name, a second copy of a note (one id), sessions, package
    /// entries and names in other scripts, it finds what the plain rule finds, in its order.
    #[test]
    fn mentions_cost_the_text_and_match_the_plain_rule() {
        const NAMES: [&str; 12] = [
            "Gate",
            "Gatehouse",
            "The Gate",
            "Gate-Gate",
            "Æther Spire",
            "Café Noir",
            "Öl",
            "Здание",
            "Ash",
            "Ashen Keep",
            "keep",
            "x",
        ];
        const WORDS: [&str; 14] = [
            "the",
            "gate",
            "GATE",
            "gatehouse",
            "gates",
            "-",
            "æther",
            "spire",
            "café",
            "noir",
            "öl",
            "здание",
            "ash",
            "keep",
        ];
        let mut seed = Seed(1060);
        let body = |seed: &mut Seed, sessions: usize| {
            let mut text = String::new();
            for _ in 0..1 + seed.next(6) {
                let line = match seed.next(9) {
                    0 => format!("- [[{}]] fell.", seed.pick(&NAMES)),
                    1 => format!("See [[Places/{}#Hall|it]].", seed.pick(&NAMES)),
                    2 => format!("[[{}.md]] and {}.", seed.pick(&NAMES), seed.pick(&NAMES)),
                    3 => format!("```\n{}\n```", seed.pick(&NAMES)),
                    4 => format!("[[Session {}]] went well.", seed.next(sessions.max(1))),
                    5 => format!("| {} | {} |", seed.pick(&NAMES), seed.pick(&WORDS)),
                    _ => (0..2 + seed.next(6))
                        .map(|_| match seed.next(3) {
                            0 => seed.pick(&NAMES),
                            _ => seed.pick(&WORDS),
                        })
                        .collect::<Vec<_>>()
                        .join(if seed.next(2) == 0 { " " } else { "-" }),
                };
                text.push_str(&line);
                text.push_str("\n\n");
            }
            text
        };
        let mut items = Vec::new();
        for (at, name) in NAMES.iter().enumerate() {
            let aliases: &[&str] = match at {
                0 => &["The Old Gate", "Gate"],
                4 => &["Spire"],
                7 => &["Ӂар", ""],
                _ => &[],
            };
            let text = body(&mut seed, 4);
            items.push(world_item(
                &format!("Places/{name}.md"),
                name,
                aliases,
                &text,
            ));
            // Two notes with one name, in two folders.
            let text = body(&mut seed, 4);
            items.push(world_item(&format!("{name}.md"), name, &[], &text));
        }
        // A second copy of a note: one id, two files.
        let mut copy = world_item("Copies/Gate.md", "Gate", &[], &body(&mut seed, 4));
        copy.entry.id = items[0].entry.id;
        items.push(copy);
        for number in 0..4 {
            let name = format!("Session {number}");
            let mut session = note_item(&name, &body(&mut seed, 4));
            session.source = Source::Note(Role::Session, None);
            session.lines = world::lines::lines(&session.entry.body, &name, &HashMap::new());
            items.push(session);
        }
        for number in 0..40 {
            items.push(entry_item(&format!("Entry {number}"), &body(&mut seed, 4)));
        }
        let index = index_of(items);
        let found = index.find_mentions();
        assert_eq!(
            found,
            mentions_by_pairs(&index),
            "the mentions of the plain rule"
        );
        let gate = &found[&index.items[0].entry.id];
        assert!(
            gate.iter().any(|m| m.line.is_none()) && gate.iter().any(|m| m.line.is_some()),
            "the campaign has mentions in lines and in code"
        );

        // A name and a link said many times in one text walk their notes once: 100 notes
        // called Inn, and a session paragraph that says `Inn [[Inn]]` 100 times.
        let mut items: Vec<Item> = (0..100)
            .map(|at| world_item(&format!("Inn {at}/Inn.md"), "Inn", &[], "A room.\n"))
            .collect();
        let mut session = note_item("Session 1", &"Inn [[Inn]] ".repeat(100));
        session.source = Source::Note(Role::Session, None);
        session.lines = world::lines::lines(&session.entry.body, "Session 1", &HashMap::new());
        items.push(session);
        let index = index_of(items);
        TARGETS_VISITED.set(0);
        let found = index.find_mentions();
        let visited = TARGETS_VISITED.get();
        assert_eq!(
            found,
            mentions_by_pairs(&index),
            "the mentions of the plain rule"
        );
        assert_eq!(found.len(), 100, "the paragraph mentions each Inn");
        assert!(
            visited <= 200,
            "a repeated name walks its notes once a text: {visited} visits for one body and one line"
        );

        // The product bound: 20,000 World notes, each naming two others and linking one.
        let count = 20_000;
        let items: Vec<Item> = (0..count)
            .map(|at| {
                let text = format!(
                    "Near Hall {} and Hall {}.\n\nSee [[Hall {}]].\n",
                    seed.next(count),
                    seed.next(count),
                    seed.next(count)
                );
                world_item(&format!("Hall {at}.md"), &format!("Hall {at}"), &[], &text)
            })
            .collect();
        let lines: usize = items.iter().map(|item| item.lines.len()).sum();
        let index = index_of(items);
        TEXTS_READ.set(0);
        let found = index.find_mentions();
        let read = TEXTS_READ.get();
        assert!(found.len() > count / 2, "the notes mention each other");
        assert!(
            count <= read && read <= count + lines,
            "the scan reads each text once: {read} reads for {count} bodies and {lines} lines"
        );
    }
}
