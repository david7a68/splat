//! Lookup: search and read any entry beside the current page. One index covers the built-in
//! rules, the packages and the campaign's own notes.
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, DuplicateCopy, IndexedEntry},
    design::{self, icons},
    library::{BuiltinName, presentation, view},
    persistence::{Campaign, Module},
    world::{self, Go, Role, lines::Line},
};
use splat::content::{Entry, Reference, creature_filter};
use splat_content::matching::choices::ChoiceList;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
use uuid::Uuid;

use crate::matching::{self, Rank, Typed, names_lower_word};

#[path = "lookup/card.rs"]
pub mod card;
#[path = "lookup/embed.rs"]
pub mod embed;
#[path = "lookup/filtered.rs"]
mod filtered;
#[path = "lookup/filters.rs"]
pub mod filters;
#[path = "lookup/held.rs"]
mod held;
#[path = "lookup/load.rs"]
mod load;
#[path = "lookup/panel_view.rs"]
pub mod panel_view;
#[path = "lookup/search.rs"]
mod search;
pub use held::{HeldEnd, HeldNpc};
pub use panel_view::*;
pub use search::FileRows;

pub const SEARCH_NAME: &str = "Search everything";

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
    pub fn visible_words(&self) -> String {
        self.text
            .lines()
            .map(world::lines::plain)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub(crate) fn next_made() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn names_word(text: &str, name: &str) -> bool {
    names_lower_word(&text.to_lowercase(), &name.to_lowercase())
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Entry,
    Note(Role, Option<u64>),
    Heading(Uuid, String),
}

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
    private: bool,
    pub section: presentation::Section,
    builtin: Option<BuiltinName>,
    from_sheet: bool,
    source: Source,
    duplicate_identity: bool,
    lower_body: String,
    mention_end: usize,
    outline: std::sync::OnceLock<Box<Outline>>,
    pub lines: Vec<Line>,
    source_text: Option<u64>,
    pub reminders: Vec<world::stories::Reminder>,
    revision: design::memo::Revision,
    reading: std::sync::OnceLock<Option<splat::content::Reading>>,
    card: std::sync::OnceLock<Box<card::Facts>>,
    properties: Option<Arc<world::properties::Cached>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mention {
    pub source: usize,
    pub line: Option<usize>,
}

#[derive(Default)]
struct MentionMatcher {
    targets: Vec<usize>,
    by_position: HashMap<usize, usize>,
    key_group: HashMap<String, usize>,
    name_group: Vec<usize>,
    groups: Vec<Vec<usize>>,
    matcher: Option<aho_corasick::AhoCorasick>,
    shared_ids: HashSet<Uuid>,
}

impl MentionMatcher {
    fn new(index: &ContentIndex) -> Self {
        let sessions =
            (0..index.items.len()).filter(|&at| index.items[at].note_role() == Some(Role::Session));
        let targets: Vec<usize> = index.tables.world.iter().copied().chain(sessions).collect();
        use aho_corasick::AhoCorasick;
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
            by_position: targets.iter().copied().zip(0..).collect(),
            targets,
            key_group,
            name_group,
            groups,
            matcher: Some(matcher),
            shared_ids,
        }
    }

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
        let mut texts = 0;
        let mut each_target = |text: &str, links: &[String], found: &mut dyn FnMut(usize)| {
            texts += 1;
            let mut walk = |group: usize| {
                if walked.insert(group, (source, texts)) != Some((source, texts)) {
                    for &target in &self.groups[group] {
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

pub const HISTORY: &str = "History";
const CAMPAIGN_OWNER: &str = "Campaign";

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
                && index.folder_of(at) == self.folder)
                .then_some(at)
        })
    }
}

#[derive(Clone, Default)]
pub struct ContentIndex {
    pub spelling: crate::spelling::Vocabulary,
    pub campaign: Option<Campaign>,
    pub(crate) timeline_folder: Option<PathBuf>,
    modules: Vec<Module>,
    pub items: imbl::Vector<Arc<Item>>,
    link_generation: u64,
    changed_links: Option<(u64, Arc<HashSet<String>>)>,
    usable: Option<imbl::HashSet<Uuid>>,
    package_owners: imbl::HashMap<Uuid, Uuid>,
    generation: u64,
    /// The notes that changed since a generation, when nothing moved.
    change: Option<(u64, Vec<usize>)>,
    tables: Arc<load::Tables>,
    world_checks: Arc<world::checks::Checks>,
    pub stories: world::stories::Stories,
    spell_cache: Arc<crate::library::spells::SpellCache>,
    images: Arc<world::Images>,
    mentions: imbl::HashMap<Uuid, Vec<Mention>>,
    mention_matcher: Arc<MentionMatcher>,
    groups: imbl::HashMap<Uuid, Vec<(String, Option<usize>)>>,
    members: imbl::HashMap<Uuid, Vec<usize>>,
    inside: imbl::HashMap<Uuid, Vec<usize>>,
    residents: imbl::HashMap<Uuid, Vec<usize>>,
    pub(crate) relationships: world::related::Relationships,
    history: imbl::HashMap<Uuid, Vec<usize>>,
    place_loop: HashMap<Uuid, (Arc<Vec<usize>>, usize)>,
    files_seen: load::FilesSeen,
    pub errors: Vec<String>,
    loot: std::sync::OnceLock<Arc<splat_campaign::loot::Sources>>,
    link_problems: std::sync::OnceLock<imbl::HashMap<usize, String>>,
    note_faults: std::sync::OnceLock<world::NoteFaults>,
    world_lists: Arc<WorldLists>,
    pub broken_world: Vec<(String, String)>,
    pub duplicate_world: BTreeMap<String, Arc<[DuplicateCopy]>>,
    shared_world_names: Arc<imbl::HashMap<usize, (String, String)>>,
    session_names: Arc<HashMap<String, String>>,
    words: matching::SearchIndex,
    link_words: std::sync::OnceLock<matching::LiteralIndex>,
    bodies: Arc<crate::body_search::Bodies>,
    world_words: matching::LiteralIndex,
    world_facets: imbl::Vector<creature_filter::Facets>,
    world_facts: Arc<creature_filter::FactIndex>,
    world_counts: Arc<creature_filter::Counts>,
    world_choices: Arc<creature_filter::Choices>,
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
    origin(private, entry.is_some_and(from_sheet))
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

    fn literal_name(&self, words: &str) -> Option<(u8, Option<&str>)> {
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

    pub fn name_match(&self, words: &str) -> Option<(u8, bool)> {
        self.literal_name(words)
            .map(|(tier, alias)| (tier, alias.is_some()))
    }

    pub fn matched_alias(&self, words: &str) -> Option<&str> {
        self.literal_name(words)?.1
    }

    fn name_rank(&self, typed: &Typed) -> Option<Rank> {
        let words = matching::words(&self.lower);
        if self.is_heading() {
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

    fn origin(&self) -> Origin {
        origin(self.private, self.from_sheet)
    }

    fn in_world(&self) -> bool {
        self.is_world_note() || self.entry.kind == "world"
    }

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

    pub fn is_heading(&self) -> bool {
        matches!(self.source, Source::Heading(..))
    }

    pub fn is_campaign_file(&self) -> bool {
        self.private && !self.is_heading()
    }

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

    pub fn note_role(&self) -> Option<Role> {
        match self.source {
            Source::Note(role, _) => Some(role),
            _ => None,
        }
    }

    pub fn summary(&self) -> &str {
        world::lines::summary(&self.lines)
    }

    pub(crate) fn result_detail(&self) -> String {
        self.result_detail_marked(None)
    }

    pub fn source_label(&self) -> Option<&str> {
        if self.private {
            Some("Campaign")
        } else if let Some(name) = self.builtin {
            name.source()
        } else {
            Some(self.owner.as_str())
        }
    }

    pub fn result_detail_marked(&self, fault: Option<&str>) -> String {
        let source = self.source_label();
        let subtitle = if self.duplicate_identity {
            format!("{} · {}", self.entry.path, self.subtitle)
        } else {
            self.subtitle.clone()
        };
        let mut detail = presentation::list_subtitle(&subtitle, source);
        if let Some(fault) = fault {
            detail = format!("{detail} · {} {fault}", design::icons::WARN);
        }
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

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Changed {
    #[default]
    Nothing,
    Notes(BTreeSet<crate::library::FileId>),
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

fn world_words(item: &Item, add: &mut dyn FnMut(&str)) {
    add(&item.lower);
    add(&item.lower_body);
    add(&item.entry.path.to_lowercase());
}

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

fn entry_item(
    entry: Entry,
    owner: String,
    private: bool,
    duplicate: bool,
    session_names: &HashMap<String, String>,
) -> Item {
    let sheet = from_sheet(&entry);
    let mut subtitle = presentation::subtitle(&entry);
    if duplicate {
        subtitle = format!(
            "{subtitle} · {} Same {} in two files",
            icons::WARN,
            world::IdentityNoun::of(&entry).word()
        );
    }
    let owner = if sheet {
        "From a character sheet".to_owned()
    } else {
        owner
    };
    let world = entry.kind == "world";
    let prose = world.then(|| crate::body_search::prose(&entry).to_lowercase());
    let mut item = Item::plain(entry, subtitle, prose.unwrap_or_default(), Source::Entry);
    if world {
        for (_, words) in world_details(&item.entry) {
            item.lower_body.push('\n');
            item.lower_body.push_str(&words.to_lowercase());
        }
        item.lines = world::lines::lines(&item.entry.body, &item.entry.name, session_names);
    }
    Item {
        owner,
        private,
        section: presentation::Section::for_entry(&item.entry),
        from_sheet: sheet,
        duplicate_identity: duplicate,
        ..item
    }
}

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

fn property_fault(note: &world::PlainNote) -> Option<String> {
    let words = note.properties.as_ref()?.error.as_ref()?;
    Some(format!("{}: {words}", note.path))
}

fn note_items(
    note: world::PlainNote,
    images: &world::Images,
    session_names: &HashMap<String, String>,
) -> Vec<Item> {
    let subtitle = match note.role {
        Role::World => "World note",
        Role::Session => "Session note",
        Role::Transcript => "Transcript",
    };
    let (body, lines) = world::lines::indexed_note(&note, images, session_names);
    let headings = world::headings(&body);
    let mut entry = world::note_entry(&note.path, &note.name, body);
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
    let mut main = Item::plain(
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
        if heading.eq_ignore_ascii_case(&note.name) {
            continue;
        }
        let path = format!("{}#{heading}", note.path);
        items.push(Item::plain(
            world::note_entry(&path, &heading, String::new()),
            format!("Heading in {}", note.name),
            String::new(),
            Source::Heading(main.entry.id, heading),
        ));
    }
    items.push(main);
    items
}

impl Item {
    fn plain(entry: Entry, subtitle: String, lower_body: String, source: Source) -> Self {
        Self {
            lower: entry.name.to_lowercase(),
            subtitle,
            owner: CAMPAIGN_OWNER.to_owned(),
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
        }
    }

    pub fn is_campaign_note(&self) -> bool {
        self.private
    }
}

pub const MISSING_LINK: &str = "splat-missing:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikiLink {
    Words(String),
    Link { destination: String, words: String },
}

impl WikiLink {
    pub fn target(raw: &str) -> String {
        raw.trim_end_matches('\\').trim().replace(['<', '>'], "")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelativeLink {
    Note(usize, String),
    Missing(String, String),
    Name(String, String),
}

impl RelativeLink {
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

    pub fn relative_link(
        &self,
        destination: &str,
        from: Option<&NoteFile>,
    ) -> Option<RelativeLink> {
        let link = splat::content::links::RelativePath::of(destination)?;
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

    pub fn changed_note(&self, id: Uuid) -> Changed {
        match (&self.campaign, self.position(id)) {
            (Some(campaign), Some(at)) if !self.items[at].is_heading() => {
                Changed::note(campaign.id, &self.items[at].entry.path)
            }
            _ => Changed::Everything,
        }
    }

    pub fn condition_rule(&self, condition: &str) -> Option<usize> {
        let name = condition.split(" (").next()?.trim().to_lowercase();
        if !splat_campaign::encounter_run::effect::CONDITIONS
            .iter()
            .any(|(_, official)| official.eq_ignore_ascii_case(&name))
        {
            return None;
        }
        let wanted = format!("{name} [condition]");
        self.tables.by_lower.get(&wanted)?.first().copied()
    }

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

    pub fn roll_table(&self, key: &str) -> Result<crate::roll_table::TableRoll, String> {
        self.loot_sources().roll(key)
    }

    pub(crate) fn link_problem_words(&self, at: usize) -> Option<&str> {
        self.link_problems
            .get_or_init(|| {
                (0..self.items.len())
                    .filter_map(|at| self.link_problem(at))
                    .collect()
            })
            .get(&at)
            .map(String::as_str)
    }

    fn link_problem(&self, at: usize) -> Option<(usize, String)> {
        let item = &self.items[at];
        let problems = (item.entry.kind == "world").then(|| world::broken_links(item, self))?;
        (!problems.is_empty()).then(|| (at, world::link_problem_words(&problems)))
    }

    pub fn note_faults(&self) -> &world::NoteFaults {
        self.note_faults.get_or_init(|| world::NoteFaults::of(self))
    }

    pub fn result_detail(&self, at: usize) -> String {
        self.items[at].result_detail_marked(self.link_problem_words(at))
    }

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

    pub(crate) fn world_target(&self, entry: &Entry, key: &str) -> Option<usize> {
        self.world_value_target(entry.fields.get("splat_world")?.get(key)?)
    }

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

    pub(crate) fn groups_of(&self, entry: &Entry) -> &[(String, Option<usize>)] {
        self.groups.get(&entry.id).map_or(&[], Vec::as_slice)
    }

    pub fn members(&self, id: Uuid) -> &[usize] {
        self.members.get(&id).map_or(&[], Vec::as_slice)
    }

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

    pub(crate) fn event_order(&self, at: usize) -> (std::cmp::Reverse<Option<u64>>, &str, usize) {
        let entry = &self.items[at].entry;
        (
            std::cmp::Reverse(world::when(entry).and_then(world::ago)),
            self.items[at].lower.as_str(),
            at,
        )
    }

    pub(crate) fn type_folder(&self, kind: &world::WorldType) -> Option<String> {
        self.world_lists.type_folders.preferred(kind)
    }

    pub(crate) fn world_value_target(&self, value: &serde_yaml_ng::Value) -> Option<usize> {
        let raw = value
            .as_str()
            .or_else(|| value.get("link").and_then(serde_yaml_ng::Value::as_str));
        if let Some(raw) = raw {
            if let Some(name) = world_file(raw) {
                let matches = self.tables.files.get(&name).cloned().unwrap_or_else(|| {
                    self.tables
                        .link_names
                        .get(&name)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|&at| {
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
            if let Some(at) = self.tables.by_key.get(raw) {
                return Some(*at);
            }
            if let Ok(id) = Uuid::parse_str(raw) {
                return self.tables.by_id.get(&id).copied();
            }
            let mut matches = self
                .tables
                .by_lower
                .get(&raw.to_lowercase())
                .into_iter()
                .flatten()
                .copied()
                .filter(|&at| {
                    let item = &self.items[at];
                    !matches!(item.source, Source::Heading(..))
                        && splat::content::links::same_name(&item.entry.name, raw)
                });
            let at = matches.next()?;
            return matches.next().is_none().then_some(at);
        }
        if let Some(key) = value.get("key").and_then(serde_yaml_ng::Value::as_str) {
            return self.tables.by_key.get(key).copied();
        }
        value
            .get("id")
            .and_then(serde_yaml_ng::Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok())
            .and_then(|id| self.tables.by_id.get(&id).copied())
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.world_target(&self.items[self.position(id)?].entry, "in")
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

    fn find_shared_world_names(&self) -> imbl::HashMap<usize, (String, String)> {
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for &at in self.tables.world.iter() {
            let item = &self.items[at];
            if item.is_private() {
                by_name
                    .entry(item.entry.name.as_str())
                    .or_default()
                    .push(at);
            }
        }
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
        for found in by_name.into_values().filter(|found| found.len() > 1) {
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

    pub fn world_lists(&self) -> &WorldLists {
        &self.world_lists
    }

    pub(crate) fn plain_properties(&self, path: &str) -> Option<&Arc<world::properties::Cached>> {
        let item = &self.items[self.position(world::note_id(path))?];
        item.properties.as_ref()
    }

    pub fn shown_name(&self, at: usize) -> String {
        let entry = &self.items[at].entry;
        match self.shared_world_names.get(&at) {
            Some((detail, _)) => format!("{} ({detail})", entry.name),
            None => self.name_of(&self.items[at]).to_owned(),
        }
    }

    pub fn shares_name(&self, at: usize) -> bool {
        self.shared_world_names.contains_key(&at)
    }

    pub fn shared_link_name(&self, words: &str) -> bool {
        self.tables
            .link_names
            .get(words)
            .is_some_and(|files| files.len() > 1)
    }

    pub fn in_place_loop(&self, id: Uuid) -> bool {
        self.place_loop.contains_key(&id)
    }

    pub(crate) fn place_loop_words(&self, id: Uuid) -> Option<String> {
        let (notes, start) = self.place_loop.get(&id)?;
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

    pub fn files_with_key(&self, key: &str) -> &[usize] {
        self.tables.key_files.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn files_with_id(&self, id: Uuid) -> &[usize] {
        self.tables.id_files.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn position_of(&self, reference: &Reference) -> Option<usize> {
        match reference {
            Reference::Id(id) => self.tables.by_id.get(id),
            Reference::Key(key) => self.tables.by_key.get(key),
        }
        .copied()
    }

    pub fn follow(&self, target: &str, from: &Item) -> Go {
        self.resolve_link(target, Some(&NoteFile::of(&from.entry)))
    }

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
        let (leads, link) = leads_to(self, target);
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

    pub fn link_to(&self, position: usize) -> String {
        let (at, heading) = self.target_of(position);
        self.link_to_section(at, heading.as_deref())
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

    pub fn link_is_missing(&self, target: &str, from: &NoteFile) -> bool {
        let page = target
            .split(['|', '#'])
            .next()
            .unwrap_or(target)
            .trim()
            .trim_start_matches("../")
            .trim_end_matches(".md");
        matches!(self.resolve_link(target, Some(from)), Go::Missing(_))
            && !splat::content::builtin::entries().iter().any(|entry| {
                entry.path.trim_end_matches(".md")
                    == page.strip_prefix("srd-5.2.1/").unwrap_or(page)
            })
    }

    pub(crate) fn usable_in_play(&self, item: &Item) -> bool {
        item.private
            || self
                .usable
                .as_ref()
                .is_none_or(|usable| usable.contains(&item.entry.id))
    }

    pub fn world_pages(&self) -> &imbl::Vector<usize> {
        &self.tables.world
    }

    fn named(&self, key: &str) -> Vec<usize> {
        self.tables
            .link_names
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

    pub fn has_file_named(&self, stem: &str) -> bool {
        self.tables.files.contains_key(&stem.to_lowercase())
    }

    pub(crate) fn session_names(&self) -> &HashMap<String, String> {
        &self.session_names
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

    pub fn changed_since(&self, generation: u64) -> Option<&[usize]> {
        let (since, at) = self.change.as_ref()?;
        (*since == generation).then_some(at)
    }

    pub fn world_checks(&self) -> &Arc<world::checks::Checks> {
        &self.world_checks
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

    pub fn image(&self, target: &str) -> world::ImageFound<'_> {
        self.images.find(target)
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

    pub fn unused_creatures_kept(
        &self,
        ctx: &StateContext,
        view: &str,
        query: &str,
    ) -> Arc<Vec<(Uuid, Uuid, String, String)>> {
        let key = crate::state_context::Slot::<(u64, String, Arc<Vec<_>>)>::new("unused_creatures");
        let key = key.with(view);
        if let Some((generation, words, found)) = ctx.get(key)
            && generation == self.generation
            && words == query
        {
            return found;
        }
        let found = Arc::new(self.unused_creatures(query));
        ctx.set(key, (self.generation, query.to_owned(), found.clone()));
        found
    }

    pub fn unused_creatures(&self, query: &str) -> Vec<(Uuid, Uuid, String, String)> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let typed = Typed::new(query);
        let rank = |&at: &usize| {
            let item = &self.items[at];
            if item.private || self.usable.as_ref()?.contains(&item.entry.id) {
                return None;
            }
            let rank = typed.creature_as_typed(&item.lower, matching::words(&item.lower))?;
            Some((rank, item.origin(), at))
        };
        let found: BTreeSet<_> = self.tables.creatures.iter().filter_map(rank).collect();
        let found = found.into_iter().map(|(.., at)| &self.items[at]);
        found
            .filter_map(|item| {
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

    pub fn place_named(&self, lower: &str) -> Option<&Entry> {
        let mut found = self
            .tables
            .link_names
            .get(lower)?
            .iter()
            .filter_map(|&at| self.location(at))
            .filter(|entry| Self::location_names(entry).any(|name| name.to_lowercase() == lower));
        let entry = found.next()?;
        found.next().is_none().then_some(entry)
    }

    pub fn place_suggestions<'a>(&'a self, lower: &'a str) -> impl Iterator<Item = &'a str> {
        let mut docs = self.world_words.holding_phrase(lower);
        docs.sort_by(|&a, &b| self.compare_items(self.tables.world[a], self.tables.world[b]));
        docs.into_iter()
            .filter_map(|doc| self.location(self.tables.world[doc]))
            .filter_map(move |entry| {
                Self::location_names(entry).find(|name| name.to_lowercase().contains(lower))
            })
    }

    pub fn inside(&self, entry: &Entry) -> Vec<usize> {
        if entry.kind != "world" {
            return Vec::new();
        }
        self.inside.get(&entry.id).cloned().unwrap_or_default()
    }

    pub fn mentions_of(&self, id: Uuid) -> Vec<usize> {
        let mut pages: Vec<usize> = self.lines_about(id).iter().map(|m| m.source).collect();
        pages.dedup();
        pages
    }

    pub fn names_only(&self, name: &str, at: usize) -> bool {
        self.tables
            .link_names
            .get(&name.trim().to_lowercase())
            .is_none_or(|positions| positions.iter().all(|&position| position == at))
    }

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

    pub fn lines_about(&self, id: Uuid) -> &[Mention] {
        self.mentions.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn creatures_matching(&self, query: &str, limit: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let typed = Typed::new(&query);
        let rank = |at: usize| {
            let item = &self.items[at];
            let creature = item.entry.kind == "creature";
            Some((
                item.name_rank(&typed).filter(|_| creature)?,
                item.origin(),
                at,
            ))
        };
        let candidates = self.words.candidates(&typed).into_iter();
        let found: BTreeSet<_> = candidates.filter_map(rank).collect();
        found.into_iter().take(limit).map(|(.., at)| at).collect()
    }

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

    pub fn world_groups(&self, search: &str) -> WorldGroups {
        self.world_groups_filtered(search, &creature_filter::Filter::default())
    }

    pub fn world_groups_filtered(
        &self,
        search: &str,
        filter: &creature_filter::Filter,
    ) -> WorldGroups {
        let query = filters::Query::parse(search);
        if query.filtered() {
            return self.group_notes(self.filtered_notes(&query, filter));
        }
        let docs =
            matching::Postings::narrowest([self.world_facts.filter_candidates(filter)], |limit| {
                self.world_words.containing([search], limit)
            });
        let docs = docs.map_or_else(
            || (0..self.tables.world.len()).collect(),
            |docs| docs.iter().map(|&doc| doc as usize).collect::<Vec<_>>(),
        );
        let notes = docs.into_iter();
        self.group_notes(notes.filter_map(|doc| self.matching_note(doc, search, filter)))
    }

    pub fn match_line(&self, position: usize, terms: &[String]) -> Option<String> {
        self.match_excerpt(position, terms).map(|(words, _)| words)
    }

    fn match_excerpt(
        &self,
        position: usize,
        terms: &[String],
    ) -> Option<(String, Option<world::Passage>)> {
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

    pub fn world_choices(&self) -> Arc<creature_filter::Choices> {
        self.world_choices.clone()
    }

    fn matching_note(
        &self,
        doc: usize,
        search: &str,
        filter: &creature_filter::Filter,
    ) -> Option<usize> {
        let at = self.tables.world[doc];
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
        self.sort_positions(&mut locations);
        for rows in groups.values_mut() {
            rows.sort_by(|&(a, _), &(b, _)| self.compare_items(a, b));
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

    pub fn world_group_key(&self, position: usize) -> (u8, String) {
        let entry = &self.items[position].entry;
        if entry.kind != "world" {
            let folder = entry.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            return (3, folder.to_owned());
        }
        let kind = world::world_type(entry);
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

    pub fn world_facets_of(&self, position: usize) -> Option<&creature_filter::Facets> {
        let doc = self.tables.world.binary_search(&position).ok()?;
        self.world_facets.get(doc)
    }

    pub fn location_tree(&self, locations: &[usize]) -> Vec<(usize, usize)> {
        let present: HashSet<usize> = locations.iter().copied().collect();
        let mut children = BTreeMap::<Option<usize>, Vec<usize>>::new();
        for &at in locations {
            let parent = self
                .world_target(&self.items[at].entry, "in")
                .filter(|parent| {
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

    pub fn target_of(&self, position: usize) -> (usize, Option<String>) {
        if let Source::Heading(note, heading) = &self.items[position].source
            && let Some(note) = self.position(*note)
        {
            return (note, Some(heading.clone()));
        }
        (position, None)
    }

    pub fn duplicate_copies(&self, item: &Item) -> Option<&[DuplicateCopy]> {
        self.duplicate_world
            .get(&item.entry.path)
            .filter(|_| item.is_campaign_file())
            .map(AsRef::as_ref)
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        self.tables.by_id.get(&id).copied()
    }

    pub fn at_file(&self, id: Uuid, path: &str) -> Option<usize> {
        let exact = |at: &usize| self.items[*at].entry.path == path;
        self.tables
            .id_files
            .get(&id)
            .and_then(|files| files.iter().copied().find(exact))
            .or_else(|| self.position(id).filter(exact))
    }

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
        if self.items[at].searchable_headings().contains(heading) {
            return Ok(at);
        }
        let path = format!("{}#{heading}", file.path);
        self.position(crate::world::note_id(&path))
            .filter(|&found| {
                self.items[found].entry.path == path
                    && matches!(self.items[found].source, Source::Heading(..))
            })
            .ok_or_else(|| format!("The heading “{heading}” is gone from the note."))
    }

    pub fn entry_of(&self, position: usize) -> usize {
        self.target_of(position).0
    }

    pub fn campaign_file(&self, campaign: Uuid, path: &str) -> Option<usize> {
        self.tables
            .locations
            .get(&(
                crate::library::OwnerKey::Campaign(campaign),
                path.to_owned(),
            ))
            .copied()
    }

    pub fn at_path(&self, path: &str) -> Option<usize> {
        let written = path.trim();
        let key = {
            let bare = written.trim_end_matches(".md");
            bare.rsplit('/').next().unwrap_or(bare).to_lowercase()
        };
        let named = self.tables.files.get(&key)?;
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
        let mut named = self
            .tables
            .spells
            .iter()
            .map(|index| (*index, &self.items[*index].entry))
            .filter(|(_, entry)| entry.name.eq_ignore_ascii_case(name));
        let (index, entry) = named.next()?;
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
        self.spell_cache.revision()
    }
}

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

#[derive(Clone, Default)]
pub struct WorldLists {
    filter: filtered::Options,
    type_folders: world::TypeFolders,
    pub custom_types: ChoiceList<world::WorldType>,
    pub(crate) templates: imbl::OrdMap<String, String>,
    pub notes: Arc<ChoiceList<Uuid>>,
    pub members: Arc<ChoiceList<Uuid>>,
    pub places: Arc<ChoiceList<Uuid>>,
    pub parents: Arc<ChoiceList<Uuid>>,
    pub creatures: Arc<ChoiceList<Uuid>>,
}

impl WorldLists {
    fn follow(before: Option<&Self>, index: &ContentIndex) -> Self {
        let row = |at: usize| {
            let entry = &index.items[at].entry;
            (entry.id, entry.name.clone(), Some(entry.path.clone()))
        };
        let mut notes: Vec<usize> = index.world_pages().iter().copied().collect();
        notes.retain(|&at| index.items[at].private && index.items[at].entry.kind == "world");
        index.sort_positions(&mut notes);
        let location =
            |at: &usize| world::world_type(&index.items[*at].entry) == world::WorldType::LOCATION;
        let places: Vec<usize> = notes
            .iter()
            .filter(|at| location(at))
            .chain(notes.iter().filter(|at| !location(at)))
            .copied()
            .collect();
        let creatures = index.tables.creatures.iter().map(|&at| {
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
