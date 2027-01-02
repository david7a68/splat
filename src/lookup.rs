//! Lookup: search and read any entry beside the current page. One index covers the built-in
//! rules, the packages and the campaign's own notes.
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, CatalogueChange, CatalogueKey, DuplicateCopy, IndexedEntry},
    design::{self, icons},
    library::{BUILTIN_SHORT, presentation, view},
    persistence::{Campaign, Module},
    world::{self, Go, Role, lines::Line},
};
use serde_yaml_ng::Value;
use splat::content::{Entry, Reference, creature_filter, links::Inside};
use splat_content::matching::choices::{ChoiceGroup, ChoiceList};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

use crate::matching::asked::Asked;
use crate::matching::shelf::{Answer, Shelf};
use crate::matching::{self, Rank, names_lower_word};

#[path = "lookup/card.rs"]
pub mod card;
#[path = "lookup/embed.rs"]
pub mod embed;
#[path = "lookup/filters.rs"]
pub mod filters;
#[path = "lookup/load.rs"]
mod load;
#[path = "lookup/panel_view.rs"]
pub mod panel_view;
#[path = "lookup/places.rs"]
mod places;
#[path = "lookup/rule_links.rs"]
mod rule_links;
#[path = "lookup/search.rs"]
mod search;
#[path = "lookup/watch.rs"]
mod watch;
#[path = "lookup/world_list.rs"]
mod world_list;
pub use load::WorldEdit;
pub use panel_view::*;
pub use search::{EntryRows, ExactChoice};
pub use world_list::{BrokenPaths, GroupKey, WorldGroups, WorldList, WorldRows};

fn number(at: usize) -> u32 {
    u32::try_from(at).expect("fewer than 2^32 notes")
}

pub const SEARCH_NAME: &str = "Search everything";

#[cfg(test)]
thread_local! {
    static OUTLINES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WrittenIn {
    Session(Uuid),
    Event(String),
}

#[derive(Clone, PartialEq)]
pub struct Written {
    pub title: String,
    pub detail: String,
    pub text: std::sync::Arc<str>,
    pub place: WrittenIn,
}

impl Written {
    /// The line of its facts says these words already, as the place of an event.
    fn says(&self, words: &str) -> bool {
        words.is_empty() || self.detail.split(" · ").any(|fact| fact == words)
    }

    pub fn visible_words(&self) -> String {
        world::lines::plain_lines(&self.text)
    }

    /// The lines of its visible words that have one of the terms, each with its number, its start
    /// and the place of the match in it. The line of its facts says some words already, as the place
    /// of an event. A result shows the first of these lines, and the reader goes there.
    pub fn found_lines<'a>(
        &'a self,
        visible: &'a str,
        terms: &'a [String],
    ) -> impl Iterator<Item = (usize, usize, &'a str, std::ops::Range<usize>)> {
        let mut end = 0;
        let lines = visible.split_inclusive('\n').enumerate();
        lines.filter_map(move |(number, line)| {
            let start = end;
            end += line.len();
            let line = line.trim_end_matches('\n');
            let hit = matching::first_found(line, terms).filter(|_| !self.says(line))?;
            Some((number, start, line, hit))
        })
    }
}

/// The words of a selection that a search can use: its first line with words, and not a whole
/// paragraph.
pub fn search_words(selected: &str) -> Option<&str> {
    const LONGEST: usize = 80;
    let line = selected
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let Some((end, _)) = line.char_indices().nth(LONGEST) else {
        return Some(line);
    };
    let line = &line[..end];
    Some(line.rsplit_once(' ').map_or(line, |(words, _)| words))
}

pub(crate) fn next_made() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
pub fn names_word(text: &str, name: &str) -> bool {
    names_lower_word(&text.to_lowercase(), &name.to_lowercase())
}

impl splat::content::links::LinkIndex for ContentIndex {
    type At = usize;
    fn exact(&self, reference: &Reference) -> Option<usize> {
        self.position_of(reference)
    }
    fn named(&self, lower: &str) -> Vec<usize> {
        let leads = |at: &usize| {
            let item = &self.items[*at];
            item.note_role() != Some(Role::Transcript) && self.usable_in_play(item)
        };
        self.named_items(lower).filter(leads).collect()
    }
    fn origin(&self, at: usize) -> Option<usize> {
        let origin = splat::content::links::copy_origin(&self.items[at].entry)?;
        self.position_of(&origin)
    }
    fn campaign_own(&self, at: usize) -> bool {
        self.items[at].is_private()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteFile {
    id: Uuid,
    path: std::sync::Arc<str>,
}

impl NoteFile {
    pub fn session(root: &std::path::Path, file: &std::path::Path) -> Self {
        let path = world::indexed_path(root, file);
        Self::new(world::note_id(&path), &path)
    }

    pub fn of(entry: &Entry) -> Self {
        Self::new(entry.id, &entry.path)
    }

    pub fn new(id: Uuid, path: &str) -> Self {
        Self {
            id,
            path: path.into(),
        }
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn path(&self) -> &str {
        &self.path
    }
}

#[derive(Clone)]
pub struct Item {
    pub entry: Entry,
    lower: String,
    pub subtitle: String,
    pub owner: String,
    pub folder: Folder,
    pub section: presentation::Section,
    /// Another entry has the name of this built-in one.
    name_shared: bool,
    /// The source or path that distinguishes this creature from its namesakes.
    pub creature_file: Option<String>,
    origin: Origin,
    /// A plain note's role, and its session's front matter.
    note: Option<(Role, Option<u64>)>,
    /// The lower-case properties of a session note that hold a link.
    pub(crate) session_links: Option<String>,
    duplicate_identity: Option<Box<str>>,
    lower_body: String,
    /// The headings, and whether each is the only one with its words.
    outline: std::sync::OnceLock<Vec<(String, bool)>>,
    pub lines: Vec<Line>,
    source_text: Option<u64>,
    /// The title before the reader expands wiki links into Markdown.
    pub(crate) source_heading: Option<Arc<str>>,
    pub reminders: Vec<world::stories::Reminder>,
    revision: design::memo::Revision,
    reading: std::sync::OnceLock<Option<splat::content::Reading>>,
    properties: Option<Arc<world::properties::Cached>>,
    /// The first image that the text of a World note embeds, as the text names it.
    picture: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mention {
    pub source: usize,
    pub line: Option<usize>,
}

#[cfg(test)]
thread_local! {
    static LOOT_CANDIDATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TABLE_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MENTIONS_VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Finds the notes that a text names, by link or by name.
#[derive(Default)]
struct MentionMatcher {
    names: Vec<Vec<usize>>,
    matcher: Option<aho_corasick::AhoCorasick>,
}

impl MentionMatcher {
    fn new(index: &ContentIndex) -> Self {
        let mut names: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (at, item) in index.items.iter().enumerate() {
            for name in ContentIndex::plain_names(&item.entry) {
                names.entry(name).or_default().push(at);
            }
        }
        names.remove("");
        #[allow(
            clippy::expect_used,
            reason = "a matcher fails only past its size limits, far above the names of a campaign"
        )]
        let matcher =
            aho_corasick::AhoCorasick::new(names.keys()).expect("the names make one matcher");
        Self {
            names: names.into_values().collect(),
            matcher: Some(matcher),
        }
    }

    fn named(
        &self,
        index: &ContentIndex,
        text: &str,
        links: &[String],
        source: usize,
    ) -> BTreeSet<usize> {
        let by_link = links.iter().flat_map(|link| {
            index.named_items(link).filter(move |&at| {
                let item = &index.items[at];
                item.has_mentions() && item.file_keys().contains(link)
            })
        });
        let hits = self.matcher.iter();
        let hits = hits.flat_map(|matcher| matcher.find_overlapping_iter(text));
        let mut hits: Vec<_> = hits
            .filter(|hit| matching::whole_words_at(text, hit.range()))
            .collect();
        // A name inside a longer name is not a mention: `Varra Black` does not name `Varra`.
        hits.sort_unstable_by_key(|hit| (hit.start(), std::cmp::Reverse(hit.end())));
        let mut named_to = 0;
        hits.retain(|hit| {
            let own = hit.end() > named_to;
            named_to = named_to.max(hit.end());
            own
        });
        let by_name = hits
            .into_iter()
            .flat_map(|hit| self.names[hit.pattern().as_usize()].iter().copied());
        by_link.chain(by_name).filter(|&at| at != source).collect()
    }

    /// `linked` holds the line and the target of each link that a file path resolves.
    fn of_source(
        &self,
        index: &ContentIndex,
        source: usize,
        from: &Item,
        linked: &[(usize, usize)],
    ) -> BTreeMap<usize, Vec<Mention>> {
        let whole = &from.lower_body;
        let links = world::links_in(whole).into_iter().map(|(_, name)| name);
        let whole = self.named(index, whole, &links.collect::<Vec<_>>(), source);
        let mut page: BTreeMap<usize, Vec<Mention>> =
            whole.into_iter().map(|at| (at, Vec::new())).collect();
        if page.is_empty() && linked.is_empty() {
            return page;
        }
        for (number, line) in from.lines.iter().enumerate() {
            let mut here = self.named(index, &line.lower, &line.links, source);
            here.retain(|at| page.contains_key(at));
            let linked = linked.iter().filter(|(row, _)| *row == number);
            here.extend(linked.map(|(_, at)| *at).filter(|&at| at != source));
            for at in here {
                let line = Some(number);
                page.entry(at).or_default().push(Mention { source, line });
            }
        }
        for mentions in page.values_mut().filter(|mentions| mentions.is_empty()) {
            mentions.push(Mention { source, line: None });
        }
        page
    }
}
pub const HISTORY: &str = "History";
const CAMPAIGN_OWNER: &str = "Campaign";

pub(crate) fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryFile {
    pub folder: Folder,
    pub path: String,
    pub id: Uuid,
    pub heading: Option<String>,
}

impl EntryFile {
    fn position_in(&self, index: &ContentIndex) -> Option<usize> {
        index.at_entry_file(self).ok().or_else(|| {
            let at = index.position(self.id)?;
            (self.heading.is_none()
                && index.files_with_id(self.id).len() == 1
                && index.items[at].folder == self.folder)
                .then_some(at)
        })
    }
}

/// Which change a reader of the immediately preceding generation can follow.
#[derive(Clone)]
enum WorldChange {
    Replaced(Vec<usize>),
    Added { at: usize, sources: Arc<[usize]> },
    Catalogue(Option<CatalogueChange>),
}

#[derive(Clone, Default)]
pub struct ContentIndex {
    pub spelling: crate::spelling::Vocabulary,
    pub campaign: Option<Campaign>,
    pub(crate) other_campaigns: Arc<splat::content::OtherCampaigns>,
    manifest: Option<Result<String, String>>,
    pub timeline_folder: Option<PathBuf>,
    pub(crate) template_folder: crate::session_notes::FolderChoice,
    modules: Vec<Module>,
    pub items: imbl::Vector<Arc<Item>>,
    pub(crate) link_generation: u64,
    changed_links: Option<(u64, Arc<HashSet<String>>)>,
    usable: Option<imbl::HashSet<Uuid>>,
    generation: u64,
    /// Generation of the last successful read of all folders. Following a note keeps it.
    last_full_read: u64,
    /// The catalogue that supplied the last full reading, including its file errors.
    catalogue: Option<Arc<CatalogueKey>>,
    change: Option<(u64, WorldChange)>,
    tables: Arc<load::Tables>,
    /// Headings follow the text of a note, even when the title did not move.
    headings: search::Headings,
    world_order: world_list::Groups,
    pub world_checks: Arc<world::checks::Checks>,
    pub stories: world::stories::Stories,
    spell_cache: Arc<crate::library::spells::SpellCache>,
    images: Arc<world::Images>,
    canvases: Arc<Canvases>,
    /// Target, then source. One source can name a popular target on several lines.
    mentions: imbl::OrdMap<(Uuid, usize), Arc<[Mention]>>,
    mention_matcher: Arc<MentionMatcher>,
    groups: imbl::HashMap<Uuid, Vec<(String, Option<usize>)>>,
    members: imbl::HashMap<Uuid, Vec<usize>>,
    residents: imbl::HashMap<Uuid, Vec<usize>>,
    pub(crate) relationships: world::related::Relationships,
    /// The place that each note is in.
    parents: Arc<places::Parents>,
    /// Each file and its stamp before it was read.
    files_seen: imbl::OrdMap<PathBuf, world::Stamp>,
    /// Sorted so a reader or an edit can find one file's warnings.
    pub errors: imbl::Vector<String>,
    loot: Arc<std::sync::OnceLock<Arc<splat_campaign::loot::Sources>>>,
    note_faults: std::sync::OnceLock<world::NoteFaults>,
    pub world_lists: Arc<WorldLists>,
    pub(crate) template_hints: crate::note_template::Hints,
    pub broken_world: Arc<Vec<(String, String)>>,
    pub broken_paths: Arc<BrokenPaths>,
    pub duplicate_world: Arc<BTreeMap<String, Arc<[DuplicateCopy]>>>,
    /// The IDs on disk, before each duplicate gets its own temporary ID.
    duplicate_world_ids: Arc<HashMap<Uuid, Arc<[DuplicateCopy]>>>,
    /// Saved rosters belong to the same load as the duplicate files, even
    /// when an unrelated change rebuilds the search tables.
    repair_users: Arc<HashMap<Uuid, crate::library::RepairUsers>>,
    pub(crate) session_names: Arc<HashMap<String, String>>,
    /// The names and the facts of each item.
    shelf: Shelf,
    /// The text of each note, and the headings of a session. Rules and creatures have `bodies`.
    texts: matching::BodyIndex,
    facets: imbl::Vector<Option<creature_filter::Facets>>,
    link_words: std::sync::OnceLock<matching::LiteralIndex>,
    /// The titles and aliases that can name a link.
    name_words: matching::Labels,
    locations: Arc<matching::shelf::RoaringBitmap>,
    bodies: Arc<crate::body_search::Bodies>,
    pub world_choices: Arc<creature_filter::Choices>,
    field_uses: world::FieldUses,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Origin {
    Own,
    Book,
    Sheet,
}

fn from_sheet(entry: &Entry) -> bool {
    let stem = std::path::Path::new(&entry.path).file_stem();
    entry.fields.contains_key("splat_character")
        || stem.is_some_and(|stem| Uuid::parse_str(&stem.to_string_lossy()).is_ok())
}

pub fn entry_origin(entry: Option<&Entry>, private: bool) -> Origin {
    if entry.is_some_and(from_sheet) {
        Origin::Sheet
    } else if private {
        Origin::Own
    } else {
        Origin::Book
    }
}

impl Item {
    pub fn revision(&self) -> design::memo::Revision {
        self.revision
    }

    pub fn properties(&self) -> Option<&Arc<world::properties::Cached>> {
        self.properties
            .as_ref()
            .filter(|cached| !cached.fields.is_empty())
    }

    pub fn reading(&self) -> Option<&splat::content::Reading> {
        self.reading
            .get_or_init(|| self.entry.reading().ok().flatten())
            .as_ref()
    }

    /// The first line that a reader shows with one of the words.
    pub(crate) fn entry_match_line(
        entry: &Entry,
        reading: Option<&splat::content::Reading>,
        terms: &[String],
    ) -> Option<String> {
        let line_in = |markdown: &str| {
            let shown = |line: &&str| !presentation::hidden_provenance_line(line);
            let visible: Vec<&str> = markdown.lines().filter(shown).collect();
            let visible = visible.join("\n");
            let prose = splat::content::written::shown(&visible);
            let lines = world::lines::lines(&prose, &entry.name, &HashMap::new());
            matching::match_line(lines.iter().map(Line::words), terms)
        };
        let facts = crate::library::reader::facts_search(entry);
        reading
            .and_then(|reading| line_in(&reading.summary))
            .or_else(|| matching::match_line(facts.lines(), terms))
            .or_else(|| {
                let body = crate::body_search::visible_body(entry);
                let body = presentation::reading_body(Some(entry), &body);
                let sections = presentation::entry_sections(Some(entry), &body, &entry.name);
                let styled =
                    reading.is_none() && crate::library::creature::supports(entry, &sections);
                sections.iter().find_map(|section| {
                    let source = section.title == "Source text";
                    let hidden = splat::content::has_data_marker(section.body)
                        || source && reading.is_some()
                        || crate::library::reader::represented_item_source(entry, section.body);
                    let prose = if styled {
                        crate::library::creature::section_prose(entry, section)
                    } else {
                        section.body.into()
                    };
                    let title = Some(section.title.as_ref()).filter(|title: &&str| {
                        !source && !splat::content::links::same_name(title, &entry.name)
                    });
                    (styled || !hidden)
                        .then(|| matching::match_line(title, terms).or_else(|| line_in(&prose)))
                        .flatten()
                })
            })
    }

    fn aliases(&self) -> Vec<&str> {
        let aliases = self.in_world().then(|| world::aliases(&self.entry));
        aliases.unwrap_or_default()
    }

    /// How well the name or an alias fits, and the alias that fits best.
    fn best_name<T: Ord>(&self, fit: impl Fn(&str) -> Option<T>) -> Option<(T, Option<&str>)> {
        let title = fit(&self.lower).map(|best| (best, None));
        let aliases = self.aliases().into_iter();
        let aliases = aliases.filter_map(|alias| Some((fit(&alias.to_lowercase())?, Some(alias))));
        let names = title.into_iter().chain(aliases);
        names.min_by(|(a, _), (b, _)| a.cmp(b))
    }

    fn literal_name(&self, words: &str) -> Option<(u8, Option<&str>)> {
        self.best_name(|name| matching::name_rank(name, words))
    }

    pub fn name_fit(&self, words: &str) -> Option<((u8, usize), Option<&str>)> {
        self.best_name(|name| matching::name_fit(name, words))
    }

    pub fn name_match(&self, words: &str) -> Option<(u8, bool)> {
        self.literal_name(words)
            .map(|(tier, alias)| (tier, alias.is_some()))
    }

    pub fn matched_alias(&self, words: &str) -> Option<&str> {
        self.literal_name(words)?.1
    }

    fn location(&self) -> Option<&Entry> {
        let entry = &self.entry;
        (entry.kind == "world" && world::world_type(entry) == world::WorldType::LOCATION)
            .then_some(entry)
    }

    pub fn in_world(&self) -> bool {
        self.is_world_note() || self.entry.kind == "world"
    }

    fn searched(&self) -> bool {
        !matches!(self.note_role(), Some(Role::Session | Role::Transcript))
    }

    pub fn is_note(&self) -> bool {
        self.note.is_some()
    }

    fn has_outline(&self) -> bool {
        self.is_private() && (self.entry.kind == "world" || self.is_note())
    }

    /// The headings of a campaign note, without its title.
    fn headings(&self) -> &[(String, bool)] {
        #[cfg(test)]
        OUTLINES_READ.set(OUTLINES_READ.get() + 1);
        if !self.has_outline() {
            return &[];
        }
        self.outline.get_or_init(|| {
            use crate::note_draft::headings::{LinkHeading, headings};
            let body = world::edit::editor_body(&self.entry.body, &self.entry.name);
            let mut words: Vec<_> = headings(body).iter().map(|h| h.words.clone()).collect();
            if self.is_note() {
                // Also a heading in a quote, which has no section of its own.
                let shown = crate::note_editor::comments::without_comments(body);
                for quoted in world::headings(&shown) {
                    if !words.contains(&quoted) {
                        words.push(quoted);
                    }
                }
            }
            let mut counts = HashMap::new();
            for words in &words {
                *counts.entry(LinkHeading::heading(words)).or_insert(0) += 1;
            }
            let once = |words: &String| counts[&LinkHeading::heading(words)] == 1;
            words
                .into_iter()
                .map(|words| (words.clone(), once(&words)))
                .collect()
        })
    }

    /// The heading that a link's words name.
    fn heading_named(&self, words: &str) -> Option<&str> {
        use crate::note_draft::headings::LinkHeading;
        let names = || self.headings().iter().map(|(name, _)| name.as_str());
        let key = LinkHeading::of_link(words);
        names()
            .find(|name| *name == words)
            .or_else(|| names().find(|name| LinkHeading::heading(name) == key))
    }

    pub(crate) fn source_text(&self) -> Option<u64> {
        self.source_text
    }

    /// A file with this text still holds this World note. After an edit its ID shows that. A plain
    /// note has no ID, so only the same words do.
    pub fn is_still(&self, text: &str) -> bool {
        self.source_text == Some(text_hash(text))
            || self.entry.kind == "world"
                && splat::content::file_id(text).whole() == Some(self.entry.id)
    }

    pub fn is_world_note(&self) -> bool {
        self.note_role() == Some(Role::World)
    }

    pub fn is_private(&self) -> bool {
        self.folder == Folder::Campaign
    }

    pub fn is_builtin(&self) -> bool {
        self.folder == Folder::Builtin
    }

    pub fn note_role(&self) -> Option<Role> {
        self.note.map(|(role, _)| role)
    }

    pub fn summary(&self) -> &str {
        world::lines::summary(&self.lines)
    }

    pub fn source_label(&self) -> Option<&str> {
        match self.folder {
            Folder::Campaign => Some("Campaign"),
            Folder::Builtin => self.name_shared.then_some(BUILTIN_SHORT),
            Folder::Package(_) => Some(self.owner.as_str()),
        }
    }
    pub fn duplicate_name(&self) -> Option<&str> {
        self.duplicate_identity.as_deref()
    }

    pub fn name_with_file(&self) -> String {
        presentation::list_subtitle(&self.entry.name, self.creature_file.as_deref())
    }

    /// Link offers distinguish matching rows themselves and keep the package name.
    pub fn source_detail(&self) -> String {
        self.detail(None, None)
    }

    fn detail(&self, creature_file: Option<&str>, fault: Option<&str>) -> String {
        let mut detail = if self.duplicate_identity.is_some() {
            let subtitle = presentation::list_subtitle(&self.subtitle, self.source_label());
            format!("{} · {subtitle}", self.entry.path)
        } else if let Some(file) = creature_file {
            format!("{file} · {}", self.subtitle)
        } else {
            presentation::list_subtitle(&self.subtitle, self.source_label())
        };
        if let Some(fault) = fault {
            detail = format!("{detail} · {} {fault}", design::icons::WARN);
        }
        match self.summary() {
            "" => detail,
            summary => format!("{detail} · {summary}"),
        }
    }

    pub(crate) fn property_fault(&self) -> Option<String> {
        let words = self.properties.as_ref()?.error.as_ref()?;
        Some(format!("{}: {words}", self.entry.path))
    }

    fn file_keys(&self) -> [String; 2] {
        file_keys(&self.entry.path)
    }
}

pub fn file_keys(path: &str) -> [String; 2] {
    let path = splat::content::links::fold(path.trim_end_matches(".md"));
    let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
    [stem, path]
}

fn suffixes(path: &str) -> impl Iterator<Item = &str> {
    let starts = path.rmatch_indices('/').map(|(slash, _)| slash + 1);
    starts
        .chain([0])
        .map(|start| &path[start..])
        .filter(|end| !end.is_empty())
}

/// Count each suffix once per path, even when many files have one title.
pub struct PathEnds<'a>(HashMap<&'a str, usize>);

impl<'a> PathEnds<'a> {
    pub fn new(all: &[&'a str]) -> Self {
        let mut counts = HashMap::new();
        for end in all.iter().flat_map(|path| suffixes(path)) {
            *counts.entry(end).or_default() += 1;
        }
        Self(counts)
    }

    pub fn own<'p>(&self, path: &'p str) -> Option<&'p str> {
        suffixes(path).find(|end| self.0.get(end) == Some(&1))
    }
}

/// Content that Lookup has and that a copy can take: no owner’s manifest and no source archive.
pub fn is_content(entry: &Entry) -> bool {
    !["package", "campaign", "reference"].contains(&entry.kind.as_str())
}

/// The file's own name or path is `lower`, or an alias of a campaign's `own` file.
fn names_file(entry: &Entry, own: bool, lower: &str) -> bool {
    let mut aliases = world::aliases(entry).into_iter().filter(|_| own);
    file_keys(&entry.path).iter().any(|key| key == lower)
        || aliases.any(|alias| splat::content::links::fold(alias) == lower)
}

/// A file that a name can lead to, and whether it is the campaign's own.
type Named<'a, At> = (At, &'a Entry, bool);

/// Where the value of a World field leads, for World, Lookup and Encounters. A link names a file
/// of the campaign by its name, path or alias, else one of a package by its name or path.
pub(crate) fn world_link<'a, At: Copy>(
    value: &Value,
    exact: impl Fn(&Reference) -> Option<At>,
    named: impl Fn(&str) -> Vec<Named<'a, At>>,
) -> Option<At> {
    let words = |key: &str| value.get(key).and_then(Value::as_str);
    let id = |raw: &str| Uuid::parse_str(raw).ok().map(Reference::Id);
    let key = |raw: &str| Reference::Key(raw.into());
    let only = |found: Vec<At>| <[At; 1]>::try_from(found).ok().map(|[at]| at);
    let Some(raw) = value.as_str().or_else(|| words("link")) else {
        return exact(&words("key").map(key).or_else(|| id(words("id")?))?);
    };
    let Some(Inside { target: link, .. }) = Inside::whole(raw) else {
        let name = splat::content::links::fold(raw);
        let mut found = named(&name);
        found.retain(|(_, entry, _)| splat::content::links::fold(&entry.name) == name);
        let found = found.into_iter().map(|(at, ..)| at).collect();
        return exact(&id(raw).unwrap_or_else(|| key(raw))).or_else(|| only(found));
    };
    let link = splat::content::links::LinkText::of(link);
    if let Some(target) = id(link.name) {
        return exact(&target);
    }
    let name = link.lower()?;
    let mut found = named(&name);
    found.retain(|(_, entry, own)| names_file(entry, *own, &name));
    let own = found.iter().any(|(.., own)| *own);
    found.retain(|(.., private)| *private == own);
    only(found.into_iter().map(|(at, ..)| at).collect())
}

/// The campaign's files that have a name in the index and no entry in the catalogue: its plain
/// notes and the second copies.
fn beside_catalogue(catalogue: &Catalogue, campaign: &Campaign) -> HashMap<String, Vec<Entry>> {
    let mut named: HashMap<_, Vec<_>> = HashMap::new();
    let sessions = catalogue
        .campaign_files
        .as_deref()
        .and_then(|folder| {
            crate::content_workspace::CampaignDocument::from_folder(campaign, folder).ok()
        })
        .and_then(|document| crate::session_notes::folder_of(&document).ok());
    for entry in other_notes(catalogue, campaign, sessions, |_| true) {
        for name in splat::content::links::names_of(&entry) {
            named.entry(name).or_default().push(entry.clone());
        }
    }
    named
}

pub(crate) fn other_notes<'a>(
    catalogue: &'a Catalogue,
    campaign: &'a Campaign,
    sessions: Option<PathBuf>,
    keep: impl Fn(Role) -> bool + 'a,
) -> impl Iterator<Item = Entry> + 'a {
    let sessions =
        sessions.unwrap_or_else(|| campaign.path.join(crate::session_notes::DEFAULT_FOLDER));
    let plain = catalogue.campaign_files.iter();
    let plain = plain.flat_map(|folder| folder.plain_notes());
    let plain = plain.filter_map(move |(path, front)| {
        let (front, file) = (front.as_deref(), campaign.path.join(path));
        let (path, name, role) = world::plain_name(&campaign.path, &sessions, &file, front)?;
        if !keep(role) {
            return None;
        }
        let mut entry = world::note_entry(&path, &name, String::new());
        let front = front.filter(|front| role == Role::World && front.contains("alias"));
        if let world::properties::Properties::Read(fields) =
            world::properties::Properties::read(front)
        {
            entry.fields = fields.into();
        }
        Some(entry)
    });
    let copies = catalogue
        .duplicate_world()
        .map(|copy| copy_for_lookup(catalogue, &copy.entry));
    plain.chain(copies)
}

/// The path identifies each disputed World note. When a registered
/// package keeps the working ID, no private copy can act in its place.
fn copy_for_lookup(catalogue: &Catalogue, entry: &Entry) -> Entry {
    let mut copy = entry.clone();
    if entry.kind == "world" || catalogue.entries.contains_key(&entry.id) {
        copy.id = world::note_id(&entry.path);
    }
    copy
}

/// Whether a link that says `name` can mean another file of the campaign than `own`: by its name, its
/// file or an alias. A plain note counts too.
pub fn another_has_name(catalogue: &Catalogue, campaign: &Campaign, own: Uuid, name: &str) -> bool {
    let name = splat::content::links::fold(name.trim());
    let mut notes = catalogue
        .entries
        .values()
        .filter(|found| found.private && found.owner == campaign.id && found.entry.id != own);
    notes.any(|found| splat::content::links::names_of(&found.entry).contains(&name))
        || beside_catalogue(catalogue, campaign).contains_key(&name)
}

/// The World notes with a creature, and the stat block that each names.
pub fn world_stat_blocks<'a>(
    catalogue: &'a Catalogue,
    campaign: &Campaign,
) -> Vec<(&'a IndexedEntry, &'a Value, Option<Uuid>)> {
    let others = std::cell::LazyCell::new(|| beside_catalogue(catalogue, campaign));
    let named = |name: &str| {
        let found = catalogue.links().files_named(name).into_iter();
        let found = found.filter_map(|entry| catalogue.entries.get(&entry.id));
        let found = found.filter(|found| is_content(&found.entry));
        let found = found.map(|found| (&found.entry, found.private));
        let others = others.get(name).into_iter().flatten();
        let found = found.chain(others.map(|entry| (entry, true)));
        found.map(|(entry, own)| (entry.id, entry, own)).collect()
    };
    let entries = catalogue.entries.values();
    // Only the working entry can supply an NPC under its ID.
    let copies = catalogue
        .duplicate_world()
        .filter(|copy| !catalogue.entries.contains_key(&copy.entry.id));
    let entries = entries.chain(copies);
    let blocks = entries.filter_map(|item| {
        let value = item.entry.fields.get("splat_world")?.get("creature")?;
        if item.entry.kind != "world" || value.as_str().is_some_and(|raw| raw.trim().is_empty()) {
            return None;
        }
        let id = world_link(value, |to| catalogue.resolve(to).ok(), named);
        let creature = |id: &Uuid| {
            let found = catalogue.entries.get(id);
            found.is_some_and(|found| found.entry.kind == "creature")
        };
        Some((item, value, id.filter(creature)))
    });
    blocks.collect()
}

/// The shown name of each session note, by path and by a file name that one note has.
fn session_names<'a>(
    campaign: Option<&Campaign>,
    folder: Option<&std::path::Path>,
    paths: impl Iterator<Item = &'a str>,
) -> HashMap<String, String> {
    let (Some(campaign), Some(folder)) = (campaign, folder) else {
        return HashMap::new();
    };
    let mut stems: HashMap<String, usize> = HashMap::new();
    for [stem, _] in paths.map(file_keys) {
        *stems.entry(stem).or_default() += 1;
    }
    let mut names = HashMap::new();
    let notes = crate::session_notes::notes_in(folder, Some(campaign.files_in(folder)));
    let shared = crate::session_notes::repeated_labels(&notes);
    for note in notes {
        let label = note.label_in(Some(folder), shared.contains(&note.id));
        if let Ok(path) = note.path.strip_prefix(&campaign.path) {
            let [_, path] = file_keys(&path.to_string_lossy().replace('\\', "/"));
            names.insert(path, label.clone());
        }
        let stem = note.link().to_lowercase();
        if stems.get(&stem).is_none_or(|count| *count <= 1) {
            names.insert(stem, label);
        }
    }
    names
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Changed {
    #[default]
    Nothing,
    Notes(BTreeSet<crate::library::FileId>),
    Everything,
}

impl Changed {
    /// A template preview alone can belong to an external folder. The index reports
    /// a change to the campaign’s unreadable files when the new reading lands.
    fn affects_other_readers(&self) -> bool {
        match self {
            Self::Nothing => false,
            Self::Notes(files) => files
                .iter()
                .any(|(_, path)| path != crate::session_notes::TEMPLATES),
            Self::Everything => true,
        }
    }

    pub fn note(campaign: Uuid, path: &str) -> Self {
        Self::file(crate::library::OwnerKey::Campaign(campaign), path)
    }

    /// A canvas came, went or has another name.
    pub fn canvases(campaign: Uuid) -> Self {
        Self::note(campaign, world::canvas::FOLDER)
    }

    /// Only the templates in the session folder need another read.
    pub fn templates(campaign: Uuid) -> Self {
        Self::note(campaign, crate::session_notes::TEMPLATES)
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

fn facets_of(item: &Item) -> Option<creature_filter::Facets> {
    match item.in_world() {
        true => Some(world::facets(&item.entry)),
        false => creature_filter::Facets::of(&item.entry),
    }
}

/// What a search finds of an item beside its text. A session has only its name, and a transcript
/// has none.
fn shelf_words(item: &Item, facets: Option<&creature_filter::Facets>, add: &mut dyn FnMut(&str)) {
    if !item.searched() {
        let name = item.note_role() == Some(Role::Session);
        return add(if name { &item.lower } else { "" });
    }
    let aliases = item.aliases().into_iter().map(str::to_lowercase);
    let names: Vec<_> = [item.lower.clone()].into_iter().chain(aliases).collect();
    add(&names.join("\t"));
    add(&crate::library::index::searched_path(&item.entry.path));
    let label = [item.section.label(), &item.owner];
    fact_words(Some(&item.entry), facets, label, add);
}

/// The facts of an entry, its kind and its source: the Library and Lookup find it by the same.
pub(crate) fn fact_words(
    entry: Option<&Entry>,
    facets: Option<&creature_filter::Facets>,
    label: [&str; 2],
    add: &mut dyn FnMut(&str),
) {
    let kind = entry.map(presentation::kind_words);
    let details = entry.into_iter().flat_map(world_details);
    let facts = facets.into_iter().flat_map(creature_filter::Facets::texts);
    let words = facts.chain(label).chain(kind.as_deref());
    words
        .chain(details.map(|(_, words)| words))
        .for_each(|words| add(&words.to_lowercase()));
}

/// The text without the ids of its links: `dc` is in many ids, and the DM reads none of them.
fn without_ids(text: &str) -> std::borrow::Cow<'_, str> {
    const LONG: usize = 36;
    let id = |at: usize| {
        let start = at.checked_sub(8)?;
        Uuid::try_parse(text.get(start..start + LONG)?).ok()?;
        Some(start..start + LONG)
    };
    let mut shown = String::new();
    let mut from = 0;
    for (at, _) in text.match_indices('-') {
        if let Some(id) = id(at).filter(|id| id.start >= from) {
            shown.push_str(&text[from..id.start]);
            from = id.end;
        }
    }
    match from {
        0 => text.into(),
        _ => (shown + &text[from..]).into(),
    }
}

/// The text that a search reads: of a session or a transcript, only its headings.
fn text_words(item: &Item, add: &mut dyn FnMut(&str)) {
    if item.searched() {
        return add(&without_ids(&item.lower_body));
    }
    for (heading, _) in item.headings() {
        add(&heading.to_lowercase());
    }
}

/// The names that a link can use. A transcript has none.
fn name_words(item: &Item) -> Vec<String> {
    if item.note_role() == Some(Role::Transcript) {
        return Vec::new();
    }
    let aliases = item.aliases().into_iter().map(str::to_lowercase);
    std::iter::once(item.lower.clone()).chain(aliases).collect()
}

#[derive(Default)]
struct Canvases {
    names: Vec<String>,
    labels: matching::Labels,
}

impl Canvases {
    fn new(names: Vec<String>) -> Self {
        let labels = matching::Labels::new(names.iter().map(|name| {
            if world::canvas::link(name, None).is_none() {
                return Vec::new();
            }
            let lower = name.to_lowercase();
            vec![lower.clone(), format!("{lower}.canvas")]
        }));
        Self { names, labels }
    }
}

fn link_texts(item: &Item, add: &mut dyn FnMut(&str)) {
    fn values(value: &Value, add: &mut dyn FnMut(&str)) {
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
    if item.is_private() {
        if item.note_role() == Some(Role::Session) {
            add(&item.lower_body);
            item.session_links.iter().for_each(|words| add(words));
        }
        add(&item.entry.body.to_lowercase());
        crate::link_rename::escaped_paths(&item.entry.body, add);
    }
    // A new campaign note can complete a group or other link in a package.
    if item.is_private() || item.in_world() {
        for (key, value) in item.entry.fields.iter() {
            values(key, add);
            values(value, add);
        }
    }
}

pub(crate) fn world_details(entry: &Entry) -> impl Iterator<Item = (&'static str, &str)> {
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

fn entry_item(
    entry: Entry,
    owner: String,
    folder: Folder,
    duplicate: Option<&DuplicateCopy>,
    session_names: &HashMap<String, String>,
) -> Item {
    let origin = entry_origin(Some(&entry), folder == Folder::Campaign);
    let mut subtitle = presentation::subtitle(&entry);
    if let Some(copy) = duplicate {
        let warning = world::IdentityNoun::of(&entry).warning(copy.count());
        subtitle = format!("{subtitle} · {} {warning}", icons::WARN);
    }
    let mut lower_body = String::new();
    let mut lines = Vec::new();
    if entry.kind == "world" {
        lower_body = crate::body_search::prose(&entry).to_lowercase();
        lines = world::lines::lines(&entry.body, &entry.name, session_names);
    }
    Item {
        owner: if origin == Origin::Sheet {
            "From a character sheet".to_owned()
        } else {
            owner
        },
        folder,
        section: presentation::Section::for_entry(&entry),
        origin,
        duplicate_identity: duplicate.map(|copy| copy.short_path().into()),
        lines,
        picture: (entry.kind == "world")
            .then(|| world::first_picture(&entry.body))
            .flatten(),
        ..Item::plain(entry, subtitle, lower_body)
    }
}

fn finish_world_entry(
    item: &mut Item,
    text: Option<&str>,
    images: &world::Images,
    session_names: &HashMap<String, String>,
) {
    item.source_text = text.map(text_hash);
    if let Some(text) = text.filter(|_| world::stories::is_story(item)) {
        item.reminders = world::stories::read(text);
    }
    item.headings();
    let body = &item.entry.body;
    item.source_heading = crate::content_workspace::first_heading(body).map(Arc::from);
    item.entry.body = world::with_named_links(body, images, session_names, true).into();
}
fn note_item(
    note: world::PlainNote,
    images: &world::Images,
    session_names: &HashMap<String, String>,
) -> Item {
    let subtitle = match note.role {
        Role::World => "World note",
        Role::Session => "Session note",
        Role::Transcript => "Transcript",
    };
    let (body, lines) = world::lines::indexed_note(&note, images, session_names);
    let mut entry = world::note_entry(&note.path, &note.name, body);
    let mut words = String::new();
    if let Some(properties) = &note.properties {
        entry.fields = properties.fields.clone();
        let tags = world::properties::tags(&properties.fields);
        for word in world::aliases(&entry).into_iter().chain(tags) {
            words.push_str(word);
            words.push(' ');
        }
    }
    words.push_str(&splat::content::written::shown(&note.body));
    let item = Item {
        note: Some((note.role, note.session_front)),
        session_links: note.session_links,
        lines,
        source_text: Some(note.source_text),
        properties: note.properties,
        picture: world::first_picture(&note.body),
        ..Item::plain(entry, subtitle.to_owned(), words.to_lowercase())
    };
    item.headings();
    item
}
impl Item {
    fn plain(entry: Entry, subtitle: String, lower_body: String) -> Self {
        Self {
            lower: entry.name.to_lowercase(),
            subtitle,
            owner: CAMPAIGN_OWNER.to_owned(),
            folder: Folder::Campaign,
            section: presentation::Section::World,
            name_shared: false,
            creature_file: None,
            origin: Origin::Own,
            note: None,
            session_links: None,
            duplicate_identity: None,
            lower_body,
            lines: Vec::new(),
            source_text: None,
            source_heading: None,
            reminders: Vec::new(),
            revision: design::memo::Revised::new(()).revision(),
            reading: std::sync::OnceLock::new(),
            properties: None,
            picture: None,
            outline: Default::default(),
            entry,
        }
    }
}

pub const MISSING_LINK: &str = "splat-missing:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikiLink {
    Words(String),
    Link { destination: String, words: String },
}

impl WikiLink {
    /// A real note or canvas takes precedence over an attachment with the same ending.
    pub fn attachment(target: &str, index: Option<&ContentIndex>, from: Option<&NoteFile>) -> bool {
        use splat::content::links::{LinkFile, LinkText};
        LinkText::of(target).file() == LinkFile::Attachment
            && index.is_none_or(|index| matches!(index.resolve_link(target, from), Go::Missing(_)))
    }

    pub fn target(raw: &str) -> String {
        raw.replace(['<', '>'], "")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelativeLink {
    Note(usize, String),
    Canvas(String),
    Missing(String, String),
    /// No path leads to a note, so these words are a name.
    Name(String, String),
}

impl RelativeLink {
    /// The words that lead to the same place in a `[[link]]`.
    pub fn target(self, index: &ContentIndex) -> Result<String, String> {
        match self {
            Self::Note(at, section) => {
                let entry = &index.items[at].entry;
                // A path is a name too, which another folder or a package can have. Only two copies
                // of one note have one id, and then the path tells them apart.
                match index.files_with_id(entry.id) {
                    [_] => Ok(format!("{}{section}", entry.id)),
                    _ => Ok(format!("{}{section}", entry.path.trim_end_matches(".md"))),
                }
            }
            Self::Canvas(name) => Ok(format!("{name}.canvas")),
            Self::Missing(path, section) => Err(format!("{path}{section}")),
            Self::Name(path, section) => Ok(format!("{path}{section}")),
        }
    }
}

/// The heading that `#Log#Day 2` leads to.
fn last_heading(headings: &str) -> String {
    headings.rsplit('#').next().unwrap_or(headings).to_owned()
}

fn from_folder(from: Option<&NoteFile>) -> &str {
    let folder = from.and_then(|file| file.path().rsplit_once('/'));
    folder.map_or("", |(folder, _)| folder)
}

impl ContentIndex {
    pub fn field_suggestions(&self, field: world::InlineField) -> Option<&world::SavedValues> {
        self.field_uses.get(field)
    }

    pub(crate) fn read_as_seen(&self, path: &str) -> Result<Option<String>, String> {
        let campaign = self
            .campaign
            .as_ref()
            .ok_or_else(|| format!("{path} is not in a campaign."))?;
        let before = self.is_current(path);
        let text = world::file_fault::read_note(&campaign.path, path)?;
        Ok((before && self.is_current(path)).then_some(text))
    }

    /// Whether the index read this file of the campaign as it is now.
    pub(crate) fn is_current(&self, path: &str) -> bool {
        self.current_in(Folder::Campaign, path)
    }

    fn root_of(&self, folder: Folder) -> Option<&PathBuf> {
        match folder {
            Folder::Builtin => None,
            Folder::Campaign => self.campaign.as_ref().map(|campaign| &campaign.path),
            Folder::Package(id) => self.modules.iter().find(|m| m.id == id).map(|m| &m.path),
        }
    }

    /// The file on this disk that has the id.
    pub fn path_with_id(&self, id: Uuid) -> Option<PathBuf> {
        let item = &self.items[self.position(id)?];
        Some(self.root_of(item.folder)?.join(&item.entry.path))
    }

    /// The file that claims the id now: in the open campaign, and in the package that has the file
    /// `near`. Ask the index from `checked`, which is as new as the disk.
    pub fn find_on_disk(&self, id: Uuid, near: &Path) -> Result<Option<PathBuf>, String> {
        if let Some(path) = self.path_with_id(id) {
            return Ok(Some(path));
        }
        let modules = self.modules.iter().filter(|m| near.starts_with(&m.path));
        if let Some(module) = modules.max_by_key(|m| m.path.components().count()) {
            let files = splat::content::read_folder(&module.path)?;
            if let Some(path) = files.holder(id) {
                return Ok(Some(module.path.join(path)));
            }
        }
        let Some(campaign) = &self.campaign else {
            return Ok(None);
        };
        // The index leaves out the campaign's own note and each note that it cannot read.
        if let Some(path) = campaign.read_folder()?.holder(id) {
            return Ok(Some(campaign.path.join(path)));
        }
        let Some(folder) = &self.timeline_folder else {
            return Ok(None);
        };
        crate::session_notes::holder(folder, campaign.files_in(folder), id)
    }

    fn current_in(&self, owner: Folder, path: &str) -> bool {
        if owner == Folder::Builtin {
            return true;
        }
        self.root_of(owner).is_some_and(|root| {
            let file = root.join(path);
            world::Stamp::at(&file).is_some_and(|now| self.stamp_of(&file) == Some(now))
        })
    }

    /// Check only the chosen file. A restored note or an external session can have
    /// the same text without a matching stamp in the campaign folder.
    pub fn still_holds(&self, item: &Item) -> bool {
        let path = &item.entry.path;
        self.current_in(item.folder, path)
            || item.is_private()
                && self.campaign.as_ref().is_some_and(|campaign| {
                    world::file_fault::read_indexed_note(campaign, path)
                        .is_ok_and(|text| item.is_still(&text))
                })
    }

    /// The stamp that a file of the campaign or a package had at this read.
    pub fn stamp_of(&self, file: &std::path::Path) -> Option<world::Stamp> {
        self.files_seen.get(file).copied()
    }

    fn link_words(&self) -> &matching::LiteralIndex {
        self.link_words.get_or_init(|| {
            matching::LiteralIndex::new(self.items.len(), |at, add| {
                link_texts(&self.items[at], add)
            })
        })
    }

    /// Only campaign files can take part in a rename or Undo.
    pub(crate) fn linking_candidates(&self, needle: &str) -> Vec<usize> {
        self.link_words()
            .holding_phrase(needle)
            .into_iter()
            .filter(|&at| self.items[at].is_private())
            .filter(|&at| {
                let mut found = false;
                link_texts(&self.items[at], &mut |words| {
                    found |= words.contains(needle)
                });
                found
            })
            .collect()
    }

    /// The path that a link in this file counts to, as the index has it: in the campaign, or from the
    /// root of the disk. The folder of the sessions can be outside the campaign.
    pub(crate) fn placed(
        &self,
        link: &splat::content::links::RelativePath,
        from: Option<&NoteFile>,
    ) -> Option<String> {
        let root = self.campaign.as_ref().map(|campaign| &*campaign.path);
        let folder = from_folder(from);
        let inside = link.placed_in(root.unwrap_or("".as_ref()), folder);
        inside.or_else(|| link.placed(folder))
    }

    /// The folder whose files a link in `from` leads to first: an entry of a package leads to its
    /// package.
    fn folder_of(&self, from: Option<&NoteFile>) -> Folder {
        let from = from.and_then(|file| self.at_file(file.id(), file.path()));
        from.map_or(Folder::Campaign, |at| self.items[at].folder)
    }

    /// The note at a path that a link in `from` counts to.
    fn at_placed(&self, path: &str, from: Option<&NoteFile>) -> Option<usize> {
        self.at_path_in(self.folder_of(from), path)
    }

    /// Where the destination of a Markdown link leads: the file at that path from the folder of the
    /// note, then the file at that path from the top of the package or the campaign, then a name.
    pub fn relative_link(
        &self,
        destination: &str,
        from: Option<&NoteFile>,
    ) -> Option<RelativeLink> {
        use splat::content::links::RelativePath;
        if let Some(link) = RelativePath::canvas(destination) {
            let placed = self.placed(&link, from);
            let canvas = world::canvas::linked(&self.canvases.names, &link.path, placed.as_deref());
            return Some(match canvas {
                Some(name) => RelativeLink::Canvas(name.clone()),
                None => RelativeLink::Missing(link.path, link.section),
            });
        }
        let link = RelativePath::of(destination)?;
        let placed = self.placed(&link, from);
        if let Some(at) = placed
            .as_deref()
            .and_then(|path| self.at_placed(path, from))
        {
            return Some(RelativeLink::Note(at, link.section));
        }
        if link.only_placed() {
            // Outside the campaign, the DM's words say more than a path from the root of the disk.
            let shown = placed.filter(|placed| !placed.starts_with('/'));
            let shown = shown.unwrap_or_else(|| link.path.clone());
            return Some(RelativeLink::Missing(shown, link.section));
        }
        let top = self.at_placed(&link.path, from);
        Some(match top.or_else(|| self.at_path(&link.path)) {
            Some(at) => RelativeLink::Note(at, link.section),
            None => RelativeLink::Name(link.path, link.section),
        })
    }

    pub fn changed_note(&self, id: Uuid) -> Changed {
        match (&self.campaign, self.position(id)) {
            (Some(campaign), Some(at)) => Changed::note(campaign.id, &self.items[at].entry.path),
            _ => Changed::Everything,
        }
    }

    pub fn condition_rule(&self, condition: &str) -> Option<usize> {
        let name = splat_content::combat::official_condition(condition)?;
        let wanted = format!("{} [condition]", name.to_lowercase());
        self.titled(&wanted).next()
    }

    /// The name and the words of a condition's rule, without the heading that repeats the name.
    pub fn condition_text(&self, condition: &str) -> Option<(String, String)> {
        let entry = &self.items.get(self.condition_rule(condition)?)?.entry;
        let body = crate::body_search::visible_body(entry);
        let sections = presentation::entry_sections(Some(entry), &body, &entry.name);
        // The values that Splat reads are no words of the rule.
        let sections = sections.iter();
        let sections = sections.filter(|section| !splat::content::has_data_marker(section.body));
        let texts = sections.map(|section| {
            let text = presentation::overview_markdown(section.body);
            match ["Source text", "Overview", entry.name.as_str()].contains(&&*section.title) {
                true => text,
                false => format!("**{}**\n\n{text}", section.title),
            }
        });
        Some((entry.name.clone(), Vec::from_iter(texts).join("\n\n")))
    }

    pub fn npc_tables(&self) -> crate::npc_generator::Tables {
        crate::npc_generator::Tables::read(self.bodies_of(Item::in_world))
    }

    /// The path and the body of the campaign's own files, by path.
    fn bodies_of(&self, wanted: impl Fn(&Item) -> bool) -> Vec<(&str, &str)> {
        let own = self
            .items
            .iter()
            .filter(|item| item.is_private() && wanted(item));
        let bodies = own.map(|item| (item.entry.path.as_str(), item.entry.body.as_ref()));
        let mut bodies: Vec<_> = bodies.collect();
        bodies.sort_unstable();
        bodies
    }

    pub fn note_faults(&self) -> &world::NoteFaults {
        self.note_faults.get_or_init(|| world::NoteFaults::of(self))
    }

    pub fn result_detail(&self, at: usize) -> String {
        let item = &self.items[at];
        let world = item.entry.kind == "world";
        let words = world.then(|| world::broken_links(item, self)).flatten();
        item.detail(item.creature_file.as_deref(), words.as_deref())
    }

    pub fn loot_sources(&self) -> Arc<splat_campaign::loot::Sources> {
        self.loot_sources_ref().clone()
    }

    fn loot_sources_ref(&self) -> &Arc<splat_campaign::loot::Sources> {
        self.loot.get_or_init(|| {
            let items = (0..self.items.len())
                .filter_map(|at| self.loot_item(at))
                .collect();
            Arc::new(splat_campaign::loot::Sources {
                tables: splat_campaign::loot::Tables::in_campaign(self.bodies_of(|_| true)),
                items: Arc::new(items),
            })
        })
    }

    fn loot_item(&self, at: usize) -> Option<splat_campaign::loot::Item> {
        #[cfg(test)]
        LOOT_CANDIDATES.set(LOOT_CANDIDATES.get() + 1);
        let item = &self.items[at];
        if item.entry.kind != "item" || !self.usable_in_play(item) {
            return None;
        }
        let link = self.link_to(at);
        let target = Inside::whole(&link)?.target;
        if !matches!(self.resolve_link(target, None), Go::Item(found, _) if found == at) {
            return None;
        }
        Some(splat_campaign::loot::Item {
            name: item.entry.name.clone(),
            path: item.entry.path.clone(),
            lower: item.lower.clone(),
            link,
            detail: item.source_detail(),
            source: if item.is_private() {
                "Campaign".into()
            } else {
                item.owner.clone()
            },
            facts: creature_filter::Facets::of(&item.entry).unwrap_or_default(),
        })
    }

    pub(crate) fn world_target(&self, entry: &Entry, key: &str) -> Option<usize> {
        let at = self.world_value_target(entry.fields.get("splat_world")?.get(key)?)?;
        (key != "creature" || self.items[at].entry.kind == "creature").then_some(at)
    }

    pub(crate) fn named_relationship_target(&self, link: &str) -> Option<usize> {
        let target = Inside::whole(link)?.target;
        match self.resolve_link(target, None) {
            Go::Item(at, _) if self.items[at].in_world() => Some(at),
            _ => None,
        }
    }

    /// The choice that a World value leaves open: several notes have the name of its link.
    pub fn name_choice(&self, value: &Value) -> Option<card::Destination> {
        let link = value.as_str().or_else(|| value.get("link")?.as_str())?;
        let to = self.note_link(Inside::whole(link)?.target, None);
        matches!(to, card::Destination::Several { .. }).then_some(to)
    }

    pub fn residents(&self, id: Uuid) -> &[usize] {
        self.residents.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn groups_of(&self, entry: &Entry) -> &[(String, Option<usize>)] {
        self.groups.get(&entry.id).map_or(&[], Vec::as_slice)
    }

    pub fn members(&self, id: Uuid) -> &[usize] {
        self.members.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The dated notes about a note, in History order.
    pub fn history_of(&self, id: Uuid) -> Vec<usize> {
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
        self.sort_events(&mut events);
        events.dedup();
        events
    }

    /// Parse each date once. Loose dates come last. Break ties by title,
    /// then by file position.
    fn sort_events(&self, events: &mut [usize]) {
        events.sort_by_cached_key(|&at| {
            let entry = &self.items[at].entry;
            (
                std::cmp::Reverse(world::when(entry).and_then(world::ago)),
                self.items[at].lower.as_str(),
                at,
            )
        });
    }

    pub(crate) fn type_folder(&self, kind: &world::WorldType) -> Option<String> {
        self.world_lists.type_folders.preferred(kind)
    }

    pub(crate) fn world_value_target(&self, value: &Value) -> Option<usize> {
        self.world_target_among(value, |_| true)
    }

    /// Where the value of a World field leads once the note at `gone` is not there.
    pub(crate) fn world_value_target_without(&self, value: &Value, gone: usize) -> Option<usize> {
        self.world_target_among(value, |at| at != gone)
    }

    fn world_target_among(&self, value: &Value, there: impl Fn(usize) -> bool) -> Option<usize> {
        let named = |name: &str| {
            let item = |at: usize| (at, &self.items[at].entry, self.items[at].is_private());
            let found = self.named_items(name).filter(|&at| there(at));
            found.map(item).collect()
        };
        let exact = |to: &Reference| self.position_of(to).filter(|&at| there(at));
        world_link(value, exact, named)
    }

    /// Whether the value of a World field leads to this new note, once it is there.
    pub(crate) fn will_lead_to(&self, value: &Value, new: &Entry) -> bool {
        let named = |words: &str| {
            let item = |at: usize| (Some(at), &self.items[at].entry, self.items[at].is_private());
            let items = self.named_items(words).map(item);
            items.chain([(None, new, true)]).collect()
        };
        world_link(value, |to| self.position_of(to).map(Some), named) == Some(None)
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.parents.of(self.position(id)?)
    }

    pub fn place_choices(&self, id: Uuid) -> Vec<usize> {
        let choices = || {
            let entry = &self.items[self.position(id)?].entry;
            let link = entry.fields.get("splat_world")?.get("in")?.as_str()?;
            let target = Inside::whole(link)?.target;
            match self.resolve_link(target, Some(&NoteFile::of(entry))) {
                Go::Many(choices, _) => Some(choices),
                _ => None,
            }
        };
        choices().unwrap_or_default()
    }

    /// For a note that shares its name, the end of the folder that tells it apart.
    pub fn shared_folder(&self, at: usize) -> Option<&str> {
        self.shared_folder_among(at, self.titled(&self.items[at].lower))
    }

    fn shared_folder_among(&self, at: usize, named: impl Iterator<Item = usize>) -> Option<&str> {
        self.shared_path(at, self.folder_ends(named).as_ref())
    }

    fn parent_folder(&self, at: usize) -> &str {
        self.items[at]
            .entry
            .path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder)
    }

    fn folder_ends(&self, named: impl Iterator<Item = usize>) -> Option<PathEnds<'_>> {
        let folders: Vec<_> = named
            .filter(|&at| self.items[at].is_private() && self.items[at].in_world())
            .map(|at| self.parent_folder(at))
            .collect();
        (folders.len() >= 2).then(|| PathEnds::new(&folders))
    }

    fn shared_path<'a>(&'a self, at: usize, ends: Option<&PathEnds<'_>>) -> Option<&'a str> {
        let item = &self.items[at];
        if !item.is_private() || !item.in_world() {
            return None;
        }
        let path = &item.entry.path;
        Some(ends?.own(self.parent_folder(at)).unwrap_or(path))
    }

    pub(crate) fn plain_properties(&self, path: &str) -> Option<&Arc<world::properties::Cached>> {
        let item = &self.items[self.position(world::note_id(path))?];
        item.properties.as_ref()
    }

    pub fn shown_name(&self, at: usize) -> String {
        self.with_folder(at, self.shared_folder(at))
    }

    /// While indexing a batch, count shared folder endings once for each title.
    pub fn shared_folders<'a>(&'a self) -> impl FnMut(usize) -> Option<&'a str> + 'a {
        let mut titles = HashMap::new();
        move |at| {
            let lower = &self.items[at].lower;
            let ends = titles
                .entry(lower)
                .or_insert_with(|| self.folder_ends(self.titled(lower)));
            self.shared_path(at, ends.as_ref())
        }
    }

    pub(crate) fn shown_names(&self) -> impl FnMut(usize) -> String + '_ {
        let mut folder = self.shared_folders();
        move |at| self.with_folder(at, folder(at))
    }

    fn with_folder(&self, at: usize, folder: Option<&str>) -> String {
        let entry = &self.items[at].entry;
        match folder {
            Some(folder) => format!("{} ({folder})", entry.name),
            None => self.name_of(&self.items[at]).to_owned(),
        }
    }

    pub fn shared_link_name(&self, words: &str) -> bool {
        self.named_items(words).nth(1).is_some()
    }

    /// The places that hold this one, the nearest first. In a loop, each of them one time.
    pub(crate) fn places_above(&self, place: usize) -> Vec<usize> {
        let mut above = Vec::new();
        let mut seen = HashSet::new();
        let mut next = self.parents.of(place);
        while let Some(at) = next.filter(|&at| seen.insert(at)) {
            above.push(at);
            next = self.parents.of(at);
        }
        above
    }

    pub fn in_place_loop(&self, id: Uuid) -> bool {
        self.position(id).is_some_and(|at| self.parents.in_loop(at))
    }

    pub(crate) fn place_loop_words(&self, id: Uuid) -> Option<String> {
        let at = self.position(id)?;
        if !self.parents.in_loop(at) {
            return None;
        }
        let mut notes = self.places_above(at);
        notes.rotate_right(1);
        let name = |turn: usize| &self.items[notes[turn % notes.len()]].entry.name;
        let parts: Vec<String> = (0..notes.len())
            .map(|turn| format!("{} is in {}", name(turn), name(turn + 1)))
            .collect();
        Some(format!("{}. Change one of them.", parts.join(", and ")))
    }

    pub fn files_with_key(&self, key: &str) -> &[usize] {
        self.tables.key_files.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn files_with_id(&self, id: Uuid) -> &[usize] {
        self.tables.id_files.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn position_of(&self, reference: &Reference) -> Option<usize> {
        match reference {
            Reference::Id(id) => self.position(*id),
            Reference::Key(key) => self.files_with_key(key).last().copied(),
        }
    }

    pub fn follow(&self, target: &str, from: &Item) -> Go {
        self.resolve_link(target, Some(&NoteFile::of(&from.entry)))
    }

    pub fn resolve_link(&self, target: &str, from: Option<&NoteFile>) -> Go {
        use splat::content::links::{Leads, LinkText, RelativePath, leads_to};
        let target = Inside::of(target).target;
        let link = LinkText::of(target);
        if let Some(id) = link.event() {
            return Go::Timeline(id.into());
        }
        if let Some(relative) = RelativePath::wiki(link.name) {
            let placed = self.placed(&relative, from);
            return match placed
                .as_deref()
                .and_then(|path| self.at_placed(path, from))
            {
                Some(at) => Go::Item(at, link.heading.map(last_heading)),
                None => self.canvas_or_missing(placed.as_deref(), link.name),
            };
        }
        let (leads, link) = leads_to(self, target);
        let heading = link.heading.map(last_heading);
        match leads {
            Leads::Own if from.is_some() => Go::Own(heading),
            Leads::Own => Go::Missing(target.into()),
            Leads::One(at) => Go::Item(at, heading),
            Leads::Many(found) => Go::Many(found, heading),
            Leads::Missing => self.canvas_or_missing(None, link.name),
        }
    }

    fn canvas_or_missing(&self, placed: Option<&str>, name: &str) -> Go {
        let canvas = world::canvas::linked(&self.canvases.names, name, placed);
        canvas.map_or_else(|| Go::Missing(name.into()), |name| Go::Canvas(name.clone()))
    }

    /// The names of the canvases, in order.
    pub fn canvases(&self) -> &[String] {
        &self.canvases.names
    }

    /// A canvas name takes precedence over a match in its file extension.
    pub fn canvases_named(
        &self,
        words: &str,
    ) -> impl Iterator<Item = ((u8, usize), usize)> + use<> {
        let ranked = self.canvases.labels.with_fallback(words);
        ranked
            .into_iter()
            .flat_map(|(fit, rows)| rows.into_iter().map(move |at| (fit, at as usize)))
    }

    pub fn link_to(&self, position: usize) -> String {
        self.link_to_section(position, None)
    }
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
        let fits = |path: &&str| !path.is_empty() && !path.contains("]]") && finds(path);
        let path = Some(path).filter(fits);
        let target = if item.is_private() {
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

    pub fn body_links(body: &str) -> impl Iterator<Item = (usize, String)> {
        let shown = |(at, _): &(usize, String)| {
            let start = body[..*at].rfind('\n').map_or(0, |end| end + 1);
            let line = body[start..].lines().next().unwrap_or_default();
            !presentation::hidden_provenance_line(line)
        };
        world::links_in(body).into_iter().filter(shown)
    }

    pub fn broken_link_count(&self, body: &str, from: &NoteFile) -> usize {
        Self::body_links(body)
            .filter(|(_, target)| self.link_is_missing(target, from))
            .count()
    }

    /// Check the wiki link as written. Stripping .md first would turn a note
    /// such as Bestiary.html.md into a handout.
    pub fn link_is_missing(&self, target: &str, from: &NoteFile) -> bool {
        use splat::content::links::{LinkFile, LinkText};
        LinkText::of(target).file() != LinkFile::Attachment && self.note_is_missing(target, from)
    }

    pub(crate) fn note_is_missing(&self, target: &str, from: &NoteFile) -> bool {
        let page = splat::content::links::LinkText::of(target)
            .name
            .trim_start_matches("../")
            .trim_end_matches(".md");
        matches!(self.resolve_link(target, Some(from)), Go::Missing(_))
            && !splat::content::builtin::entries().iter().any(|entry| {
                entry.path.trim_end_matches(".md")
                    == page.strip_prefix("srd-5.2.1/").unwrap_or(page)
            })
    }

    pub(crate) fn usable_in_play(&self, item: &Item) -> bool {
        item.is_private()
            || self
                .usable
                .as_ref()
                .is_none_or(|usable| usable.contains(&item.entry.id))
    }

    pub fn world_pages(&self) -> &imbl::Vector<usize> {
        &self.tables.world
    }

    /// Every item with this name, file name, path or alias, in lower case.
    pub(crate) fn named_items(&self, lower: &str) -> impl Iterator<Item = usize> + use<'_> {
        self.tables.names.get(lower).into_iter().flatten().copied()
    }

    /// The items whose own name this is, in lower case.
    fn titled<'a>(&'a self, lower: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.named_items(lower)
            .filter(move |&at| self.items[at].lower == lower)
    }

    pub fn at_location(&self, folder: Folder, path: &str) -> Option<usize> {
        let [_, name] = file_keys(path);
        self.named_items(&name).find(|&at| {
            let item = &self.items[at];
            item.folder == folder && item.entry.path == path
        })
    }

    pub fn has_file_named(&self, stem: &str) -> bool {
        let name = splat::content::links::fold(stem);
        self.named_items(&name).any(|at| {
            let item = &self.items[at];
            item.is_private() && names_file(&item.entry, true, &name)
        })
    }

    /// A reading can give the document its own title.
    pub fn reader_title<'a>(&'a self, item: &'a Item) -> &'a str {
        item.reading()
            .map_or_else(|| self.name_of(item), |reading| &reading.title)
    }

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

    fn change_since(&self, generation: u64) -> Option<&WorldChange> {
        let (since, change) = self.change.as_ref()?;
        (*since == generation).then_some(change)
    }

    /// Replacements that preserve positions, membership and order.
    pub fn changed_since(&self, generation: u64) -> Option<&[usize]> {
        match self.change_since(generation)? {
            WorldChange::Replaced(notes) => Some(notes),
            WorldChange::Added { .. } | WorldChange::Catalogue(_) => None,
        }
    }

    /// One new plain World file. Old positions remain valid, but ranks and links can change.
    pub fn added_since(&self, generation: u64) -> Option<usize> {
        self.added_with_sources(generation).map(|(at, _)| at)
    }

    /// A new note and the old World rows whose warnings or story links can change.
    pub fn added_with_sources(&self, generation: u64) -> Option<(usize, &[usize])> {
        match self.change_since(generation)? {
            WorldChange::Added { at, sources } => Some((*at, sources)),
            WorldChange::Replaced(_) | WorldChange::Catalogue(_) => None,
        }
    }

    pub(crate) fn changed_links(&self, since: u64) -> Option<&HashSet<String>> {
        let (before, changed) = self.changed_links.as_ref()?;
        (*before == since).then_some(changed)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn errors_for(&self, path: &str) -> impl Iterator<Item = &String> {
        let prefix = format!("{path}:");
        let first = self.errors.binary_search(&prefix).unwrap_or_else(|at| at);
        (first..self.errors.len())
            .map(|at| &self.errors[at])
            .take_while(move |error| error.starts_with(&prefix))
    }

    pub fn image(&self, target: &str) -> world::ImageFound<'_> {
        self.images.find(target)
    }

    /// The picture that stands for a World note: the one of its field, else the first in its text.
    /// Gives its name in the note, and the file.
    pub fn picture<'a>(&'a self, item: &'a Item) -> Option<(&'a str, &'a std::path::Path)> {
        let named = Some(&item.entry).filter(|entry| entry.kind == "world");
        let named = named.and_then(world::image_target);
        let name = named.or(item.picture.as_deref())?;
        match self.images.find(name) {
            world::ImageFound::Found(path) => Some((name, path)),
            _ => None,
        }
    }

    pub fn portrait(&self, text: &str) -> Option<std::path::PathBuf> {
        match self.images.find(&world::first_image(text)?) {
            world::ImageFound::Found(path) => Some(path.to_path_buf()),
            world::ImageFound::Several(..)
            | world::ImageFound::Outside(_)
            | world::ImageFound::Missing => None,
        }
    }

    pub fn wiki_link(&self, target: &str, embed: bool, from: Option<&NoteFile>) -> WikiLink {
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
        let creature = Uuid::parse_str(&target).ok().and_then(|id| {
            let [at] = self.files_with_id(id) else {
                return None;
            };
            let entry = &self.items[*at].entry;
            (entry.kind == "creature").then(|| entry.name.clone())
        });
        WikiLink::Link {
            words: creature.unwrap_or_else(|| world::link_words(&target, &self.session_names)),
            destination: self.link_url(&target, from),
        }
    }

    /// The address of a note link: another scheme when no note has the name.
    pub fn link_url(&self, target: &str, from: Option<&NoteFile>) -> String {
        let prefix = match self.resolve_link(target, from) {
            Go::Missing(_) => MISSING_LINK,
            _ => crate::markdown_view::NOTE_LINK,
        };
        format!("{prefix}{target}")
    }

    /// Creatures of packages that the campaign does not use: package, id, name and owner.
    pub fn unused_creatures(
        &self,
        ctx: &StateContext,
        query: &str,
    ) -> Arc<Vec<(Uuid, Uuid, String, String)>> {
        let key = crate::state_context::Slot::<(u64, String, Arc<Vec<_>>)>::new("unused_creatures");
        if let Some((generation, words, found)) = ctx.get(key)
            && (generation, words.as_str()) == (self.generation, query)
        {
            return found;
        }
        if query.trim().is_empty() {
            return Arc::default();
        }
        let answer = self.shelf.look(Asked::read(query), &(), None);
        let shown = &answer.typed & self.tables.unused_creatures.as_ref();
        let found = self
            .ordered(&answer, shown, false)
            .take(5)
            .map(|at| &self.items[at]);
        let found = found.filter_map(|item| {
            let Folder::Package(owner) = item.folder else {
                return None;
            };
            Some((
                owner,
                item.entry.id,
                item.entry.name.clone(),
                item.owner.clone(),
            ))
        });
        let found = Arc::new(found.collect());
        ctx.set(key, (self.generation, query.to_owned(), Arc::clone(&found)));
        found
    }
    pub fn campaign_dependencies(&self, entry: &Entry) -> Vec<usize> {
        let references = match splat::content::required_references(entry) {
            splat::content::Requirements::Known(references) => references,
            splat::content::Requirements::Unknown(_) => Vec::new(),
        };
        let reading = entry.reading().ok().flatten();
        let related = reading.iter().flat_map(|reading| reading.related.keys());
        let related = related.map(|target| {
            let id = Uuid::parse_str(target);
            id.map_or_else(|_| Reference::Key(target.clone()), Reference::Id)
        });
        let references = references.into_iter().chain(related);
        let mut found: BTreeSet<usize> = references
            .filter_map(|reference| self.position_of(&reference))
            .collect();
        for (_, target) in world::links_in(&entry.body) {
            match self.resolve_link(&target, Some(&NoteFile::of(entry))) {
                Go::Item(at, _) => found.extend([at]),
                Go::Many(many, _) => found.extend(many),
                _ => {}
            }
        }
        let own = |item: &Item| item.is_private() && !item.is_note() && item.entry.id != entry.id;
        found
            .into_iter()
            .filter(|&at| own(&self.items[at]))
            .collect()
    }

    pub(crate) fn location_names(entry: &Entry) -> impl Iterator<Item = &str> {
        std::iter::once(entry.name.as_str()).chain(world::aliases(entry))
    }

    pub fn place_named(&self, lower: &str) -> Option<&Entry> {
        self.place_named_without(lower, None)
    }

    /// The same once the note at `gone` is not there.
    pub(crate) fn place_named_without(&self, lower: &str, gone: Option<usize>) -> Option<&Entry> {
        let mut found = self
            .named_items(lower)
            .filter(|&at| Some(at) != gone)
            .filter_map(|at| self.items[at].location())
            .filter(|entry| Self::location_names(entry).any(|name| name.to_lowercase() == lower));
        let entry = found.next()?;
        found.next().is_none().then_some(entry)
    }

    pub fn place_suggestions<'a>(&'a self, lower: &'a str) -> impl Iterator<Item = &'a str> {
        let mut named = (*self.locations).clone();
        if !lower.is_empty() {
            named &= self.name_words.holding(lower);
        }
        self.tables
            .by_name
            .select(named)
            .positions()
            .filter_map(|at| self.items[at].location())
            .filter_map(move |entry| {
                Self::location_names(entry).find(|name| name.to_lowercase().contains(lower))
            })
    }

    pub fn inside(&self, entry: &Entry) -> Vec<usize> {
        if entry.kind != "world" {
            return Vec::new();
        }
        self.parents.inside(entry.id).to_vec()
    }

    pub fn mentions_of(&self, id: Uuid) -> Vec<usize> {
        self.mention_pages(id).map(|(at, _)| at).collect()
    }

    /// The names that lead to an entry from words without a link, in lower case.
    fn plain_names(entry: &Entry) -> impl Iterator<Item = String> {
        let names = (entry.kind == "world").then(|| Self::location_names(entry));
        names.into_iter().flatten().map(str::to_lowercase)
    }

    /// Words with this name and no link lead to no other item.
    pub fn names_only(&self, name: &str, at: usize) -> bool {
        let lower = name.trim().to_lowercase();
        let mut others = self.named_items(&lower).filter(|&other| other != at);
        others.all(|other| Self::plain_names(&self.items[other].entry).all(|name| name != lower))
    }

    pub fn world_changes(&self, session_note: &std::path::Path) -> Vec<(usize, &Line)> {
        let Some(campaign) = &self.campaign else {
            return Vec::new();
        };
        self.lines_about(NoteFile::session(&campaign.path, session_note).id())
            .filter_map(|mention| {
                let line = &self.items[mention.source].lines[mention.line?];
                (self.items[mention.source].entry.kind == "world" && line.log)
                    .then_some((mention.source, line))
            })
            .collect()
    }

    pub(crate) fn mention_pages(&self, id: Uuid) -> impl Iterator<Item = (usize, &[Mention])> {
        self.mentions
            .range((id, 0)..=(id, usize::MAX))
            .map(|(&(_, at), lines)| {
                #[cfg(test)]
                MENTIONS_VISITED.set(MENTIONS_VISITED.get() + lines.len());
                (at, lines.as_ref())
            })
    }

    pub(crate) fn is_mentioned(&self, id: Uuid) -> bool {
        self.mention_pages(id).next().is_some()
    }

    pub fn lines_about(&self, id: Uuid) -> impl Iterator<Item = &Mention> {
        self.mention_pages(id).flat_map(|(_, lines)| lines)
    }

    pub fn unique_first(&self, mut ranked: impl Iterator<Item = usize>, words: &str) -> bool {
        let mut tier = || self.items[ranked.next()?].name_match(words);
        let first = tier().filter(|_| !words.is_empty());
        first.is_some_and(|(first, _)| tier().is_none_or(|(second, _)| first < second))
    }

    /// The words that a result shows beside its name: a line of its text, or another name or fact.
    /// `kept` is a path that the row already shows.
    pub fn excerpt(&self, answer: &Answer, at: usize, kept: &str) -> Option<search::Excerpt> {
        let (item, number) = (&self.items[at], at as u32);
        let terms = answer.words_beside(number, &item.lower);
        if terms.is_empty() {
            return None;
        }
        if !item.in_world() {
            let line = Item::entry_match_line(&item.entry, item.reading(), &terms);
            return line.map(|line| (line, None));
        }
        let rank = |alias: &&str| answer.name_rank(number, &alias.to_lowercase(), false);
        let aliases = item.aliases().into_iter();
        let aliases = aliases.filter_map(|alias| Some((rank(&alias)?, alias)));
        if let Some((_, alias)) = aliases.min() {
            return Some((format!("Alias · {alias}"), None));
        }
        let path = &item.entry.path;
        if answer.all_in(number, &path.to_lowercase()) {
            return (kept != path).then(|| (format!("File · {path}"), None));
        }
        let mut lines = item.lines.iter();
        if let Some((shown, passage)) = lines.find_map(|line| line.search_excerpt(&terms)) {
            return Some((shown, Some(passage)));
        }
        world_details(&item.entry).find_map(|(label, words)| {
            let line = matching::match_line([words], &terms)?;
            Some((format!("{label} · {line}"), None))
        })
    }

    pub fn world_facets_of(&self, position: usize) -> Option<&creature_filter::Facets> {
        let facets = self.facets.get(position)?;
        facets.as_ref().filter(|_| self.items[position].in_world())
    }

    pub fn location_tree(&self, locations: &[usize]) -> Vec<(usize, usize)> {
        self.parents.location_tree(locations)
    }

    pub fn has_contents(&self, id: Uuid) -> bool {
        !self.parents.inside(id).is_empty()
    }

    pub fn contents(&self, place: Uuid, nested: bool) -> matching::shelf::RoaringBitmap {
        self.parents
            .contents(place, nested, |at| self.items[at].entry.id)
    }

    pub fn duplicate_copies(&self, item: &Item) -> Option<&[DuplicateCopy]> {
        self.duplicate_world
            .get(&item.entry.path)
            .filter(|_| item.is_private())
            .map(AsRef::as_ref)
    }

    pub fn repair_users(&self, id: Uuid) -> &crate::library::RepairUsers {
        static EMPTY: std::sync::LazyLock<crate::library::RepairUsers> =
            std::sync::LazyLock::new(Default::default);
        self.repair_users.get(&id).unwrap_or(&EMPTY)
    }

    pub fn world_copies(&self, id: Uuid) -> Option<&[DuplicateCopy]> {
        self.duplicate_world_ids.get(&id).map(AsRef::as_ref)
    }

    pub fn missing_world_note(&self, id: Uuid) -> bool {
        self.files_with_id(id).is_empty() && self.world_copies(id).is_none()
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        self.files_with_id(id).last().copied()
    }

    /// The one file with the id. A sync conflict can leave several with other numbers. No act can
    /// know which one the DM means, so the answer names them.
    pub fn one_file(&self, id: Uuid) -> Result<usize, String> {
        match self.files_with_id(id) {
            [at] => Ok(*at),
            [] => Err("Lookup does not have this entry any more.".to_owned()),
            [first, ..] => {
                let files = self.files_with_id(id).iter();
                let paths: Vec<_> = files
                    .map(|at| self.items[*at].entry.path.as_str())
                    .collect();
                Err(format!(
                    "Several files have the id of {}: {}. Make one of them a separate entry first.",
                    self.items[*first].entry.name,
                    paths.join(", ")
                ))
            }
        }
    }

    pub fn at_file(&self, id: Uuid, path: &str) -> Option<usize> {
        let exact = |at: &usize| self.items[*at].entry.path == path;
        self.files_with_id(id).iter().copied().find(exact)
    }

    pub fn entry_file(&self, position: usize) -> Option<EntryFile> {
        let Item { entry, folder, .. } = &**self.items.get(position)?;
        Some(EntryFile {
            folder: *folder,
            path: entry.path.clone(),
            id: entry.id,
            heading: None,
        })
    }
    pub fn at_entry_file(&self, file: &EntryFile) -> Result<usize, String> {
        let same = |at: &usize| {
            let item = &self.items[*at];
            // A copy with the id of another file has an id of its own here.
            let written = item.entry.fields.get("splat_id").and_then(Value::as_str);
            let written = written.filter(|_| item.duplicate_identity.is_some());
            item.entry.id == file.id
                || written.and_then(|id| Uuid::parse_str(id).ok()) == Some(file.id)
        };
        let Some(at) = self.at_location(file.folder, &file.path).filter(same) else {
            return Err(match self.position(file.id) {
                Some(other) if self.items[other].folder != file.folder => format!(
                    "Another file claims this entry’s id, and Splat reads that one ({}). Repair \
                     the copy in the Library first.",
                    self.items[other].owner
                ),
                _ => "Lookup does not hold that entry, so no link can name it.".to_owned(),
            });
        };
        match &file.heading {
            Some(heading) if !self.items[at].headings().iter().any(|(h, _)| h == heading) => {
                Err(format!("The heading “{heading}” is gone from the note."))
            }
            _ => Ok(at),
        }
    }
    pub fn campaign_file(&self, campaign: Uuid, path: &str) -> Option<usize> {
        self.campaign.as_ref().filter(|own| own.id == campaign)?;
        self.at_location(Folder::Campaign, path)
    }

    pub fn at_path(&self, path: &str) -> Option<usize> {
        self.at_path_in(Folder::Campaign, path)
    }

    /// The note at this path of the campaign or of one package. The case of letters decides only
    /// between two files.
    fn at_path_in(&self, folder: Folder, path: &str) -> Option<usize> {
        let wanted = path.trim().trim_end_matches(".md");
        let path_at = |at: usize| self.items[at].entry.path.trim_end_matches(".md");
        let found: Vec<usize> = self
            .named_items(&splat::content::links::fold(wanted))
            .filter(|&at| self.items[at].folder == folder)
            .filter(|&at| splat::content::links::same_name(path_at(at), wanted))
            .collect();
        let exact = found.iter().copied().find(|&at| path_at(at) == wanted);
        exact.or(<[usize; 1]>::try_from(found).ok().map(|[at]| at))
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
        self.tables
            .spells
            .iter()
            .filter(|index| names_word(text, &self.items[**index].entry.name))
            .map(|index| (*index, self.items[*index].entry.name.clone()))
            .collect()
    }
    fn spell_named(&self, name: &str) -> Option<(usize, String)> {
        let named = |at: &&usize| self.items[**at].entry.name.eq_ignore_ascii_case(name);
        let mut named = self.tables.spells.iter().filter(named);
        let at = *named.next()?;
        let entry = &self.items[at].entry;
        let twice = named.any(|&other| self.items[other].entry.id == entry.id);
        (!twice).then(|| (at, entry.name.clone()))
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
        self.spell_cache.revision()
    }
}

impl splat_campaign::trackers::RuleSource for ContentIndex {
    fn manifest(&self, campaign: &Campaign) -> Result<&str, &str> {
        self.campaign
            .as_ref()
            .filter(|own| own.place() == campaign.place())
            .and(self.manifest.as_ref())
            .ok_or("The index does not belong to this campaign.")?
            .as_deref()
            .map_err(String::as_str)
    }

    fn note(&self, id: Uuid) -> Option<(&splat_content::content::Entry, bool)> {
        let item = &self.items[self.position(id)?];
        Some((&item.entry, item.is_private()))
    }

    fn loot_sources(&self) -> Arc<splat_campaign::loot::Sources> {
        ContentIndex::loot_sources(self)
    }

    fn generation(&self) -> u64 {
        ContentIndex::generation(self)
    }
}

/// All note choices use one membership rule. A blank search reads it
/// in choice order. A typed search asks for the same rows by entry number.
#[derive(Clone, Default)]
pub struct ItemChoices {
    pub list: Arc<ChoiceList<Uuid>>,
    first: Arc<matching::shelf::RoaringBitmap>,
    other: Arc<matching::shelf::RoaringBitmap>,
}

impl ItemChoices {
    fn new(list: Arc<ChoiceList<Uuid>>, first: matching::shelf::RoaringBitmap) -> Self {
        Self {
            list,
            first: Arc::new(first),
            other: Arc::default(),
        }
    }

    fn set_group(&mut self, at: usize, id: &Uuid, group: ChoiceGroup) {
        Arc::make_mut(&mut self.list).set_group(id, group);
        for (mask, shown) in [
            (&mut self.first, group == ChoiceGroup::First),
            (&mut self.other, group == ChoiceGroup::Other),
        ] {
            let at = number(at);
            if mask.contains(at) == shown {
                continue;
            }
            if shown {
                Arc::make_mut(mask).insert(at);
            } else {
                Arc::make_mut(mask).remove(at);
            }
        }
    }
}

/// The choices that the pages offer, in the order that they show.
#[derive(Clone, Default)]
pub struct WorldLists {
    in_filter: ChoiceList<usize>,
    types_filter: std::sync::OnceLock<ChoiceList<usize>>,
    type_folders: world::TypeFolders,
    custom: std::sync::OnceLock<Arc<CustomTypes>>,
    pub notes: ItemChoices,
    pub members: ItemChoices,
    /// Locations, then the notes of the campaign's own types.
    pub places: ItemChoices,
    /// Organizations, then the other notes.
    pub groups: ItemChoices,
    pub parents: ItemChoices,
    pub creatures: ItemChoices,
}

struct CustomTypes {
    choices: ChoiceList<world::WorldType>,
    templates: HashSet<String>,
}

impl WorldLists {
    fn label(index: &ContentIndex, at: usize) -> String {
        let entry = &index.items[at].entry;
        let names = ContentIndex::location_names(entry);
        let words: Vec<&str> = names.chain([entry.path.as_str()]).collect();
        words.join("\n")
    }

    fn follow(before: &Self, index: &ContentIndex) -> Self {
        let mut notes: Vec<usize> = index.world_pages().iter().copied().collect();
        notes.retain(|&at| index.items[at].is_private() && index.items[at].entry.kind == "world");
        index.sort_positions(&mut notes);
        let list = |before: &ChoiceList<Uuid>, rows: &mut dyn Iterator<Item = usize>| {
            let rows = rows.map(|at| {
                let item = &index.items[at];
                let world = item.entry.kind == "world";
                let file = if world {
                    &item.entry.path
                } else {
                    item.creature_file.as_ref().unwrap_or(&item.owner)
                };
                (item.entry.id, item.entry.name.clone(), Some(file.clone()))
            });
            Arc::new(ChoiceList::follow(before, rows.collect()))
        };
        let named = notes.iter().map(|&at| (at, Self::label(index, at), None));
        // All of the note pickers share the same names. Only the visible rows and
        // the group shown first depend on a note's type.
        let named_notes = list(&before.notes.list, &mut notes.iter().copied());
        let all = ItemChoices::new(named_notes, notes.iter().copied().map(number).collect());
        let mut lists = Self {
            in_filter: ChoiceList::follow(&before.in_filter, named.collect()),
            type_folders: world::type_folders(notes.iter().map(|&at| {
                let entry = &index.items[at].entry;
                (entry.path.as_str(), world::world_type(entry))
            })),
            notes: all.clone(),
            members: all.clone(),
            parents: all.clone(),
            places: all.clone(),
            groups: all.clone(),
            creatures: ItemChoices::new(
                list(
                    &before.creatures.list,
                    &mut index.tables.creatures.iter().copied(),
                ),
                index.tables.creature_set.as_ref().clone(),
            ),
            ..Self::default()
        };
        for at in notes {
            lists.group(index, at, &world::world_type(&index.items[at].entry));
        }
        lists
    }

    fn group(&mut self, index: &ContentIndex, at: usize, kind: &world::WorldType) {
        use ChoiceGroup::{First, Hidden, Other};
        let id = &index.items[at].entry.id;
        let location = *kind == world::WorldType::LOCATION;
        let only = |included| if included { First } else { Hidden };
        self.in_filter
            .set_group(&at, if location { First } else { Other });
        self.groups
            .set_group(at, id, if world::is_group(kind) { First } else { Other });
        let place = if location {
            First
        } else if world::can_be_place(kind) {
            Other
        } else {
            Hidden
        };
        self.places.set_group(at, id, place);
        self.members
            .set_group(at, id, only(*kind == world::WorldType::NPC));
        self.parents
            .set_group(at, id, only(world::SuggestedPlace::eligible(index, at)));
    }

    fn retype(&mut self, index: &ContentIndex, at: usize, old: world::WorldType) {
        let item = &index.items[at];
        let new = world::world_type(&item.entry);
        // Only a label entering or leaving the menu changes its ordered choices.
        if (!old.is_none() && index.type_option(&old).is_none())
            || index.type_option(&new).is_some_and(|(_, count)| count == 1)
        {
            self.types_filter.take();
        }
        if !item.is_private() || item.entry.kind != "world" {
            return;
        }
        self.group(index, at, &new);
        for (kind, add) in [(old, false), (new, true)] {
            let custom = kind.definition().is_none();
            if self.type_folders.change(&item.entry.path, kind, add) && custom {
                self.custom.take();
            }
        }
    }

    fn own(&self) -> &CustomTypes {
        self.custom.get_or_init(|| {
            let mut templates = HashSet::new();
            let own = self
                .type_folders
                .kinds()
                .filter(|kind| kind.definition().is_none());
            let choices = ChoiceList::new(own.map(|kind| {
                templates.insert(world::template_name(kind));
                (kind.clone(), kind.as_str().to_owned(), None)
            }));
            Arc::new(CustomTypes { choices, templates })
        })
    }

    pub fn custom_types(&self) -> &ChoiceList<world::WorldType> {
        &self.own().choices
    }

    pub(crate) fn own_template(&self, name: &str) -> bool {
        self.own().templates.contains(&name.to_ascii_lowercase())
    }
}
