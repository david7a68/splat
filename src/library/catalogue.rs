//! The shared catalogue of built-in, package, and campaign entries.
#[path = "class.rs"]
pub mod class;
#[path = "creature.rs"]
pub mod creature;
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
    content_workspace::{CampaignDocument, Catalogue, DuplicateCopy},
    design::{
        self, icons,
        outcome::{Sentence, UndoStep},
    },
    matching::{Rank, Typed, with_other},
    persistence::{Campaign, Module},
    world::file_fault::FileFault,
};
pub use files::*;
use presentation::Section;
pub use problems::{Issue, Issues};
use splat::content::{
    self, Entry, SharedText,
    creature_filter::{Facets, Query},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use uuid::Uuid;

pub const BUILTIN_NAME: &str = "D&D 2024 · SRD 5.2.1";
pub const BUILTIN_SHORT: &str = "SRD";
pub const SAME_ENTRY: &str = "Same entry in two files";
pub const LINK_UPDATE_UNDO: UndoStep = UndoStep::words("Undo link update");
pub const PACKAGE_CHOICE_UNDO: UndoStep = UndoStep::words("Undo package choice");
pub static NOTE_CHANGED: Sentence = crate::sentence!(splat_campaign::file_batch::ENTRY_CHANGED);

/// How Lookup names the source of a built-in entry.
#[derive(Clone, Copy, Debug)]
pub(crate) enum BuiltinName {
    Alone,
    Shared,
}

impl BuiltinName {
    pub(crate) fn of(shared: bool) -> Self {
        if shared { Self::Shared } else { Self::Alone }
    }

    pub(crate) fn source(self) -> Option<&'static str> {
        matches!(self, Self::Shared).then_some(BUILTIN_SHORT)
    }
}

pub fn manifest_replace_help(path: &str) -> Sentence {
    crate::sentence!(
        "This keeps the package name and its links. It replaces the other contents of {}, including its description. The entries stay unchanged.",
        path
    )
}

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

pub fn name_list(names: &[String]) -> String {
    let shown = &names[..names.len().min(3)];
    if names.len() > 3 {
        return format!("{} and {} more", shown.join(", "), names.len() - 3);
    }
    splat_campaign::and_list(shown)
}

/// An encounter lists this creature, or the slot of this NPC.
pub fn encounter_uses_entry(encounter: &Entry, entry: &Entry) -> bool {
    use serde_yaml_ng::Value;
    let npc = (entry.kind == "world" && crate::world::fights(entry))
        .then(|| {
            entry
                .fields
                .get("splat_world")?
                .get("creature")?
                .get("id")?
                .as_str()
        })
        .flatten();
    let slots = encounter
        .fields
        .get("splat_encounter")
        .and_then(|setup| setup.get("roster"))
        .and_then(Value::as_sequence);
    needs(encounter).is_some_and(|needs| needs.contains(&content::Reference::Id(entry.id)))
        || npc.is_some()
            && slots.into_iter().flatten().any(|slot| {
                let id = slot.get("creature").and_then(|creature| creature.get("id"));
                let name = slot.get("overrides").and_then(|own| own.get("name"));
                id.and_then(Value::as_str) == npc
                    && name.and_then(Value::as_str) == Some(&entry.name)
            })
}

/// The entries that this one cannot do without, if they can be known.
fn needs(entry: &Entry) -> Option<Vec<content::Reference>> {
    match content::required_references(entry) {
        content::Requirements::Known(needs) => Some(needs),
        content::Requirements::Unknown(_) => None,
    }
}

pub fn spell_kind(spell: &serde_yaml_ng::Value) -> Option<(String, String)> {
    let school = spell.get("school")?.as_str()?.trim();
    let mut letters = school.chars();
    let school = format!("{}{}", letters.next()?.to_uppercase(), letters.as_str());
    Some(match spell.get("level")?.as_u64()? {
        0 => ("Cantrip".to_owned(), format!("{school} Cantrip")),
        level => (format!("Level {level}"), format!("Level {level} {school}")),
    })
}

/// The kind line of a reader. A spell names its school, and a built-in entry its book.
pub fn rule_kind(listed: &str, spell: Option<(String, String)>, builtin: bool) -> String {
    let source = format!(" · {BUILTIN_SHORT}");
    let mut parts: Vec<&str> = listed.split(" · ").collect();
    if let Some((list, reader)) = &spell {
        for part in parts.iter_mut().filter(|part| **part == list) {
            *part = reader;
        }
    }
    let line = parts.join(" · ");
    match builtin {
        true => format!(
            "{} · {BUILTIN_NAME}",
            line.strip_suffix(&source).unwrap_or(&line)
        ),
        false => line,
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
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
        Scope::Uses => "Available here",
        Scope::All => "All sources",
        Scope::Builtin => BUILTIN_NAME,
        Scope::Package(id) => {
            let package = campaigns.registered_module(id);
            package.map_or("A package", |package| package.name.as_str())
        }
        Scope::Campaign => "Campaign only",
    };
    name.to_owned()
}

#[derive(Clone, Default)]
pub struct Note {
    pub path: String,
    pub text: SharedText,
    pub entry: Option<Entry>,
    pub error: Option<String>,
    pub fault: Option<FileFault>,
    pub manifest_gone: bool,
    pub owner: Owner,
}

impl Note {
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
        let parsed = Entry::parse(path, &text);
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

    pub fn is_manifest(&self) -> bool {
        matches!(self.owner, Owner::Package(_))
            && match &self.entry {
                Some(entry) => entry.kind == "package",
                None => {
                    self.path == "Package.md"
                        || self.text.lines().any(|line| line == "splat_kind: package")
                }
            }
    }

    /// The kind that a note says it is, when it cannot be read.
    pub fn unreadable_kind(&self) -> Section {
        if self.is_manifest() {
            return Section::PackageDetails;
        }
        let known = |kind: &str| {
            let section = Section::for_kind(kind.trim().trim_matches(['\'', '"']));
            (![Section::Other, Section::Unreadable].contains(&section)).then_some(section)
        };
        let declared = |line: &str| known(line.strip_prefix("splat_kind: ")?);
        let field = |line: &str| known(line.strip_prefix("splat_")?.split_once(':')?.0);
        let mut lines = self.text.lines();
        lines
            .clone()
            .find_map(declared)
            .or_else(|| lines.find_map(field))
            .unwrap_or(Section::Unreadable)
    }

    pub fn name(&self) -> &str {
        match (&self.owner, &self.entry) {
            (Owner::Package(module), _) if self.manifest_gone => &module.name,
            (_, Some(entry)) => &entry.name,
            _ => &self.path,
        }
    }

    pub fn section(&self) -> Section {
        self.entry
            .as_ref()
            .map_or(Section::Unreadable, Section::for_entry)
    }

    fn search_rank(
        &self,
        section: Section,
        query: &Query,
        typed: &Typed,
        facets: Option<&Facets>,
    ) -> Option<Rank> {
        let words = query.words.as_str();
        if words.is_empty() && !query.names_facts() {
            let listed = section == Section::All || self.section() == section;
            return listed.then_some(Rank::typed(0));
        }
        if !query.accepts_facts(facets) {
            return None;
        }
        if words.is_empty() {
            return Some(Rank::typed(0));
        }
        let other = index::searched_path(&self.path).contains(words)
            || self.section().label().to_lowercase().contains(words)
            || facets.is_some_and(|facets| query.words_in(self.name(), facets));
        let name = self.name().to_lowercase();
        let name = match &self.entry {
            Some(entry) if entry.kind == "creature" => {
                typed.creature(&name, crate::matching::words(&name))
            }
            _ => typed.name(&name),
        };
        with_other(name, other)
    }
}

/// How a note is found: by what it is, and by what it leads to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum What {
    /// Its id or its key.
    Is,
    Path,
    /// Its name or its file's name, in lower case.
    Name,
    /// An id or key that it cannot do without.
    Needs,
    /// An id or key in its World fields.
    Points,
    CopyOf,
    /// The words of a link in its text, in lower case.
    Link,
    /// What it needs cannot be read.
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
        for link in crate::world::links_in(&note.text) {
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
        return keys;
    };
    keys.extend(own_names(entry).map(|name| (What::Is, name)));
    match needs(entry) {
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
    pub help: Option<String>,
    /// Each copy with the text that the DM saw.
    pub copies: Vec<(DuplicateCopy, String)>,
}

/// The notes of all sources. A note keeps its position until the next load.
#[derive(Default)]
pub struct Loaded {
    /// Tells this load from the others.
    pub load: design::memo::Revised<()>,
    pub notes: Vec<Note>,
    pub owners: Vec<Owner>,
    pub uses: Option<HashSet<Uuid>>,
    pub chosen: Option<HashSet<Uuid>>,
    pub whole: crate::content_workspace::WholePackages,
    pub spells: spells::SpellCache,
    load_errors: Vec<String>,
    by: HashMap<(What, String), Vec<usize>>,
    /// The notes that share an id or key with another.
    doubled: BTreeSet<usize>,
    /// The part of the book that tells apart two entries with one name and one parent.
    context: HashMap<usize, String>,
    problems: BTreeMap<usize, Vec<problems::Problem>>,
    broken: Mutex<problems::Broken>,
    index: OnceLock<index::LibraryIndex>,
}

impl Loaded {
    pub fn new(notes: Vec<Note>) -> Self {
        let mut loaded = Self {
            context: contexts(&notes),
            notes,
            ..Self::default()
        };
        for at in 0..loaded.notes.len() {
            loaded.list(at);
        }
        loaded.doubled = (0..loaded.notes.len())
            .filter(|&at| !loaded.duplicates(at).is_empty())
            .collect();
        loaded
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(notes: Vec<Note>) -> Self {
        let mut loaded = Self::new(notes);
        loaded.problems = loaded.check_all();
        loaded
    }

    pub fn index(&self) -> &index::LibraryIndex {
        self.index.get_or_init(|| index::LibraryIndex::new(self))
    }

    fn at(&self, what: What, name: &str) -> &[usize] {
        self.by
            .get(&(what, name.to_owned()))
            .map_or(&[], Vec::as_slice)
    }

    fn list(&mut self, at: usize) {
        for key in keys_of(&self.notes[at]) {
            let notes = self.by.entry(key).or_default();
            if let Err(place) = notes.binary_search(&at) {
                notes.insert(place, at);
            }
        }
    }

    /// Put a changed note in the place of the old one. The answer is false when other notes can
    /// have new problems: load again.
    pub fn set(&mut self, at: usize, note: Note) -> bool {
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
        self.list(at);
        let own = self.recheck(at, &old);
        let note = &self.notes[at];
        let same = |a: &Entry, b: &Entry| (a.id, &a.key, &a.kind) == (b.id, &b.key, &b.kind);
        let moved = !(old.owner == note.owner
            && old.name() == note.name()
            && old.section() == note.section()
            && old
                .entry
                .as_ref()
                .zip(note.entry.as_ref())
                .is_some_and(|(a, b)| same(a, b)));
        twins.extend(self.twins(note));
        self.changed(at, twins, moved);
        own
    }

    pub fn push(&mut self, note: Note) -> usize {
        let at = self.notes.len();
        self.notes.push(note);
        self.list(at);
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
        for twin in twins {
            match self.duplicates(twin).is_empty() {
                true => self.doubled.remove(&twin),
                false => self.doubled.insert(twin),
            };
        }
        if let Some(mut index) = self.index.take() {
            index.follow(self, at, moved);
            let _ = self.index.set(index);
        }
        self.spells.clear();
        self.broken.get_mut().unwrap().stale.insert(at);
    }

    pub fn rename_package(&mut self, id: Uuid, name: &str) {
        for note in &mut self.notes {
            if let Owner::Package(owner) = &mut note.owner
                && owner.id == id
            {
                name.clone_into(&mut owner.name);
            }
        }
    }

    pub fn file(&self, owner: OwnerKey, path: &str) -> Option<usize> {
        let mut files = self.at(What::Path, path).iter().copied();
        files.find(|&at| self.notes[at].owner.key() == owner)
    }

    pub fn entries_with_id(&self, id: Uuid) -> &[usize] {
        self.at(What::Is, &id.to_string())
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
        let note = &self.notes[at];
        !note.is_manifest()
            && match scope {
                Scope::All => true,
                Scope::Uses => self.uses.as_ref().is_none_or(|uses| {
                    matches!(note.owner, Owner::Campaign(_))
                        || self.doubled.contains(&at)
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

    /// The note's kind and facts, then its source unless `scope` says it, then its place.
    pub fn subtitle(&self, at: usize, scope: Option<Scope>) -> String {
        let note = &self.notes[at];
        let named = |other: &&Note| other.name().to_lowercase() == note.name().to_lowercase();
        let peers = self.at(What::Name, &note.name().to_lowercase()).iter();
        let peers = peers
            .filter(|&&peer| peer != at)
            .map(|&peer| &self.notes[peer]);
        let mut peers = peers.filter(named);
        let source = match &note.owner {
            Owner::Builtin => peers
                .any(|peer| peer.owner.editable())
                .then_some(BUILTIN_SHORT),
            Owner::Package(module) if scope == Some(Scope::Package(module.id)) => None,
            Owner::Campaign(_) if scope == Some(Scope::Campaign) => None,
            owner => Some(owner.source()),
        };
        let mut line = match (&note.entry, &note.fault) {
            (Some(entry), _) => presentation::subtitle(entry),
            (None, Some(fault)) => format!("{} {}", icons::ERROR, fault.cause()),
            (None, None) => {
                let (_, line) = crate::content_workspace::repair_problem(&note.path, &note.text);
                let line = line.map(|line| format!("Line {line}"));
                format!(
                    "{} {}",
                    icons::ERROR,
                    line.as_deref().unwrap_or("Cannot be read")
                )
            }
        };
        let heading = note
            .entry
            .as_ref()
            .map(|entry| entry.fields.conversion_heading());
        if let Some(context) = self.context.get(&at)
            && let Some(parent) = heading.and_then(|heading| heading.parent)
        {
            match parent.eq_ignore_ascii_case(note.name()) {
                true => line.push_str(&format!(" · {context}")),
                false => {
                    let parent = format!(" · {parent}");
                    line = line.replace(&parent, &format!("{parent} › {context}"));
                }
            }
        }
        let folder = match &note.owner {
            Owner::Campaign(_) if peers.any(|peer| peer.owner.key() == note.owner.key()) => {
                let folder = note.path.rsplit_once('/').map(|(folder, _)| folder);
                Some(folder.unwrap_or("Main folder").to_owned())
            }
            Owner::Package(module) => {
                let mut owners = self.owners.iter();
                owners
                    .any(|other| other.source() == module.name && *other != note.owner)
                    .then(|| note.owner.folder())
            }
            _ => None,
        };
        let folder = folder.map(|folder| format!("{folder}/"));
        for part in source.into_iter().chain(folder.as_deref()) {
            line.push_str(&format!(" · {part}"));
        }
        line
    }

    /// A list row's second line: what is wrong with the file, then its subtitle.
    pub fn row_line(
        &self,
        at: usize,
        scope: Scope,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> String {
        let line = self.subtitle(at, Some(scope));
        match self.row_mark(at, index) {
            Some(mark) => format!("{mark} · {line}"),
            None => line,
        }
    }

    /// A saved roster of the campaign, outside the `changing` files, that needs the creature.
    pub fn roster_using(&self, id: Uuid, changing: &[&Path]) -> Option<&str> {
        let users = self
            .at(What::Needs, &id.to_string())
            .iter()
            .map(|&at| &self.notes[at]);
        let mut rosters = users.filter(|note| {
            let entry = note.entry.as_ref().map_or("", |entry| entry.kind.as_str());
            let path = note.owner.root().map(|root| root.join(&note.path));
            matches!(note.owner, Owner::Campaign(_))
                && ["encounter", "encounter_group"].contains(&entry)
                && path.is_some_and(|path| !changing.contains(&path.as_path()))
        });
        Some(rosters.next()?.path.as_str())
    }

    pub fn users_of(&self, at: usize) -> EntryUsers {
        let Some(entry) = &self.notes[at].entry else {
            return EntryUsers::default();
        };
        let own: Vec<_> = own_names(entry).collect();
        let mut words = content::links::names_of(entry);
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
            let targets = crate::world::links_in(&self.notes[user].text);
            targets.iter().any(|target| words.contains(target))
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

    /// The notes with a link to the name `old`.
    pub fn linking(&self, old: &str) -> Vec<&Note> {
        let notes = self.at(What::Link, &old.trim().to_lowercase()).iter();
        notes.map(|&at| &self.notes[at]).collect()
    }

    /// Whether a rename of the note can change the links to it: no other note has either name.
    pub fn can_rename_links(&self, at: usize, old: &str, new: &str) -> bool {
        let names = [old, new].map(str::to_lowercase);
        names
            .iter()
            .all(|name| self.at(What::Name, name).iter().all(|&other| other == at))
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
        let copy = |&at: &usize| {
            let note = &self.notes[at];
            Some((DuplicateCopy::library(note)?, note.text.to_string()))
        };
        let name = |at: usize| {
            let file = |at: usize| Path::new(&self.notes[at].path).file_name();
            let shown = file(at).unwrap_or_default().to_string_lossy();
            match files
                .iter()
                .filter(|&&other| file(other) == file(at))
                .count()
            {
                1 => shown.into_owned(),
                _ => format!("{shown} in {}/", self.notes[at].owner.folder()),
            }
        };
        let consequence = |copied: &[usize], remaining: &str, keeps: bool| {
            let users = self.encounters_of(copied);
            let kept_by = crate::world::KeptBy::Encounters(&users);
            (!users.is_empty())
                .then(|| crate::world::duplicate_consequence(kept_by, remaining, keeps).to_string())
        };
        let mut repairs: Vec<_> = (files.iter().enumerate())
            .filter_map(|(position, file)| {
                let remaining = files[usize::from(position == 0)];
                Some(Repair {
                    label: format!("Make {} a separate entry", name(*file)),
                    help: consequence(&[*file], &name(remaining), position == 0),
                    copies: vec![copy(file)?],
                })
            })
            .collect();
        // Two copies of one folder: each folder can get new ids at once.
        let [a, b] = [files[0], files[1]].map(|at| self.notes[at].owner.key());
        let owner = |at: &usize| self.notes[*at].owner.key();
        let paired = |at: &usize| match self.duplicates(*at)[..] {
            [twin] => [[a, b], [b, a]].contains(&[owner(at), owner(&twin)]),
            _ => false,
        };
        let doubled = |at: &&usize| !self.notes[**at].is_manifest();
        let doubled: Vec<usize> = self.doubled.iter().filter(doubled).copied().collect();
        if files.len() == 2 && a != b && doubled.iter().all(paired) {
            for (position, &file) in files.iter().enumerate() {
                let inside: Vec<_> = doubled
                    .iter()
                    .copied()
                    .filter(|at| owner(at) == owner(&file))
                    .collect();
                let folder = |at: usize| self.notes[at].owner.folder();
                if inside.len() < 2 {
                    continue;
                }
                let Some(copies) = inside.iter().map(copy).collect() else {
                    continue;
                };
                let remaining = format!("the files in {}/", folder(files[1 - position]));
                repairs.push(Repair {
                    label: format!(
                        "Make all {} files in {}/ separate entries",
                        inside.len(),
                        folder(file)
                    ),
                    help: consequence(&inside, &remaining, position == 0),
                    copies,
                });
            }
        }
        repairs
    }

    /// The encounters, outside `copied`, that use one of these entries.
    fn encounters_of(&self, copied: &[usize]) -> Vec<String> {
        let mut names = BTreeSet::new();
        for entry in copied
            .iter()
            .filter_map(|&at| self.notes[at].entry.as_ref())
        {
            let world = entry.fields.get("splat_world");
            let npc = world.and_then(|world| world.get("creature")?.get("id")?.as_str());
            let ids = [Some(entry.id.to_string()), npc.map(str::to_owned)];
            for user in ids.iter().flatten().flat_map(|id| self.at(What::Needs, id)) {
                if let Some(user) = self.notes[*user]
                    .entry
                    .as_ref()
                    .filter(|_| !copied.contains(user))
                    && user.kind == "encounter"
                    && encounter_uses_entry(user, entry)
                {
                    names.insert(user.name.clone());
                }
            }
        }
        names.into_iter().collect()
    }

    fn resolve(&self, reference: &content::Reference) -> Option<usize> {
        match self.at(What::Is, &named(reference)) {
            [at] => Some(*at),
            _ => None,
        }
    }
}

/// The section before or in each entry that shares its name and its parent with another.
fn contexts(notes: &[Note]) -> HashMap<usize, String> {
    use std::ops::Bound::{Excluded, Unbounded};
    let mut headings = Vec::new();
    let mut counts = HashMap::new();
    for (at, note) in notes.iter().enumerate() {
        let Some(entry) = &note.entry else { continue };
        let heading = entry.fields.conversion_heading();
        let Some(parent) = heading.parent else {
            continue;
        };
        *counts.entry((parent, note.name())).or_insert(0_usize) += 1;
        if let Some(start) = heading.first_line {
            headings.push((at, note.owner.key(), parent, note.name(), start));
        }
    }
    let mut sections = HashMap::<_, BTreeMap<_, _>>::new();
    for &(_, owner, parent, name, start) in &headings {
        if counts[&(parent, name)] == 1 {
            sections
                .entry((owner, parent))
                .or_default()
                .entry(start)
                .or_insert(name);
        }
    }
    let context = |(at, owner, parent, name, start): (usize, OwnerKey, &str, &str, _)| {
        let lines = sections
            .get(&(owner, parent))
            .filter(|_| counts[&(parent, name)] > 1)?;
        let (_, context) = match parent.eq_ignore_ascii_case(name) {
            true => lines.range((Excluded(start), Unbounded)).next()?,
            false => lines.range(..start).next_back()?,
        };
        Some((at, (*context).to_owned()))
    };
    headings.into_iter().filter_map(context).collect()
}

impl view::Links for Loaded {
    fn find(&self, reference: &content::Reference) -> Option<(usize, String)> {
        let at = self.resolve(reference)?;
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
