//! The shared catalogue of built-in, package, and campaign entries.
#[path = "class.rs"]
pub mod class;
#[path = "clues.rs"]
mod clues;
#[path = "creature.rs"]
pub mod creature;
#[path = "facts.rs"]
pub mod facts;
#[path = "files.rs"]
mod files;
#[path = "index.rs"]
pub mod index;
#[path = "presentation.rs"]
pub mod presentation;
#[path = "problems.rs"]
mod problems;
#[path = "reader.rs"]
pub mod reader;
#[path = "spells.rs"]
pub mod spells;
#[path = "view.rs"]
pub mod view;
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, CatalogueSource, CopyGroup, DuplicateCopy, OpenAt,
    },
    design::{self, icons},
    persistence::{Campaign, Module},
    world::file_fault::FileFault,
};
pub use clues::FileClue;
pub use files::*;
use presentation::Section;
pub(crate) use problems::same_item_except_rarity;
pub use problems::{Issue, Issues, Recheck};
use rayon::prelude::*;
pub(crate) use splat::content::encounter_group::{encounter_targets, roster};
use splat::content::encounter_group::{roster_creatures, roster_links, roster_npcs};
use splat::content::{self, Entry, SharedText};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
use uuid::Uuid;

pub const BUILTIN_NAME: &str = "D&D 2024 · SRD 5.2.1";
pub const BUILTIN_SHORT: &str = "SRD";
pub const SAME_ENTRY: &str = "Same entry in two files";
pub const MADE_HERE: &str = "Made for this campaign";
pub const NOTE_CHANGED: &str = "This entry changed on disk.";

#[derive(
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    Debug,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum OwnerKey {
    #[default]
    Builtin,
    Package(Uuid),
    Campaign(Uuid),
}

pub type FileId = (OwnerKey, String);

#[derive(Clone, Default, PartialEq, Debug)]
pub enum Owner {
    #[default]
    Builtin,
    Package(Module),
    Campaign(Campaign),
}

impl Owner {
    pub fn folder(&self) -> String {
        let name = self.root().and_then(Path::file_name).unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn package_id(&self) -> Option<Uuid> {
        match self {
            Self::Package(module) => Some(module.id),
            Self::Builtin | Self::Campaign(_) => None,
        }
    }

    pub fn key(&self) -> OwnerKey {
        match self {
            Self::Builtin => OwnerKey::Builtin,
            Self::Package(module) => OwnerKey::Package(module.id),
            Self::Campaign(campaign) => OwnerKey::Campaign(campaign.id),
        }
    }

    pub fn root(&self) -> Option<&Path> {
        match self {
            Self::Builtin => None,
            Self::Package(module) => Some(&module.path),
            Self::Campaign(campaign) => Some(&campaign.path),
        }
    }

    pub fn editable(&self) -> bool {
        *self != Self::Builtin
    }

    pub fn label(&self) -> String {
        match self {
            Self::Builtin => "Built-in package · Read only".into(),
            Self::Package(module) => format!("Package · {}", module.name),
            Self::Campaign(_) => "Campaign".into(),
        }
    }

    pub fn source(&self) -> &str {
        match self {
            Self::Builtin => BUILTIN_NAME,
            Self::Package(module) => &module.name,
            Self::Campaign(_) => "Campaign",
        }
    }
}

pub use splat_campaign::{LISTED_NAMES, name_list};

/// For each file, the shortest end of its folder that no other file here has: `East/`, or
/// `…/East/Old/`. Two files of one folder have their file names.
pub fn path_ends<'a>(paths: &[&'a str]) -> Vec<String> {
    let folder = |path: &&'a str| path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let folders: Vec<_> = paths.iter().map(folder).collect();
    let mut counts = HashMap::new();
    for &folder in &folders {
        *counts.entry(folder).or_insert(0) += 1;
    }
    let files = crate::lookup::PathEnds::new(paths);
    let dirs = crate::lookup::PathEnds::new(&folders);
    let end = |(path, own): (&&str, &&str)| {
        let beside = counts[own] > 1;
        let (whole, all) = match beside {
            true => (*path, &files),
            false => (*own, &dirs),
        };
        let end = all.own(whole).unwrap_or(whole);
        let cut = if end != whole && end.contains('/') {
            "…/"
        } else {
            ""
        };
        match end {
            _ if beside => format!("{cut}{end}"),
            "" => "Main folder/".to_owned(),
            _ => format!("{cut}{end}/"),
        }
    };
    paths.iter().zip(&folders).map(end).collect()
}

/// Give each namesake its clue before filtering or paging. Lookup groups
/// entries by kind and name. The creature finder groups its whole cast by name.
pub fn entry_files<K: Eq + std::hash::Hash>(
    catalogue: &Catalogue,
    rows: impl Iterator<Item = (usize, K, Uuid)>,
) -> Vec<(usize, FileClue)> {
    let mut shared = HashMap::<_, Vec<_>>::new();
    for (at, group, id) in rows {
        // Lookup also shows files with a disputed ID. Those rows already give the full path.
        if let Some(entry) = catalogue.entries.get(&id) {
            shared.entry(group).or_default().push((at, entry));
        }
    }
    let mut files = Vec::new();
    for places in shared.into_values().filter(|places| places.len() > 1) {
        let mut sources = HashMap::<_, Vec<_>>::new();
        for (at, entry) in places {
            sources.entry(entry.owner).or_default().push((at, entry));
        }
        let sources: Vec<_> = sources.into_iter().collect();
        let several = sources.len() > 1;
        let labels = sources.iter().map(|(owner, places)| {
            if !several {
                String::new()
            } else if places[0].1.private {
                "Campaign".to_owned()
            } else {
                catalogue.package_label(*owner)
            }
        });
        let labels = FileClue::for_labels(labels.collect());
        for ((_, places), source) in sources.into_iter().zip(labels) {
            if places.len() == 1 {
                files.push((places[0].0, source));
                continue;
            }
            let paths: Vec<_> = places
                .iter()
                .map(|(_, entry)| entry.entry.path.as_str())
                .collect();
            let ends = FileClue::for_paths(&paths);
            for ((at, _), end) in places.into_iter().zip(ends) {
                let file = if several {
                    end.prefixed(&source, " · ")
                } else {
                    end
                };
                files.push((at, file));
            }
        }
    }
    files
}

/// What the rows of one name need to know of each other. One read of the notes serves every draw.
#[derive(Default)]
struct SameName {
    count: usize,
    needs_source: bool,
    /// How many can have a draft.
    editable: usize,
    /// The end of the folder of each note that is not the only one of its owner.
    ends: HashMap<usize, FileClue>,
}

/// An NPC slot can keep its stat block even if the World note loses its ID.
/// Replace is for a lost creature reference, never the NPC's identity alone.
#[derive(Clone, Default)]
pub struct RepairUsers {
    encounters: BTreeSet<String>,
    creatures: BTreeSet<String>,
    npcs: BTreeSet<String>,
}

impl RepairUsers {
    pub(crate) fn add(&mut self, id: Uuid, encounter: &Entry) {
        self.encounters.insert(encounter.name.clone());
        if roster_creatures(encounter).any(|creature| creature == id) {
            self.creatures.insert(encounter.name.clone());
        }
        if roster_npcs(encounter).any(|npc| npc == id) {
            self.npcs.insert(encounter.name.clone());
        }
    }

    pub fn consequence(&self, remaining: &str, kind: &str, keeps: bool) -> String {
        let list = |names: &BTreeSet<String>| {
            let shown = names
                .iter()
                .take(LISTED_NAMES)
                .map(String::as_str)
                .collect::<Vec<_>>();
            match names.len() - shown.len() {
                0 => name_list(&shown),
                extra => format!("{} and {extra} more", shown.join(", ")),
            }
        };
        let replace = kind != "creature" && !self.creatures.is_empty();
        let lost_npc = kind != "world" && !self.npcs.is_empty();
        if replace || lost_npc {
            let mut words = format!("{remaining} keeps the ID.");
            if replace {
                words.push_str(&format!(
                    " Use Replace in {} to choose a creature.",
                    list(&self.creatures)
                ));
            }
            if lost_npc {
                words.push_str(&format!(
                    " The NPC link in {} will no longer point to a World note.",
                    list(&self.npcs)
                ));
            }
            return words;
        }
        let names = list(&self.encounters);
        match (keeps, self.encounters.len()) {
            (_, 0) => format!("{remaining} keeps the ID."),
            (true, 1) => format!("{names} keeps {remaining}."),
            (true, _) => format!("{names} keep {remaining}."),
            (false, _) => format!("{names} will then use {remaining}."),
        }
    }
}

/// Separate leaves the same file at the same path. A visible link can follow
/// that file back to its old ID. Removing the file also strands name-only links.
#[derive(Clone, Copy)]
pub enum Retiring<'a> {
    Reidentified(&'a [Uuid]),
    Removed(&'a [Uuid]),
}

impl<'a> Retiring<'a> {
    pub fn ids(self) -> &'a [Uuid] {
        match self {
            Self::Reidentified(ids) | Self::Removed(ids) => ids,
        }
    }
}

/// Check the saved IDs even when a visible link resolves to another creature.
pub fn roster_using(
    campaign: &Campaign,
    retiring: Retiring<'_>,
    restored: &HashSet<&Path>,
) -> Result<Option<String>, String> {
    use content::uses::UseTarget;
    let folder = campaign.read_folder()?;
    let restored = |path: &str| restored.contains(campaign.path.join(path).as_path());
    for &id in retiring.ids() {
        if let Some(path) = folder.saved_rosters(id).find(|path| !restored(path)) {
            return Ok(Some(path.to_owned()));
        }
    }
    let Retiring::Removed(ids) = retiring else {
        return Ok(None);
    };
    let ids: HashSet<_> = ids.iter().copied().collect();
    let targets = ids
        .iter()
        .copied()
        .map(UseTarget::Id)
        .chain([UseTarget::Anything]);
    let mut seen = HashSet::new();
    for target in targets {
        for path in folder.users(&target) {
            if !seen.insert(path) || restored(path) {
                continue;
            }
            if let Some(note) = folder.note(path)
                && matches!(note.kind.as_str(), "encounter" | "encounter_group")
                && encounter_targets(note).any(|id| ids.contains(&id))
            {
                return Ok(Some(path.to_owned()));
            }
        }
    }
    Ok(None)
}

pub fn encounter_uses_entry(encounter: &Entry, entry: &Entry) -> bool {
    encounter_targets(encounter).any(|id| id == entry.id)
}

/// The entries that this one cannot do without, if they can be known.
fn needs(entry: &Entry) -> Option<Vec<content::Reference>> {
    content::required_references(entry).or_stop().ok()
}

/// `Evocation Cantrip`, or `Level 3 Evocation`.
pub fn spell_kind(spell: &serde_yaml_ng::Value) -> Option<String> {
    let school = spell.get("school")?.as_str()?.trim();
    let mut letters = school.chars();
    let school = format!("{}{}", letters.next()?.to_uppercase(), letters.as_str());
    Some(match spell.get("level")?.as_u64()? {
        0 => format!("{school} Cantrip"),
        level => format!("Level {level} {school}"),
    })
}

/// The kind line of a reader. A built-in entry names its book.
pub fn rule_kind(listed: &str, builtin: bool) -> String {
    if !builtin {
        return listed.to_owned();
    }
    let kind = listed.strip_suffix(&format!(" · {BUILTIN_SHORT}"));
    format!("{} · {BUILTIN_NAME}", kind.unwrap_or(listed))
}

#[derive(
    Clone, Copy, Debug, Default, Hash, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
pub enum Scope {
    #[default]
    Uses,
    All,
    Builtin,
    Package(Uuid),
    Campaign,
}

pub fn scope_name(campaigns: &Campaigns, scope: Scope) -> String {
    let name = match scope {
        Scope::Uses => "This campaign can use",
        Scope::All => "Everything on this computer",
        Scope::Builtin => BUILTIN_NAME,
        Scope::Package(id) => {
            let package = campaigns.registered_module(id);
            package.map_or("A package", |package| package.name.as_str())
        }
        Scope::Campaign => MADE_HERE,
    };
    name.to_owned()
}

/// The scope inside a sentence: `No matches in …`.
pub fn scope_words(campaigns: &Campaigns, scope: Scope) -> String {
    match scope {
        Scope::Uses => "what this campaign can use".to_owned(),
        Scope::All => "everything on this computer".to_owned(),
        Scope::Campaign => "what is made for this campaign".to_owned(),
        Scope::Builtin | Scope::Package(_) => scope_name(campaigns, scope),
    }
}

/// A missing manifest has no baseline. An occupied path belongs to another note.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum ManifestPath {
    #[default]
    Ordinary,
    Missing,
    Occupied,
}

#[derive(Clone, Default)]
pub struct Note {
    pub path: String,
    pub text: SharedText,
    pub entry: Option<Entry>,
    pub error: Option<String>,
    pub fault: Option<FileFault>,
    pub manifest_path: ManifestPath,
    pub owner: Owner,
}

/// What a row says of its note.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowLine {
    /// What is wrong with the file.
    pub mark: Option<String>,
    /// Each value stays together, even when it contains a separator of its own.
    pub parts: Vec<String>,
    /// The facts that the line has no room for.
    pub rest: String,
    /// What tells it from another entry of its name: a heading near it, or its source.
    pub source: String,
    /// The same for two entries of one source.
    pub folder: Option<FileClue>,
    /// Another entry has its name.
    pub shared: bool,
    /// A folder by itself cannot distinguish namesakes in different sources.
    pub needs_source: bool,
}

impl RowLine {
    pub fn facts(&self) -> String {
        self.parts.join(" · ")
    }

    /// Append a matching passage or fact. Its range is now relative to the whole line.
    pub fn push_match(
        &mut self,
        words: String,
        hit: std::ops::Range<usize>,
    ) -> std::ops::Range<usize> {
        let start: usize = self.parts.iter().map(|part| part.len() + " · ".len()).sum();
        self.parts.push(words);
        self.rest.clear();
        start + hit.start..start + hit.end
    }

    pub fn whole(&self) -> String {
        let mut words = self.facts();
        words.push_str(&self.rest);
        words.push_str(&self.source);
        if let Some(folder) = &self.folder {
            words.push_str(" · ");
            words.push_str(folder);
        }
        self.marked(&words)
    }

    /// The words after what is wrong with the file.
    pub fn marked(&self, words: &str) -> String {
        match &self.mark {
            Some(mark) if words.is_empty() => format!("{} {mark}", icons::WARN),
            Some(mark) => format!("{} {mark} · {words}", icons::WARN),
            None => words.to_owned(),
        }
    }
}

impl Note {
    /// The same entry over this version of a file.
    pub fn over(&self, owner: Owner, path: &str, text: impl Into<SharedText>) -> Self {
        let mut note = Self {
            entry: self.entry.clone(),
            ..Self::read(owner, path, text)
        };
        if let Some(entry) = &mut note.entry {
            path.clone_into(&mut entry.path);
            note.error = None;
        }
        note
    }

    pub fn from_entry(entry: Entry, text: impl Into<SharedText>, owner: Owner) -> Self {
        Self {
            path: entry.path.clone(),
            text: text.into(),
            entry: Some(entry),
            owner,
            ..Self::default()
        }
    }

    /// A note as its file reads.
    pub fn read(owner: Owner, path: &str, text: impl Into<SharedText>) -> Self {
        let text = text.into();
        let parsed = Entry::parse_in_campaign(path, &text, owner.key().campaign_id());
        Self {
            path: path.to_owned(),
            error: parsed.as_ref().err().cloned(),
            entry: parsed.ok(),
            text,
            owner,
            ..Self::default()
        }
    }

    pub fn file(&self) -> FileId {
        (self.owner.key(), self.path.clone())
    }

    pub fn repair_problem(&self, text: &str) -> (Option<String>, Option<usize>) {
        let campaign = self.owner.key().campaign_id();
        crate::content_workspace::repair_problem_in(&self.path, text, campaign)
    }

    pub fn manifest_gone(&self) -> bool {
        self.manifest_path == ManifestPath::Missing
    }

    pub fn occupied_manifest(&self) -> bool {
        self.manifest_path == ManifestPath::Occupied
    }

    pub fn is_manifest(&self) -> bool {
        self.occupied_manifest()
            || matches!(self.owner, Owner::Package(_))
                && match &self.entry {
                    Some(entry) => entry.kind == "package",
                    None => {
                        self.path == "Package.md"
                            || self.text.lines().any(|line| line == "splat_kind: package")
                    }
                }
    }

    pub fn name(&self) -> &str {
        match (&self.owner, &self.entry) {
            (Owner::Package(module), _) if self.manifest_gone() => &module.name,
            (_, Some(entry)) => &entry.name,
            _ => &self.path,
        }
    }

    pub fn section(&self) -> Section {
        self.entry
            .as_ref()
            .map_or(Section::Unreadable, Section::for_entry)
    }

    /// World and Encounters show this note, so the Library lists it only for a search.
    pub fn has_own_page(&self) -> bool {
        matches!(self.owner, Owner::Campaign(_)) && self.entry.as_ref().is_some_and(has_own_page)
    }
}

/// World and Encounters show an entry of this kind when it is the campaign's own.
pub fn has_own_page(entry: &Entry) -> bool {
    ["world", "encounter", "encounter_group"].contains(&&*entry.kind)
}

/// How a note is found: by what it is, and by what it leads to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum What {
    /// Its id or its key.
    Is,
    Path,
    /// Its name or its file's name, in lower case.
    Name,
    /// An alternative link destination. This does not make two entries namesakes.
    Alias,
    /// An id or key that it cannot do without.
    Needs,
    /// Roster IDs outside the complete requirement index, for repair advice.
    RosterLink,
    /// An id or key in its World fields.
    Points,
    CopyOf,
    /// The words of a link in its text, or the file that a path leads to, in lower case.
    Link,
    /// The heading that it is under in its book.
    Under,
    /// The empty key lists all unread files. A readable ID also indexes an invalid note.
    Unread,
}

fn named(reference: &content::Reference) -> String {
    match reference {
        content::Reference::Id(id) => id.to_string(),
        content::Reference::Key(key) => key.clone(),
    }
}

fn own_names(entry: &Entry) -> impl Iterator<Item = String> {
    std::iter::once(entry.id.to_string()).chain(entry.key.clone())
}

/// The links of a note by name, and the files that its links by path can mean, from its folder and
/// from the top. All in lower case. YAML gives the names in its properties.
fn links_as_read(note: &Note) -> [Vec<String>; 2] {
    use content::links::RelativePath;
    let (_, front, body) = crate::link_rename::parts(&note.text);
    let front = crate::link_rename::names_as_read(front);
    // The parser is the cost of a load, so it reads the text once, and only for a link.
    let linked = ["[[", "](", "]:"].iter().any(|mark| body.contains(mark));
    let read = linked.then(|| content::written::Written::of_body(body));
    let links = crate::world::links_in_file(&front).into_iter();
    let links = links.chain(read.iter().flat_map(crate::world::names_in));
    let links: Vec<_> = links.map(|(_, name)| name).collect();
    let paths = read.iter().flat_map(|read| read.paths());
    let paths = paths.filter(|path| !path.picture);
    let paths = paths.filter_map(|path| RelativePath::of(&path.to));
    let folder = note.path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let wiki = links.iter().filter_map(|link| RelativePath::wiki(link));
    let files = wiki
        .chain(paths)
        .flat_map(|link| [link.placed(folder), Some(link.path)]);
    let files = files.flatten().map(|path| path.to_lowercase()).collect();
    [links, files]
}

fn keys_of(note: &Note) -> HashSet<(What, String)> {
    use content::uses::UseTarget;
    let stem = Path::new(&note.path)
        .file_stem()
        .and_then(|stem| stem.to_str());
    let names = [Some(note.name()), stem].into_iter().flatten();
    let mut keys: HashSet<_> = names
        .map(|name| (What::Name, name.to_lowercase()))
        .collect();
    keys.insert((What::Path, note.path.clone()));
    if note.owner.editable() {
        let [links, paths] = links_as_read(note);
        keys.extend(paths.into_iter().map(|path| (What::Link, path)));
        for link in links {
            keys.extend(
                content::links::LinkText::of(&link)
                    .lower()
                    .map(|l| (What::Link, l)),
            );
            keys.insert((What::Link, link));
        }
    }
    let Some(entry) = &note.entry else {
        keys.insert((What::Unread, String::new()));
        if let Some(id) = crate::content_workspace::note_id(&note.text) {
            keys.insert((What::Unread, id.to_string()));
        }
        return keys;
    };
    keys.extend(own_names(entry).map(|name| (What::Is, name)));
    keys.extend(
        content::formats::aliases(entry)
            .into_iter()
            .map(|name| (What::Alias, content::links::fold(name))),
    );
    let parent = entry.fields.conversion_heading().parent;
    keys.extend(parent.map(|parent| (What::Under, parent.to_owned())));
    let required = needs(entry);
    keys.extend(
        roster_links(entry, required.is_some()).map(|id| (What::RosterLink, id.to_string())),
    );
    match required {
        Some(needs) => keys.extend(needs.iter().map(|need| (What::Needs, named(need)))),
        None => drop(keys.insert((What::Unread, String::new()))),
    }
    let world = entry.fields.get("splat_world").into_iter();
    let fields = world.flat_map(content::uses::world_references);
    for target in fields
        .filter(|v| v.is_string())
        .flat_map(content::uses::world_targets)
    {
        match target {
            UseTarget::Id(id) => drop(keys.insert((What::Points, id.to_string()))),
            UseTarget::Key(key) => drop(keys.insert((What::Points, key))),
            UseTarget::Name(name) => drop(keys.insert((What::Points, name))),
            UseTarget::Anything => {}
        }
    }
    if let Some(origin) = entry.fields.get("splat_origin") {
        let part = |name| origin.get(name).and_then(serde_yaml_ng::Value::as_str);
        let copied = [part("id"), part("key")].into_iter().flatten();
        keys.extend(copied.map(|name| (What::CopyOf, name.to_owned())));
    }
    keys
}

/// What still uses an entry, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryUsers {
    pub requires: Vec<String>,
    pub links: Vec<String>,
    pub copies: Vec<String>,
    pub unread: Vec<String>,
}

/// A way to end a double: these files get their own ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    pub label: String,
    pub target: String,
    pub files: usize,
    pub help: Option<String>,
    /// The copies with the text that the DM saw.
    pub copies: Vec<(DuplicateCopy, SharedText)>,
}

/// The notes of all sources. A note keeps its position until the next load.
#[derive(Default)]
pub struct Loaded {
    pub catalogue: Option<CatalogueSource>,
    pub notes: Vec<Note>,
    pub owners: Vec<Owner>,
    pub uses: Option<HashSet<Uuid>>,
    pub chosen: Option<HashSet<Uuid>>,
    pub whole: crate::content_workspace::WholePackages,
    pub spells: spells::SpellCache,
    /// A failed campaign read that already has a row and an editable source.
    campaign_repair: Option<FileId>,
    load_errors: Vec<String>,
    by: HashMap<(What, String), Vec<usize>>,
    /// The notes that share an id or key with another.
    doubled: BTreeMap<usize, usize>,
    problems: BTreeMap<usize, Vec<problems::Problem>>,
    broken: Mutex<problems::Broken>,
    index: OnceLock<Arc<index::LibraryIndex>>,
    same_names: Mutex<HashMap<String, Arc<SameName>>>,
    package_folders: OnceLock<HashMap<OwnerKey, FileClue>>,
}

impl Loaded {
    pub fn new(notes: Vec<Note>) -> Self {
        let mut loaded = Self {
            notes,
            ..Self::default()
        };
        let keys: Vec<_> = loaded.notes.par_iter().map(keys_of).collect();
        for (at, keys) in keys.into_iter().enumerate() {
            loaded.list(at, keys);
        }
        loaded.doubled = (0..loaded.notes.len())
            .filter_map(|at| {
                let others = loaded.duplicates(at).len();
                (others > 0).then_some((at, others + 1))
            })
            .collect();
        loaded
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(notes: Vec<Note>) -> Self {
        let mut loaded = Self::new(notes);
        loaded.problems = loaded.check_all();
        loaded
    }

    pub fn index(&self) -> &Arc<index::LibraryIndex> {
        let index = || Arc::new(index::LibraryIndex::new(self));
        self.index.get_or_init(index)
    }

    fn at(&self, what: What, name: &str) -> &[usize] {
        self.by
            .get(&(what, name.to_owned()))
            .map_or(&[], Vec::as_slice)
    }

    fn list(&mut self, at: usize, keys: HashSet<(What, String)>) {
        for key in keys {
            let notes = self.by.entry(key).or_default();
            if let Err(place) = notes.binary_search(&at) {
                notes.insert(place, at);
            }
        }
    }

    /// Replace the note and say which readers still need a fresh load.
    pub fn set(&mut self, at: usize, note: Note) -> Recheck {
        let old = std::mem::replace(&mut self.notes[at], note);
        let mut twins = self.twins(&old);
        for key in keys_of(&old) {
            if let Some(notes) = self.by.get_mut(&key) {
                notes.retain(|&other| other != at);
                if notes.is_empty() {
                    self.by.remove(&key);
                }
            }
        }
        self.list(at, keys_of(&self.notes[at]));
        let check = self.recheck(at, &old);
        let note = &self.notes[at];
        let same = |a: &Entry, b: &Entry| (a.id, &a.key, &a.kind) == (b.id, &b.key, &b.kind);
        let moved = !(old.owner == note.owner
            && old.path == note.path
            && old.name() == note.name()
            && old.section() == note.section()
            && old
                .entry
                .as_ref()
                .zip(note.entry.as_ref())
                .is_some_and(|(a, b)| same(a, b)));
        twins.extend(self.twins(note));
        self.changed(at, twins, moved);
        check
    }

    pub fn push(&mut self, note: Note) -> usize {
        let at = self.notes.len();
        self.notes.push(note);
        self.list(at, keys_of(&self.notes[at]));
        self.recheck(at, &Note::default());
        self.changed(at, self.twins(&self.notes[at]), true);
        at
    }

    fn twins(&self, note: &Note) -> Vec<usize> {
        let names = note.entry.iter().flat_map(own_names);
        names
            .flat_map(|name| self.at(What::Is, &name).to_vec())
            .collect()
    }

    fn changed(&mut self, at: usize, twins: Vec<usize>, moved: bool) {
        let note = &self.notes[at];
        if !moved
            && matches!(note.owner, Owner::Campaign(_))
            && note
                .entry
                .as_ref()
                .is_some_and(|entry| entry.kind == "world")
            && let Some(source) = &mut self.catalogue
        {
            source.follow_world(&note.path, &note.text);
        } else {
            self.catalogue = None;
        }
        for twin in twins {
            let others = self.duplicates(twin).len();
            if others == 0 {
                self.doubled.remove(&twin);
            } else {
                self.doubled.insert(twin, others + 1);
            }
        }
        if let Some(mut index) = self.index.take() {
            Arc::make_mut(&mut index).follow(self, at, moved);
            let _ = self.index.set(index);
        }
        self.spells.clear();
        self.same_names.get_mut().unwrap().clear();
        self.broken.get_mut().unwrap().stale.insert(at);
    }

    pub fn rename_package(&mut self, id: Uuid, name: &str) {
        self.package_folders.take();
        let notes = self.notes.iter_mut().map(|note| &mut note.owner);
        for source in self.owners.iter_mut().chain(notes) {
            if let Owner::Package(owner) = source
                && owner.id == id
            {
                name.clone_into(&mut owner.name);
            }
        }
        if let Some(index) = self.index.get_mut() {
            Arc::make_mut(index).follow_source(&self.notes, id);
        }
    }

    pub fn file(&self, owner: OwnerKey, path: &str) -> Option<usize> {
        let mut files = self.at(What::Path, path).iter().copied();
        files.find(|&at| self.notes[at].owner.key() == owner)
    }

    /// Sync can replace a damaged campaign file while Packages still offers to repair it.
    pub fn campaign_to_repair(&self, file: &FileId) -> Option<usize> {
        let (owner, path) = self
            .campaign_repair
            .as_ref()
            .filter(|current| *current == file)?;
        self.file(*owner, path)
    }

    pub fn entries_with_id(&self, id: Uuid) -> &[usize] {
        self.at(What::Is, &id.to_string())
    }

    /// A copy can share an ID with a note that has no parsed entry.
    pub fn possible_copies(&self) -> impl Iterator<Item = &Note> {
        self.doubled
            .keys()
            .chain(self.at(What::Unread, ""))
            .map(|&at| &self.notes[at])
    }

    /// The files that hold this id, also those that cannot be read as an entry.
    pub fn files_with_id(&self, id: Uuid) -> Vec<usize> {
        let id = id.to_string();
        self.at(What::Is, &id)
            .iter()
            .chain(self.at(What::Unread, &id))
            .copied()
            .collect()
    }

    pub fn only_entry(&self, id: Uuid) -> Option<usize> {
        match self.entries_with_id(id) {
            [at] => Some(*at),
            _ => None,
        }
    }

    /// How many files at `path` hold the entry, over all folders.
    pub fn files_of(&self, id: Uuid, path: &str) -> usize {
        let files = self.entries_with_id(id).iter();
        files.filter(|&&at| self.notes[at].path == path).count()
    }

    pub fn package_name(&self, package: Uuid) -> Option<&str> {
        let mut found = self
            .entries_with_id(package)
            .iter()
            .map(|&at| &self.notes[at]);
        let manifest = found
            .find(|note| note.is_manifest() && note.owner.key() == OwnerKey::Package(package))?;
        Some(manifest.name())
    }

    /// The other notes with this note's id or key.
    pub fn duplicates(&self, at: usize) -> Vec<usize> {
        let mut twins = self.twins(&self.notes[at]);
        twins.retain(|&twin| twin != at);
        twins.sort_unstable();
        twins.dedup();
        twins
    }

    /// Why a draft of the note cannot be saved.
    pub fn draft_refusal(&self, at: usize, draft: &Result<Entry, String>) -> Option<String> {
        let entry = match draft {
            Ok(entry) => entry,
            Err(error) => return Some(error.clone()),
        };
        let note = &self.notes[at];
        if let Owner::Package(module) = &note.owner
            && note.is_manifest()
            && (entry.kind != "package" || entry.id != module.id)
        {
            return Some("Keep the registered package ID and use splat_kind: package.".into());
        }
        let old = note.entry.as_ref();
        if let Some(old) = old {
            let namespace = |entry: &Entry| entry.fields.get("splat_namespace").cloned();
            if entry.id != old.id || entry.kind != old.kind {
                return Some("Keep this entry’s UUID and kind unchanged.".into());
            }
            if matches!(note.owner, Owner::Campaign(_)) && entry.key != old.key {
                return Some("Keep the entry’s UUID, kind and key unchanged.".into());
            }
            if old.kind == "package" && namespace(entry) != namespace(old) {
                return Some("Keep the package namespace unchanged.".into());
            }
        }
        if let Some(flag) = entry
            .flags
            .iter()
            .find(|flag| flag.kind == content::layout::FlagKind::ConcentrationConflict)
        {
            return Some(flag.message.clone());
        }
        let known: Vec<_> = old.into_iter().flat_map(own_names).collect();
        let taken = own_names(entry).any(|name| {
            !known.contains(&name) && self.at(What::Is, &name).iter().any(|&other| other != at)
        });
        taken.then(|| "Another entry already uses this UUID or key.".into())
    }

    pub fn file_label(&self, note: &Note) -> String {
        let source = note.owner.source();
        let mut files = self
            .at(What::Path, &note.path)
            .iter()
            .map(|&at| &self.notes[at]);
        let others = |other: &&Note| other.owner.key() != note.owner.key();
        match files.clone().any(|other| others(&other)) {
            false => note.path.clone(),
            true if files.any(|other| others(&other) && other.owner.source() == source) => {
                format!("{source} · {}/{}", note.owner.folder(), note.path)
            }
            true => format!("{source} · {}", note.path),
        }
    }

    pub fn chose(&self, at: usize) -> bool {
        let entry = self.notes[at].entry.as_ref();
        let chosen = self.chosen.as_ref().zip(entry);
        chosen.is_some_and(|(chosen, entry)| chosen.contains(&entry.id))
    }

    pub fn in_scope(&self, at: usize, scope: Scope) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        splat::content::work::entry_work(splat::content::work::EntryWork::Scope);
        let note = &self.notes[at];
        !note.is_manifest()
            && match scope {
                Scope::All => true,
                Scope::Uses => self.uses.as_ref().is_none_or(|uses| {
                    matches!(note.owner, Owner::Campaign(_))
                        || self.doubled.contains_key(&at)
                        || note
                            .entry
                            .as_ref()
                            .is_some_and(|entry| uses.contains(&entry.id))
                }),
                Scope::Builtin => note.owner == Owner::Builtin,
                Scope::Package(id) => note.owner.package_id() == Some(id),
                Scope::Campaign => matches!(note.owner, Owner::Campaign(_)),
            }
    }

    fn same_name(&self, name: &str) -> Arc<SameName> {
        let name = name.to_lowercase();
        let mut known = self.same_names.lock().unwrap();
        if let Some(same) = known.get(&name) {
            return Arc::clone(same);
        }
        let mut same = SameName::default();
        let mut own = HashMap::<OwnerKey, Vec<usize>>::new();
        for &at in self.at(What::Name, &name) {
            #[cfg(any(test, feature = "test-support"))]
            splat::content::work::entry_work(splat::content::work::EntryWork::Compare);
            let note = &self.notes[at];
            // The other notes only have a file of this name.
            if note.name().to_lowercase() == name {
                same.count += 1;
                same.editable += usize::from(note.owner.editable());
                own.entry(note.owner.key()).or_default().push(at);
            }
        }
        // Repeating one package title takes space from the folders that
        // distinguish editions. Show the source when the titles differ.
        let mut sources = own.values().map(|rows| self.notes[rows[0]].owner.source());
        same.needs_source = sources
            .next()
            .is_some_and(|first| sources.any(|name| name != first));
        for notes in own.into_values().filter(|notes| notes.len() > 1) {
            let paths: Vec<_> = notes.iter().map(|&at| &*self.notes[at].path).collect();
            same.ends
                .extend(notes.into_iter().zip(FileClue::for_paths(&paths)));
        }
        Arc::clone(known.entry(name).or_insert(Arc::new(same)))
    }

    /// Compare every package with the same source name, even if a filter
    /// or the selected entry name leaves just one of them on screen.
    fn package_folders(&self) -> &HashMap<OwnerKey, FileClue> {
        self.package_folders.get_or_init(|| {
            let mut groups = HashMap::<_, Vec<_>>::new();
            for owner in &self.owners {
                groups.entry(owner.source()).or_default().push(owner);
            }
            let mut folders = HashMap::new();
            for owners in groups.into_values().filter(|owners| owners.len() > 1) {
                let labels = owners.iter().map(|owner| owner.folder()).collect();
                let keys = owners.into_iter().map(Owner::key);
                folders.extend(keys.zip(FileClue::for_labels(labels)));
            }
            folders
        })
    }

    fn distinguishing_folder(&self, at: usize, same: &SameName) -> Option<FileClue> {
        let owner = &self.notes[at].owner;
        let end = same.ends.get(&at).cloned();
        if let Owner::Package(_) = owner
            && let Some(folder) = self.package_folders().get(&owner.key())
        {
            return Some(end.unwrap_or_default().prefixed(folder, "/"));
        }
        end
    }

    pub fn has_editable_namesake(&self, note: &Note) -> bool {
        self.same_name(note.name()).editable > 1
    }

    /// A result already names its source. Keep the folder when that source has two namesakes.
    pub fn name_with_folder(&self, at: usize) -> String {
        let name = self.notes[at].name();
        let same = self.same_name(name);
        let folder = self.distinguishing_folder(at, &same);
        presentation::list_subtitle(name, folder.as_deref())
    }

    /// Tell an open entry apart from another one of the same name, even across scopes.
    pub fn name_with_source(&self, at: usize) -> String {
        let note = &self.notes[at];
        let same = self.same_name(note.name());
        if same.count < 2 {
            return note.name().to_owned();
        }
        let source = note.owner.source();
        match self.distinguishing_folder(at, &same) {
            Some(folder) => format!("{source} · {folder} · {}", note.name()),
            None => format!("{source} · {}", note.name()),
        }
    }

    /// The nearest heading before the note's, under the same parent, whose name is there once.
    /// A note with the name of its parent has the one after it.
    fn near_heading(&self, at: usize) -> Option<String> {
        let place = |at: usize| {
            let heading = self.notes[at].entry.as_ref()?.fields.conversion_heading();
            Some((heading.parent?, heading.first_line?))
        };
        let (note, (parent, start)) = (&self.notes[at], place(at)?);
        let first = parent.eq_ignore_ascii_case(note.name());
        let once = |name: &str| {
            let same = self.at(What::Name, &name.to_lowercase()).iter();
            let same = same.filter(|&&at| place(at).is_some_and(|(other, _)| other == parent));
            same.count() == 1
        };
        let under = self.at(What::Under, parent).iter().copied();
        let near = under.filter(|&other| {
            let line = place(other).map_or(start, |(_, line)| line);
            let side = if first { line > start } else { line < start };
            side && self.notes[other].owner == note.owner && once(self.notes[other].name())
        });
        let near = near.min_by_key(|&other| place(other).map(|(_, line)| line.abs_diff(start)))?;
        let mark = if first { "·" } else { "›" };
        Some(format!(" {mark} {}", self.notes[near].name()))
    }

    /// The note's kind and facts, then its source unless `scope` says it, then its place.
    pub fn subtitle(&self, at: usize, scope: Option<Scope>) -> String {
        self.subtitle_line(at, scope).whole()
    }

    fn subtitle_line(&self, at: usize, scope: Option<Scope>) -> RowLine {
        let facts = |_, entry: &Entry| (presentation::subtitle_parts(entry), String::new());
        self.described(at, scope, facts)
    }

    fn described(
        &self,
        at: usize,
        scope: Option<Scope>,
        facts: impl Fn(usize, &Entry) -> (Vec<String>, String),
    ) -> RowLine {
        let note = &self.notes[at];
        let same = self.same_name(note.name());
        let source = match &note.owner {
            _ if note.has_own_page() => Some(match note.section() {
                Section::World => "In World",
                _ => "In Encounters",
            }),
            Owner::Builtin => (same.editable != 0).then_some(BUILTIN_SHORT),
            Owner::Package(module) if scope == Some(Scope::Package(module.id)) => None,
            Owner::Campaign(_) if scope == Some(Scope::Campaign) => None,
            owner => Some(owner.source()),
        };
        let mut rest = String::new();
        let words = match (&note.entry, &note.fault) {
            (Some(entry), _) => {
                let (words, more) = facts(at, entry);
                rest = more;
                words
            }
            (None, Some(fault)) => vec![format!("{} {}", icons::ERROR, fault.cause())],
            (None, None) => {
                let (_, line) = note.repair_problem(&note.text);
                let line = line.map(|line| format!("Line {line}"));
                vec![format!(
                    "{} {}",
                    icons::ERROR,
                    line.as_deref().unwrap_or("Cannot be read")
                )]
            }
        };
        let folder = match note.owner {
            Owner::Builtin => None,
            _ => self.distinguishing_folder(at, &same),
        };
        // Rules of one chapter can have one name: the heading near each tells them apart. A note
        // under no heading reads no other note here.
        let under = note.entry.as_ref().map(|e| e.fields.conversion_heading());
        let under = under.is_some_and(|heading| heading.parent.is_some());
        let twins = self.at(What::Name, &note.name().to_lowercase()).iter();
        let twins = twins.filter(|&&twin| twin != at && self.notes[twin].owner == note.owner);
        let mut twins = twins.filter_map(|&twin| Some((twin, self.notes[twin].entry.as_ref()?)));
        let twin = under && twins.any(|(twin, entry)| facts(twin, entry).0 == words);
        let near = twin.then(|| self.near_heading(at)).flatten();
        let source = source.map(|source| format!(" · {source}"));
        RowLine {
            mark: None,
            parts: words,
            rest,
            source: near.into_iter().chain(source).collect(),
            folder,
            shared: same.count > 1,
            needs_source: same.needs_source,
        }
    }

    /// The row of a note in a list. The list of one kind does not name the kind.
    pub fn row_line(
        &self,
        at: usize,
        place: (index::Place, Option<facts::Fact>),
        index: Option<&crate::lookup::ContentIndex>,
    ) -> RowLine {
        self.row_line_with_armor(at, place, index, None)
    }

    pub fn row_line_with_armor(
        &self,
        at: usize,
        ((scope, section), sorted): (index::Place, Option<facts::Fact>),
        index: Option<&crate::lookup::ContentIndex>,
        armor: Option<&str>,
    ) -> RowLine {
        let named = section == Section::All;
        let line = self.described(at, Some(scope), |other, entry| {
            let facts = self.index().facets(other);
            let armor = armor.filter(|_| other == at);
            facts
                .and_then(|facets| facts::line(entry, facets, named, sorted, armor))
                .unwrap_or_else(|| (presentation::subtitle_parts(entry), String::new()))
        });
        let mark = self.row_mark(at, index);
        RowLine { mark, ..line }
    }

    pub fn users_of(&self, at: usize) -> EntryUsers {
        let Some(entry) = &self.notes[at].entry else {
            return EntryUsers::default();
        };
        let own: Vec<_> = own_names(entry).collect();
        // A link by a name that another entry has opens that one, without this entry.
        let elsewhere = |name: &String| {
            let mut others = self
                .at(What::Name, name)
                .iter()
                .chain(self.at(What::Alias, name))
                .filter(|&&other| other != at);
            others.any(|&at| self.notes[at].entry.is_some() && self.in_scope(at, Scope::Uses))
        };
        let mut words = content::links::names_of(entry);
        words.retain(|name| !elsewhere(name));
        words.push(entry.id.to_string());
        let find = |what: What, names: &[String]| -> BTreeSet<usize> {
            let users = names.iter().flat_map(|name| self.at(what, name));
            users.copied().filter(|&user| user != at).collect()
        };
        let names = |users: BTreeSet<usize>| -> Vec<String> {
            users
                .into_iter()
                .map(|user| self.notes[user].name().to_owned())
                .collect()
        };
        let mut links = find(What::Link, &words);
        links.retain(|&user| {
            links_as_read(&self.notes[user])[0]
                .iter()
                .any(|target| words.contains(target))
        });
        links.extend(find(What::Points, &own));
        links.extend(find(What::Points, &words));
        let unread = find(What::Unread, &[String::new()]);
        EntryUsers {
            requires: names(find(What::Needs, &own)),
            links: names(links),
            copies: names(find(What::CopyOf, &own)),
            unread: unread
                .into_iter()
                .map(|user| self.notes[user].path.clone())
                .collect(),
        }
    }

    /// The notes with a link to the name `old`, to the file of this note or to its id or key.
    pub fn linking(&self, at: usize, old: &str) -> Vec<&Note> {
        let note = &self.notes[at];
        let id = note.entry.as_ref().map(|entry| entry.id.to_string());
        let links = [old.trim(), note.path.trim_end_matches(".md")];
        let links = links.into_iter().chain(id.as_deref());
        let links = links.map(|name| self.at(What::Link, &name.to_lowercase()));
        let own = note.entry.iter().flat_map(own_names);
        let needs = own.flat_map(|name| self.at(What::Needs, &name));
        let notes: BTreeSet<_> = links.flatten().chain(needs).collect();
        let notes = notes.into_iter().map(|&at| &self.notes[at]);
        notes.filter(|note| note.owner.editable()).collect()
    }

    /// Whether a link by its file, one by its id and one by its key can mean only this note.
    pub fn exact_links(&self, at: usize) -> [bool; 3] {
        let note = &self.notes[at];
        let entry = note.entry.as_ref();
        let key = entry.and_then(|entry| entry.key.as_ref());
        let only = |what, name: &String| self.at(what, name).len() == 1;
        [
            only(What::Path, &note.path),
            entry.is_some_and(|entry| only(What::Is, &entry.id.to_string())),
            key.is_some_and(|key| only(What::Is, key)),
        ]
    }

    /// Another note with the old or the new name of this one. With one, no link says which it means.
    pub fn also_named(&self, at: usize, old: &str, new: &str) -> Option<&Note> {
        let names = [old, new].map(str::to_lowercase);
        let mut notes = names.iter().flat_map(|name| self.at(What::Name, name));
        Some(&self.notes[*notes.find(|&&other| other != at)?])
    }

    fn copy_group(&self, files: &[usize]) -> Arc<CopyGroup> {
        let entries = files.iter().filter_map(|&at| self.notes[at].entry.as_ref());
        let names: HashSet<_> = entries.clone().flat_map(own_names).collect();
        let related = names.iter().flat_map(|name| self.at(What::Is, name));
        CopyGroup::library(entries, related.map(|&at| &self.notes[at]))
    }

    /// The ways to end the note's double, or nothing when it has none.
    pub fn repairs(&self, at: usize) -> Vec<Repair> {
        let mut files = self.duplicates(at);
        if files.is_empty() {
            return Vec::new();
        }
        files.push(at);
        let path = |&at: &usize| {
            let note = &self.notes[at];
            Some(note.owner.root()?.join(&note.path))
        };
        let first = crate::content_workspace::duplicate_repair_path(files.iter().filter_map(path));
        files.sort_by_key(|at| (path(at) != first, *at));
        let paths: Vec<_> = files
            .iter()
            .map(|&at| self.notes[at].path.as_str())
            .collect();
        let ends = crate::lookup::PathEnds::new(&paths);
        let name = |at: usize| {
            let note = &self.notes[at];
            ends.own(&note.path)
                .map(str::to_owned)
                .unwrap_or_else(|| self.file_label(note))
        };
        let group = self.copy_group(&files);
        let repair = |set: &[usize], what: String, target: String, help: String| {
            let group = if set.len() == 1 {
                group.clone()
            } else {
                self.copy_group(set)
            };
            let copies = set.iter().filter_map(|&at| {
                let note = &self.notes[at];
                Some((DuplicateCopy::library(note, &group)?, note.text.clone()))
            });
            Repair {
                label: format!("Make {what}"),
                target,
                files: files.len(),
                help: Some(help),
                copies: copies.collect(),
            }
        };
        let entry = |at: usize| self.notes[at].entry.as_ref();
        let same_id = files
            .iter()
            .all(|&file| entry(file).map(|e| e.id) == entry(at).map(|e| e.id));
        let key = entry(at).and_then(|e| e.key.as_ref());
        let same_key = key.is_some()
            && files
                .iter()
                .all(|&file| entry(file).and_then(|e| e.key.as_ref()) == key);
        let one = |(position, &file): (usize, &usize)| {
            let help = match files.as_slice() {
                [a, b] => {
                    let other = if position == 0 { *b } else { *a };
                    let remaining = name(other);
                    if same_id {
                        self.encounters_of(file).consequence(
                            &remaining,
                            &entry(other)?.kind,
                            position == 0,
                        )
                    } else {
                        format!("{remaining} keeps the key.")
                    }
                }
                _ if same_id => crate::world::remaining_copies(files.len()),
                _ if same_key => format!("{} files will still share the key.", files.len() - 1),
                _ => "Only this file gets a new ID and loses its key.".into(),
            };
            let what = format!("{} a separate entry", name(file));
            let choice = repair(&[file], what, self.file_label(&self.notes[file]), help);
            (!choice.copies.is_empty()).then_some(choice)
        };
        let mut repairs: Vec<_> = files.iter().enumerate().filter_map(one).collect();
        let mut offered = HashSet::new();
        for &file in &files {
            let owner = &self.notes[file].owner;
            if !offered.insert(owner.key()) {
                continue;
            }
            let other = |&&other: &&usize| self.notes[other].owner != *owner;
            let Some(&other) = files.iter().find(other) else {
                continue;
            };
            let other = &self.notes[other].owner;
            let set = self.copied_files(owner, other);
            if set.len() > 1 {
                let target = format!("all {} files in {}/", set.len(), owner.folder());
                let what = format!("{target} separate entries");
                let help = "The files get new IDs. Links between them follow.".to_owned();
                repairs.push(repair(&set, what, target, help));
            }
        }
        repairs
    }

    /// A repair may leave other copies of the open entry's ID or key.
    pub fn remaining_copy(&self, at: usize, changing: &HashSet<PathBuf>) -> Option<&Note> {
        let open = &self.notes[at];
        if !changing.contains(&open.owner.root()?.join(&open.path)) {
            return None;
        }
        let entry = open.entry.as_ref()?;
        for name in own_names(entry) {
            let mut left = self
                .at(What::Is, &name)
                .iter()
                .map(|&at| &self.notes[at])
                .filter(|note| {
                    note.owner
                        .root()
                        .is_some_and(|root| !changing.contains(&root.join(&note.path)))
                });
            if let (Some(first), Some(_)) = (left.next(), left.next()) {
                return Some(first);
            }
        }
        None
    }

    /// The files of a folder that have the ids of files in the other folder.
    fn copied_files(&self, owner: &Owner, other: &Owner) -> Vec<usize> {
        let own = |&at: &usize| {
            let note = &self.notes[at];
            let doubles = self.duplicates(at);
            let mut owners = doubles.iter().map(|&double| &self.notes[double].owner);
            note.owner == *owner
                && note.entry.is_some()
                && owners.clone().any(|double| double == other)
                && owners.all(|double| double != owner)
        };
        self.doubled.keys().copied().filter(own).collect()
    }

    fn encounters_of(&self, file: usize) -> RepairUsers {
        let Some(entry) = &self.notes[file].entry else {
            return RepairUsers::default();
        };
        let id = entry.id.to_string();
        let users = self
            .at(What::Needs, &id)
            .iter()
            .chain(self.at(What::RosterLink, &id));
        let users = users
            .filter(|&&at| at != file)
            .filter_map(|&at| self.notes[at].entry.as_ref());
        let mut affected = RepairUsers::default();
        for user in users.filter(|user| user.kind == "encounter") {
            affected.add(entry.id, user);
        }
        affected
    }
}

impl view::Links for Loaded {
    fn find(&self, reference: &content::Reference) -> Option<(usize, String)> {
        let &[at] = self.at(What::Is, &named(reference)) else {
            return None;
        };
        Some((at, self.notes[at].name().to_owned()))
    }

    fn find_spell(&self, reference: &content::Reference) -> Result<(usize, String), &'static str> {
        view::unique_spell(self, self.at(What::Is, &named(reference)).iter().copied())
    }

    fn spell_cache(&self) -> Option<&spells::SpellCache> {
        Some(&self.spells)
    }

    fn revision(&self) -> design::memo::Revision {
        self.spells.revision()
    }

    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)> {
        let spells = self.notes.iter().enumerate().filter(|(_, note)| {
            note.entry
                .as_ref()
                .is_some_and(|entry| entry.kind == "spell")
                && crate::lookup::names_word(text, note.name())
        });
        spells
            .map(|(at, note)| (at, note.name().to_owned()))
            .collect()
    }

    fn spell_named(&self, name: &str) -> Option<(usize, String)> {
        let notes = self.at(What::Name, &name.to_lowercase()).iter();
        let mut spells = notes.copied().filter_map(|at| {
            let entry = self.notes[at].entry.as_ref()?;
            let spell = entry.kind == "spell" && entry.name.eq_ignore_ascii_case(name);
            spell.then_some((at, entry))
        });
        let (at, spell) = spells.next()?;
        spells
            .all(|(_, other)| other.id != spell.id)
            .then(|| (at, spell.name.clone()))
    }

    fn entry(&self, at: usize) -> Option<&Entry> {
        self.notes.get(at)?.entry.as_ref()
    }

    fn is_builtin(&self, at: usize) -> bool {
        self.notes
            .get(at)
            .is_some_and(|note| note.owner == Owner::Builtin)
    }

    fn owner(&self, at: usize) -> Option<String> {
        Some(format!("{:?}", self.notes.get(at)?.owner.key()))
    }

    fn has_card(&self, at: usize) -> bool {
        self.entry(at)
            .is_some_and(|entry| self.files_of(entry.id, &entry.path) == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names and the paths that the links of a note can mean, from its folder and from the top.
    #[test]
    fn the_links_of_a_note_give_their_names_and_paths() {
        let owner = Owner::Package(Module {
            id: Uuid::from_u128(1),
            name: "Test".into(),
            path: "test".into(),
        });
        let note = |at: usize| {
            let id = Uuid::from_u128(at as u128 + 2);
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: rule\nsplat_name: Rule {at}\nby: '[[Smith''s Oath]]'\nsplat_rule: {{}}\n---\n[[Hob {at}|He]] and [[../Creatures/Red]]. `[[Code]]` [Ash](Ash%20{at}.md#Fire) ![Map](Map.md) [Elm][e] [Web](https://a.example/b.md)\n\n[e]: ../Elm.md\n"
            );
            let path = format!("Den/{at}.md");
            let entry = Entry::parse(&path, &text).unwrap();
            Note::from_entry(entry, text, owner.clone())
        };
        for at in [0, 2999] {
            let [names, paths] = links_as_read(&note(at));
            let hob = format!("hob {at}");
            assert_eq!(names, ["smith's oath", &hob, "../creatures/red"]);
            let red = ["creatures/red", "../creatures/red"].map(str::to_owned);
            let ash = [format!("den/ash {at}"), format!("ash {at}")];
            let elm = ["elm", "../elm"].map(str::to_owned);
            assert_eq!(paths, [red, ash, elm].concat());
        }
    }
}
