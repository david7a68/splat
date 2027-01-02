//! What a campaign uses of its packages, and the guarded writes that copy, separate and repair
//! their notes.
use crate::{
    campaigns::Campaigns,
    file_act::{Wrote, save_entry, writable},
    file_batch::{Change, FileAct, held},
    library::{OwnerKey, note_path, note_path_rule, note_text, package_without_campaign},
    persistence::{Campaign, Module, old_names_after},
};
use petgraph::graphmap::DiGraphMap;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
use splat::character::campaign_package;
use splat::content::formats::{DNDBEYOND_CAMPAIGN_ID, DNDBEYOND_CAMPAIGN_NAME};
use splat::content::list_formats::{
    RosterSource, Take, Taken, package_words, swap_package_row, take_package,
};
use splat::content::package_names::{PackageNames, Registered, known_names};
pub use splat::content::patch_fields;
use splat::content::{self, Entry, Reference};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError, mpsc},
};
use uuid::Uuid;

/// Why a note does not parse, and the line to look at.
pub fn repair_problem(path: &str, text: &str) -> (Option<String>, Option<usize>) {
    repair_problem_in(path, text, None)
}

pub fn repair_problem_in(
    path: &str,
    text: &str,
    campaign: Option<Uuid>,
) -> (Option<String>, Option<usize>) {
    static PROBLEMS: splat::memo::Memo<(Option<String>, Option<usize>)> =
        splat::memo::Memo::new(64);
    let owner = campaign.as_ref().map_or(&[][..], |id| id.as_bytes());
    PROBLEMS.get_or(&[path.as_bytes(), text.as_bytes(), owner], || {
        let Err(problem) = Entry::parse_in_campaign(path, text, campaign) else {
            return (None, None);
        };
        let yaml = splat_content::properties_yaml(text).unwrap_or_default();
        let yaml = splat_content::normalise_line_endings(yaml.trim_end());
        let Some(error) = serde_yaml_ng::from_str::<Value>(&yaml).err() else {
            return (Some(problem), None);
        };
        if let Some((words, line)) = bracket_problem(&yaml, path, text) {
            return (Some(words), Some(line));
        }
        let Some(line) = error.location().map(|at| at.line() + 1) else {
            return (Some(problem), None);
        };
        let words = format!(
            "Check line {line}. A property is a name, a colon and a value, as in splat_name: Goblin."
        );
        (Some(words), Some(line))
    })
}

/// The notes of a folder that do not parse, each with what to repair.
pub fn folder_faults(folder: &content::Folder) -> impl Iterator<Item = (String, String)> + '_ {
    folder.errors.iter().map(|error| {
        let text = folder.text(&error.path);
        let why =
            text.and_then(|text| repair_problem_in(&error.path, text, folder.expected_campaign).0);
        let why = why.unwrap_or_else(|| error.message.clone());
        (error.path.clone(), why)
    })
}

/// The repair for an unclosed list or group, shared with plain World notes.
pub(crate) fn bracket_problem(yaml: &str, path: &str, text: &str) -> Option<(String, usize)> {
    let (bracket, line, row) = open_bracket(yaml)?;
    let (thing, end) = match bracket {
        '[' => ("list", ']'),
        _ => ("group", '}'),
    };
    let key = row.split_once(':').map(|(name, _)| name.trim());
    let repair = match key {
        Some("splat_schema") => "Use splat_schema: 2.".to_owned(),
        Some("splat_id") => "Use the original ID without brackets.".to_owned(),
        Some("splat_name" | "splat_namespace" | "splat_key") => {
            "Use one text value in quotes.".to_owned()
        }
        Some("splat_kind") => match path {
            "Campaign.md" => "For a campaign, use splat_kind: campaign.",
            "Package.md" => "For a package, use splat_kind: package.",
            _ if note_property(text, "splat_namespace:").is_some() => {
                "Use splat_kind: campaign for a campaign or splat_kind: package for a package."
            }
            _ => "Use one kind, for example splat_kind: rule.",
        }
        .to_owned(),
        _ => format!("Add {end} at its end."),
    };
    let words = format!("Line {line} opens a {thing} with {bracket} that never closes. {repair}");
    Some((words, line))
}

/// The first bracket of the properties that never closes, and its line in the note.
fn open_bracket(yaml: &str) -> Option<(char, usize, &str)> {
    let mut open = Vec::new();
    for (at, line) in yaml.lines().enumerate() {
        let mut quote = None;
        for c in line.chars() {
            match (quote, c) {
                (Some(end), _) if end == c => quote = None,
                (None, '\'' | '"') => quote = Some(c),
                (None, '#') => break,
                (None, '[' | '{') => open.push((c, at + 2, line)),
                (None, ']' | '}') => drop(open.pop()),
                _ => {}
            }
        }
    }
    open.first().copied()
}

pub fn note_id(text: &str) -> Option<Uuid> {
    content::file_id(text).named()
}

fn note_property(text: &str, property: &str) -> Option<String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    lines
        .take_while(|line| line.trim() != "---")
        .find_map(|line| serde_yaml_ng::from_str(line.strip_prefix(property)?).ok())
}

pub(crate) const OTHER_ID: &str = "has another splat_id than the one that Splat knows";
pub const DELETED_MANIFEST: &str = "The package manifest was deleted. Entries are still available. Write it again, or restore it from a backup.";
pub fn manifest_fault_tone(on_disk: bool) -> crate::design::Tone {
    if on_disk {
        crate::design::Tone::Error
    } else {
        crate::design::Tone::Warning
    }
}

pub(crate) fn manifest_path_in(folder: &content::Folder, module: &Module) -> String {
    manifest_path_or(folder, module, None).to_owned()
}

// Only a new repair starts at Package.md. A draft has its own original path.
fn manifest_path_or<'a>(
    folder: &'a content::Folder,
    module: &Module,
    original: Option<&'a Entry>,
) -> &'a str {
    let read = module.manifest_in(&folder.entries);
    let read = read.map(|entry| entry.path.as_str());
    let path = read.or_else(|| unread_manifest(folder, &module.path));
    path.or_else(|| original.map(|entry| entry.path.as_str()))
        .unwrap_or("Package.md")
}

/// The file of the folder that says that it is a package, and that Splat cannot read.
pub(crate) fn unread_manifest<'a>(folder: &'a content::Folder, root: &Path) -> Option<&'a str> {
    let says_package = |path: &str| {
        let kept = folder.text(path).map(str::to_owned);
        let text = kept.or_else(|| fs::read_to_string(root.join(path)).ok());
        text.is_some_and(|text| {
            text.lines()
                .any(|line| line.trim() == "splat_kind: package")
        })
    };
    let mut unread = folder.errors.iter().map(|error| error.path.as_str());
    unread.find(|path| *path == "Package.md" || says_package(path))
}

const COPY_CHANGED: &str = "The copy changed on disk. Keep it, and change the link in Markdown.";

/// An owner at the folder it had when its notes were read.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct RepairKey {
    pub owner: OwnerKey,
    pub root: PathBuf,
}

impl RepairKey {
    /// The current Library can omit an owner the Undo still has to check.
    pub fn check_undo<'a>(
        &self,
        campaigns: &Campaigns,
        files: impl Iterator<Item = &'a Path>,
    ) -> Result<(), String> {
        let mut files = files.peekable();
        if let Some(path) = files.peek()
            && let OwnerKey::Package(id) = self.owner
        {
            let module = campaigns
                .registered_module(id)
                .filter(|m| m.path == self.root)
                .ok_or_else(|| {
                    format!(
                        "Add the package with {} to Splat again, then undo.",
                        path.display()
                    )
                })?;
            module.check_entry_owner()?;
        }
        content::check_file_owners(&self.root, self.owner.campaign_id(), files)
    }

    pub fn current(&self, campaigns: &Campaigns) -> bool {
        match self.owner {
            OwnerKey::Campaign(id) => campaigns.open_at() == Some((id, self.root.clone())),
            OwnerKey::Package(id) => campaigns
                .registered_module(id)
                .is_some_and(|m| m.path == self.root),
            OwnerKey::Builtin => false,
        }
    }
}

/// What the DM saw before choosing a new name or separating a copy. The first
/// heading can follow the name even when its spelling differs only in case.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ReviewedName {
    id: Uuid,
    kind: String,
    key: Option<String>,
    name: String,
    heading: Option<Arc<str>>,
}

impl ReviewedName {
    pub(crate) fn shown(item: &crate::lookup::Item) -> Self {
        Self::new(&item.entry, item.source_heading.clone())
    }

    fn of(entry: &Entry) -> Self {
        Self::new(entry, first_heading(&entry.body).map(Arc::from))
    }

    fn new(entry: &Entry, heading: Option<Arc<str>>) -> Self {
        Self {
            id: entry.id,
            kind: entry.kind.clone(),
            key: entry.key.clone(),
            name: entry.name.clone(),
            heading,
        }
    }

    pub(crate) fn check_unique(
        &self,
        campaign: &Campaign,
        path: &str,
        text: &str,
    ) -> Result<(), String> {
        self.check(path, text)?;
        let folder = campaign.read_folder()?;
        if let Some(copy) = folder
            .entries
            .iter()
            .find(|entry| entry.id == self.id && entry.path != path)
        {
            return Err(format!(
                "{} also has the ID of {path}. Check the copies first.",
                copy.path
            ));
        }
        Ok(())
    }

    fn check(&self, path: &str, text: &str) -> Result<Entry, String> {
        Entry::parse(path, text)
            .ok()
            .filter(|entry| Self::of(entry) == *self)
            .ok_or_else(|| format!("{path} changed on disk. Check the note and try again."))
    }
}

pub(crate) fn first_heading(body: &str) -> Option<&str> {
    body.trim_start_matches(['\r', '\n'])
        .lines()
        .next()
        .filter(|first| first.starts_with("# "))
}

/// A choice depends on the files keeping their IDs as well as the one getting
/// a new ID. Library also offers repairs for entries with the same key.
#[derive(Debug, PartialEq, Eq, Hash)]
struct Claim {
    key: RepairKey,
    path: String,
    seen: ReviewedName,
}

impl Claim {
    fn new(owner: OwnerKey, root: &Path, entry: &Entry) -> Self {
        Self {
            key: RepairKey {
                owner,
                root: root.to_owned(),
            },
            path: entry.path.clone(),
            seen: ReviewedName::of(entry),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyGroup {
    ids: HashSet<Uuid>,
    keys: HashSet<String>,
    files: HashSet<Arc<Claim>>,
}

impl CopyGroup {
    pub(crate) fn library<'a>(
        changing: impl Iterator<Item = &'a Entry>,
        related: impl Iterator<Item = &'a crate::library::Note>,
    ) -> Arc<Self> {
        let mut group = Self::default();
        for entry in changing {
            group.ids.insert(entry.id);
            group.keys.extend(entry.key.clone());
        }
        for note in related {
            if let (Some(root), Some(entry)) = (note.owner.root(), &note.entry) {
                let file = Claim::new(note.owner.key(), root, entry);
                group.files.insert(Arc::new(file));
            }
        }
        Arc::new(group)
    }

    /// A campaign-only choice can become a Library repair while it is on screen.
    fn check_owners(&self, modules: &[Module], campaign: Option<&Campaign>) -> Result<(), String> {
        let packages = modules.iter().map(|module| RepairKey {
            owner: OwnerKey::Package(module.id),
            root: module.path.clone(),
        });
        let active = campaign.map(|campaign| RepairKey {
            owner: OwnerKey::Campaign(campaign.id),
            root: campaign.path.clone(),
        });
        self.check(packages.chain(active))
    }

    /// Walk each folder once per choice, including folders where a new copy can
    /// have arrived. A fault in an unrelated folder need not stop this repair.
    fn check(&self, owners: impl IntoIterator<Item = RepairKey>) -> Result<(), String> {
        let mut left = self.files.clone();
        let changed =
            |path: &str| format!("The copies of {path} changed. Check the files and try again.");
        let read = |key: &RepairKey| content::read_campaign(&key.root, key.owner.campaign_id());
        let mut check = |key: &RepairKey, folder: Result<Arc<content::Folder>, String>| {
            let Ok(folder) = folder else {
                return Ok(());
            };
            let claimed = folder.entries.iter().filter(|entry| {
                self.ids.contains(&entry.id)
                    || entry
                        .key
                        .as_ref()
                        .is_some_and(|key| self.keys.contains(key))
            });
            let mut paths = Vec::new();
            for entry in claimed {
                if !left.remove(&Claim::new(key.owner, &key.root, entry)) {
                    return Err(changed(&entry.path));
                }
                paths.push(Path::new(&entry.path));
            }
            content::check_file_owners(&key.root, key.owner.campaign_id(), paths.into_iter())
        };

        // Keep at most two folder reads in flight. Each reader holds a cache
        // lock while parsing on Rayon, so run the second read outside that pool.
        // Only the caller checks claims and ownership, in the original order.
        let mut owners = owners.into_iter().peekable();
        while let Some(first) = owners.next() {
            let second = owners.next_if(|next| {
                let (Ok(a), Ok(b)) = (first.root.canonicalize(), next.root.canonicalize()) else {
                    return false;
                };
                !a.starts_with(&b) && !b.starts_with(&a)
            });
            let Some(second) = second else {
                check(&first, read(&first))?;
                continue;
            };
            std::thread::scope(|scope| {
                let other = std::thread::Builder::new().spawn_scoped(scope, || read(&second));
                check(&first, read(&first))?;
                let result = match other {
                    Ok(job) => job.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
                    Err(_) => read(&second),
                };
                check(&second, result)
            })?;
        }
        if let Some(missing) = left.iter().next() {
            return Err(changed(&missing.path));
        }
        Ok(())
    }
}

/// One of the files that claim an identity, as the page showed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateCopy {
    file: Arc<Claim>,
    group: Arc<CopyGroup>,
    short: Arc<str>,
}

impl DuplicateCopy {
    fn campaign(
        claims: &[IndexedEntry],
        catalogue: &Catalogue,
        campaign: &Campaign,
    ) -> Arc<[Self]> {
        let mut files: Vec<_> = claims
            .iter()
            .map(|claim| {
                let (owner, root) = catalogue.claim_owner(claim, campaign);
                Arc::new(Claim::new(owner, root, &claim.entry))
            })
            .collect();
        // Put the likely copy first in every campaign chooser.
        let first = duplicate_repair_path(files.iter().map(|file| PathBuf::from(&file.path)));
        files.sort_by_key(|file| {
            (
                file.key.owner != OwnerKey::Campaign(campaign.id),
                Some(Path::new(&file.path)) != first.as_deref(),
            )
        });
        let group = Arc::new(CopyGroup {
            ids: HashSet::from([claims[0].entry.id]),
            keys: HashSet::new(),
            files: files.iter().cloned().collect(),
        });
        let paths: Vec<_> = claims.iter().map(|item| item.entry.path.as_str()).collect();
        let ends = crate::lookup::PathEnds::new(&paths);
        files
            .into_iter()
            .map(|file| Self {
                short: ends.own(&file.path).unwrap_or(&file.path).into(),
                file,
                group: group.clone(),
            })
            .collect()
    }

    pub(crate) fn library(note: &crate::library::Note, group: &Arc<CopyGroup>) -> Option<Self> {
        let file = Claim::new(note.owner.key(), note.owner.root()?, note.entry.as_ref()?);
        Some(Self {
            short: note.path.as_str().into(),
            file: group.files.get(&file)?.clone(),
            group: group.clone(),
        })
    }

    pub fn path(&self) -> &str {
        &self.file.path
    }

    pub fn short_path(&self) -> &str {
        &self.short
    }

    pub fn id(&self) -> Uuid {
        self.file.seen.id
    }

    pub fn count(&self) -> usize {
        self.group.files.len()
    }

    pub fn kind(&self) -> &str {
        &self.file.seen.kind
    }

    pub fn root(&self) -> &Path {
        &self.key().root
    }

    pub fn key(&self) -> &RepairKey {
        &self.file.key
    }

    pub fn changed(&self) -> String {
        format!(
            "{} is no longer the copy shown. Nothing was changed.",
            self.path()
        )
    }

    pub(crate) fn campaign_file(&self) -> bool {
        matches!(self.file.key.owner, OwnerKey::Campaign(_))
    }

    pub fn campaign_note(&self) -> bool {
        self.campaign_file() && self.kind() == "world"
    }

    pub fn needs_library(&self) -> bool {
        self.group
            .files
            .iter()
            .any(|file| !matches!(file.key.owner, OwnerKey::Campaign(_)))
    }

    pub const CHECK_LIBRARY: &str = "A package also has this ID. Separate the files in Library.";

    pub(crate) fn in_campaign(
        &self,
        campaign: &Campaign,
        modules: &[Module],
    ) -> Result<Uuid, String> {
        self.check_campaign(campaign)?;
        self.group.check_owners(modules, Some(campaign))?;
        Ok(self.file.seen.id)
    }

    fn check_campaign(&self, campaign: &Campaign) -> Result<(), String> {
        if self.key().owner != OwnerKey::Campaign(campaign.id)
            || self.root() != campaign.path
            || self.group.files.len() < 2
        {
            return Err(self.changed());
        }
        if self.needs_library() {
            return Err(Self::CHECK_LIBRARY.into());
        }
        Ok(())
    }

    /// Check both IDs in one pass. After Undo the new ID must still be free.
    pub(crate) fn check_swap(
        &self,
        campaign: &Campaign,
        modules: &[Module],
        separate: Uuid,
        written: &str,
    ) -> Result<(), String> {
        self.check_campaign(campaign)?;
        let current = Entry::parse(self.path(), written)?;
        let mut group = CopyGroup {
            ids: HashSet::from([self.id(), separate]),
            files: self.group.files.clone(),
            ..Default::default()
        };
        group.files.remove(&self.file);
        group.files.insert(Arc::new(Claim::new(
            self.key().owner,
            self.root(),
            &current,
        )));
        group.check_owners(modules, Some(campaign))
    }

    fn entry(&self, text: &str) -> Result<Entry, String> {
        self.file.seen.check(self.path(), text)
    }

    /// Library also rewrites links throughout the entry. Keep its check of the
    /// whole body and every property, but use the current YAML with its comments.
    fn library_source(&self, seen: &str) -> Result<(Entry, String), String> {
        let text = crate::world::file_fault::read_note(self.root(), self.path())?;
        let entry = self.entry(&text)?;
        if text != seen {
            let properties = |text: &str| {
                let yaml = splat_content::properties_yaml(text)?;
                serde_yaml_ng::from_str::<Value>(yaml).ok()
            };
            let same = properties(seen).is_some_and(|old| Some(old) == properties(&text));
            if !same || entry.body != self.entry(seen)?.body {
                return Err(self.changed());
            }
        }
        Ok((entry, text))
    }

    pub(crate) fn separate(&self, text: &str, id: Uuid) -> Result<(Entry, String), String> {
        let entry = self.entry(text)?;
        let after = new_note_identity(text, self.path(), id)?;
        Ok((entry, after))
    }
}

pub fn new_note_identity(text: &str, path: &str, id: Uuid) -> Result<String, String> {
    let entry = Entry::parse(path, text)?;
    let redirected = redirect_reference(text, &entry, id)?;
    separate_identity(&entry, &redirected, id)
}

fn separate_identity(entry: &Entry, text: &str, id: Uuid) -> Result<String, String> {
    let name = Path::new(&entry.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name.")?;
    let after = patch_fields(
        text,
        &[
            ("splat_id", Some(id.to_string().into())),
            ("splat_key", None),
            ("splat_name", Some(name.into())),
        ],
    )?;
    Ok(rename_first_heading(after, &entry.name, name))
}

/// The title in the note, where `editor_body` finds it, follows the name.
pub(crate) fn rename_first_heading(mut after: String, old: &str, name: &str) -> String {
    let body = splat_content::split_note(&after)
        .map_or_else(|| after.trim_start_matches('\u{feff}'), |(_, body)| body)
        .trim_start_matches(['\r', '\n']);
    if let Some(first) = first_heading(body).map(str::trim_end)
        && content::links::title_line(first, old)
    {
        let start = after.len() - body.len();
        after.replace_range(start..start + first.len(), &format!("# {name}"));
    }
    after
}

fn copy_source(folder: &content::Folder, entry: &Entry) -> Result<String, String> {
    folder
        .text(&entry.path)
        .map(str::to_owned)
        .ok_or_else(|| format!("{} has no readable text.", entry.path))
}

/// Notes that got new identities together: the links between them follow.
pub struct NewIdentities {
    pub edits: ContentEdits,
    redirects: Redirects,
}

impl NewIdentities {
    /// Undo restores the old IDs and retires all the replacements together.
    pub fn new_ids(&self) -> Vec<Uuid> {
        self.redirects.replacements.values().copied().collect()
    }

    /// `notes` have the folder, the note, its text as the page showed it, and its new id.
    fn prepare(
        notes: Vec<(PathBuf, Entry, String, Uuid)>,
        change: impl Fn(&Entry, &str, Uuid) -> Result<String, String>,
    ) -> Result<(PendingEdits, Redirects), String> {
        let redirects = Redirects::new(notes.iter().map(|(_, entry, _, id)| (entry, *id)));
        let files = notes.into_iter().map(|(root, entry, seen, id)| {
            let after = redirects.apply(&entry.path, &change(&entry, &seen, id)?)?;
            Ok((root, entry.path.clone(), seen, after))
        });
        let edits = PendingEdits::new(files.collect::<Result<_, String>>()?)?;
        Ok((edits, redirects))
    }

    pub fn separate(
        copies: &[(DuplicateCopy, content::SharedText)],
        campaigns: &Campaigns,
    ) -> Result<Self, String> {
        let (first, _) = copies.first().ok_or("Choose a copy first.")?;
        first
            .group
            .check_owners(campaigns.modules(), campaigns.active_campaign().as_ref())?;
        let notes = copies.iter().map(|(copy, seen)| {
            let (root, id) = (copy.root().to_owned(), crate::hermetic::new_uuid());
            let (entry, before) = copy.library_source(seen)?;
            Ok((root, entry, before, id))
        });
        let notes = notes.collect::<Result<_, String>>()?;
        let (edits, redirects) = Self::prepare(notes, separate_identity)?;
        Ok(Self {
            edits: edits.write()?,
            redirects,
        })
    }

    /// Point the encounters and groups of the campaign at the new notes in `copy`. The answer
    /// has their names, and the files that cannot be read.
    pub fn use_in_rosters(
        &self,
        copy: &Module,
        campaign: &Campaign,
        modules: &[Module],
        may_change: impl FnOnce(&[PathBuf]) -> Result<(), String>,
    ) -> Result<(ContentEdits, Vec<String>, Vec<String>), String> {
        let copied = package_without_campaign(&copy.path)?;
        let mut manifests = copied
            .entries
            .iter()
            .filter(|entry| entry.kind == "package");
        if manifests.next().map(|entry| entry.id) != Some(copy.id) || manifests.next().is_some() {
            return Err("Check Package.md in the copy. Nothing was changed.".into());
        }
        let original = self
            .redirects
            .replacements
            .iter()
            .find_map(|(&old, &new)| (new == copy.id).then_some(old));
        let original = original.ok_or("Check the original package before changing encounters.")?;
        let catalogue = Catalogue::load(modules, Some(campaign))?;
        let links = catalogue.links();
        let original_entries = catalogue.entries.values().filter(|item| {
            item.owner != copy.id && matches!(item.entry.kind.as_str(), "creature" | "world")
        });
        let before_copy = content::formats::Readable::new(original_entries.map(|item| &item.entry));
        let folder = catalogue
            .campaign_files
            .as_ref()
            .ok_or("Check the campaign folder.")?;
        let (mut files, mut names) = (Vec::new(), Vec::new());
        let mut unread: Vec<_> = folder
            .errors
            .iter()
            .map(|error| error.path.clone())
            .collect();
        for entry in &folder.entries {
            if !matches!(entry.kind.as_str(), "encounter" | "encounter_group") {
                continue;
            }
            let before = copy_source(folder, entry)?;
            if entry
                .flags
                .iter()
                .any(|flag| flag.kind != content::layout::FlagKind::CreatureNotFound)
            {
                unread.push(entry.path.clone());
                continue;
            }
            let mut unresolved = false;
            let source = RosterSource::Catalogue(links);
            let after = content::list_formats::redirect_creatures(&before, source, |now, raw| {
                // The copy can make a name ambiguous. Try it without the copy only
                // when the full reader found neither a match nor a saved ID or key.
                let previous = match now {
                    Some(identity) => before_copy.identity(identity),
                    None => raw.and_then(|name| before_copy.resolve(name, |_| true).ok()),
                };
                let Some(old) = previous else {
                    let copied = now.and_then(|identity| links.identity(identity));
                    unresolved |= !copied.is_some_and(|id| {
                        let item = &catalogue.entries[&id];
                        item.owner == copy.id
                            && item.entry.kind == "creature"
                            && !catalogue.claimed.contains_key(&id)
                    });
                    return Ok(None);
                };
                let Some(&id) = self.redirects.replacements.get(&old) else {
                    return Ok(None);
                };
                let found = &catalogue.entries[&old];
                if found.owner != original
                    || found.entry.kind != "creature"
                    || catalogue.claimed.contains_key(&old)
                {
                    unresolved = true;
                    return Ok(None);
                }
                let there = catalogue.entries.get(&id);
                if !there.is_some_and(|item| item.owner == copy.id && item.entry.kind == "creature")
                    || catalogue.claimed.contains_key(&id)
                {
                    let path = &found.entry.path;
                    return Err(format!(
                        "Splat cannot find {path} in the copy. Nothing was changed."
                    ));
                }
                Ok(Some(EntryRef::redirected(id, raw).value()))
            })
            .map_err(|why| format!("{}: {why}", entry.path))?
            .text;
            if unresolved {
                unread.push(entry.path.clone());
            } else if before != after {
                names.push(catalogue.note_label(entry));
                files.push((campaign.path.clone(), entry.path.clone(), before, after));
            }
        }
        let paths: Vec<_> = files
            .iter()
            .map(|(root, path, ..)| root.join(path))
            .collect();
        may_change(&paths)?;
        campaign.check_files(paths.iter().map(PathBuf::as_path))?;
        Ok((ContentEdits::write(files)?, names, unread))
    }
}

/// A new campaign must not write sessions or fights through a path back to the original.
fn check_copy_storage(root: &Path, manifest: &Entry) -> Result<(), String> {
    use crate::session_notes::{DEFAULT_FOLDER, FOLDER_FIELD};
    use splat_campaign::campaign::StorageFolder::{Runs, Sessions};
    let campaign = Campaign::local(manifest.id, &manifest.name, root);
    for (kind, field, default) in [
        (Sessions, FOLDER_FIELD, DEFAULT_FOLDER),
        (Runs, "splat_run_folder", "Encounter Runs"),
    ] {
        let invalid = || {
            format!(
                "In the copied {}, set {field} to a folder inside the copy. Use a path without symbolic links.",
                manifest.path
            )
        };
        let name = manifest
            .fields
            .get(field)
            .map_or(Some(default), Value::as_str);
        let path = campaign
            .storage_folder(name.ok_or_else(invalid)?, kind)
            .map_err(|_| invalid())?;
        let relative = path
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(invalid)?;
        if !relative.is_empty() {
            note_path(root, relative).map_err(|_| invalid())?;
        }
    }
    Ok(())
}

/// The owner that the DM saw before naming the copy.
enum CopyOwner<'a> {
    Package(&'a Module),
    Campaign(&'a Campaign, &'a mut content::SeenCampaigns),
}

/// A copied folder registered beside its original: every note has a new identity.
pub struct PackageCopy {
    pub module: Module,
    pub notes: NewIdentities,
}

/// The registration and optional package choice must use the manifest that the batch will write.
pub(crate) struct FolderCopyPlan {
    module: Module,
    manifest: Entry,
    edits: PendingEdits,
    redirects: Redirects,
}

impl FolderCopyPlan {
    pub(crate) fn campaign(&self) -> Result<Campaign, String> {
        campaign_metadata(&self.manifest, &self.module.path)
    }

    pub(crate) fn changes(&self) -> &[Change<String, String>] {
        &self.edits.changes
    }

    /// Start watching the copied files only after the whole batch succeeds.
    pub(crate) fn completed(self) -> PackageCopy {
        PackageCopy {
            module: self.module,
            notes: NewIdentities {
                edits: self.edits.completed(),
                redirects: self.redirects,
            },
        }
    }

    fn choice(
        &self,
        campaigns: &Campaigns,
        owner: Uuid,
    ) -> Result<(ChoiceWrite, PendingEdits), String> {
        let campaign = campaigns.choice_campaign(owner)?;
        let document = CampaignDocument::load(&campaign)?;
        let modules = campaigns.modules().iter().chain([&self.module]);
        let names = PackageNames::with_copy(registered(modules), &self.manifest);
        let package = (Some(self.module.id), self.module.name.as_str());
        document.prepare_choice(package, Take::All, &Default::default(), &names)
    }
}

impl PackageCopy {
    pub fn register(
        campaigns: &mut Campaigns,
        chosen: &Path,
        source: &Module,
        name: &str,
        use_in: Option<Uuid>,
    ) -> Result<(Self, Option<ChoiceWrite>), String> {
        campaigns.check_package(&source.path, None)?;
        let plan = Self::prepare_owner(chosen, name, CopyOwner::Package(source))?;
        let choice = use_in
            .map(|owner| plan.choice(campaigns, owner))
            .transpose()
            .map_err(|why| format!("Could not use the copy: {why}"))?;
        let related = choice.iter().flat_map(|(_, edits)| &edits.changes);
        let changes = plan.changes().iter().chain(related);
        let namespace = plan
            .manifest
            .fields
            .get("splat_namespace")
            .and_then(Value::as_str);
        campaigns.register_copy_module(plan.module.clone(), namespace, changes)?;
        Ok((plan.completed(), choice.map(|(write, _)| write)))
    }

    pub(crate) fn prepare_campaign(
        chosen: &Path,
        source: &Campaign,
        name: &str,
        seen: &mut content::SeenCampaigns,
    ) -> Result<FolderCopyPlan, String> {
        Self::prepare_owner(chosen, name, CopyOwner::Campaign(source, seen))
    }

    fn prepare_owner(
        chosen: &Path,
        name: &str,
        mut source: CopyOwner<'_>,
    ) -> Result<FolderCopyPlan, String> {
        let (root, kind) = match &source {
            CopyOwner::Campaign(campaign, _) => (campaign.path.as_path(), "campaign"),
            CopyOwner::Package(_) => (chosen, "package"),
        };
        let name = name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(format!("Type a {kind} name first."));
        }
        let root = root
            .canonicalize()
            .map_err(splat_content::file_fault::on_read(root))?;
        let folder = match &mut source {
            CopyOwner::Campaign(_, seen) => seen.read(&root)?,
            CopyOwner::Package(_) => package_without_campaign(&root)?,
        };
        let entries = &folder.entries;
        if let Some(error) = folder.errors.first() {
            return Err(format!(
                "Repair {} before you add this {kind}. {}",
                error.path, error.message
            ));
        }
        let mut manifests = entries.iter().filter(|e| e.kind == kind);
        let (Some(manifest), None) = (manifests.next(), manifests.next()) else {
            let manifest = match kind {
                "campaign" => "Campaign.md",
                _ => "Package.md",
            };
            return Err(format!("The copied folder must have one {manifest} file."));
        };
        // Check the same read that supplies the bytes for the batch. Edits to
        // unrelated fields and notes stay in the copy and in its Undo.
        match source {
            CopyOwner::Package(package) => {
                let file = &manifest.path;
                let retry = "Clear the Package folder field and choose the copy again.";
                if root != package.path || manifest.id != package.id {
                    return Err(format!(
                        "{file} is for a different package or folder. {retry}"
                    ));
                }
                if manifest.name != package.name {
                    return Err(format!(
                        "The name in {file} changed from “{}” to “{}”. {retry}",
                        package.name, manifest.name
                    ));
                }
            }
            CopyOwner::Campaign(campaign, seen) => {
                if &campaign_metadata(manifest, &root)? != campaign {
                    return Err(format!(
                        "{} changed. Check the copied campaign again.",
                        manifest.path
                    ));
                }
                seen.check_copy(chosen, &root, &manifest.path)?;
                check_copy_storage(&root, manifest)?;
            }
        }
        let ids: BTreeMap<_, _> = entries
            .iter()
            .map(|e| (e.id, crate::hermetic::new_uuid()))
            .collect();
        if ids.len() != entries.len() {
            return Err("Repair duplicate identities inside this folder first.".into());
        }
        let id = ids[&manifest.id];
        let namespace = format!("package_{}", id.simple());
        let notes = entries.iter().map(|entry| {
            let seen = copy_source(&folder, entry)?;
            Ok((root.clone(), entry.clone(), seen, ids[&entry.id]))
        });
        let notes = notes.collect::<Result<_, String>>()?;
        let (edits, redirects) = NewIdentities::prepare(notes, |entry, seen, new| {
            let key = format!("{namespace}:{}", new.simple());
            let mut fields = vec![
                ("splat_id", Some(new.to_string().into())),
                ("splat_key", Some(key.into())),
            ];
            if entry.kind != kind {
                return patch_fields(seen, &fields);
            }
            fields.push(("splat_name", Some(name.into())));
            fields.push(("splat_namespace", Some(namespace.clone().into())));
            let after = if kind == "campaign" {
                fields.push((DNDBEYOND_CAMPAIGN_ID, Some(Value::Null)));
                fields.push((DNDBEYOND_CAMPAIGN_NAME, Some(Value::Null)));
                let after = content::formats::patch_model(seen, &fields)?;
                let old = old_names_after(old_names(entry), &entry.name, name);
                with_old_names(&after, &old)?
            } else {
                patch_fields(seen, &fields)?
            };
            Ok(rename_first_heading(after, &entry.name, name))
        })?;
        let manifest = edits.entry(&manifest.path)?;
        Ok(FolderCopyPlan {
            module: Module {
                id,
                name: name.into(),
                path: root,
            },
            manifest,
            edits,
            redirects,
        })
    }

    pub(crate) fn campaign_undo_changes(
        &self,
        campaigns: &Campaigns,
    ) -> Result<Vec<Change<String, String>>, String> {
        campaigns.still_open(&Some((self.module.id, self.module.path.clone())))?;
        let edits = &self.notes.edits;
        let paths = edits.files.iter().map(|(_, path)| Path::new(path));
        content::check_campaign_files(&self.module.path, self.module.id, paths)?;
        Ok(PendingEdits::new(edits.inverse_files()?)?.changes)
    }

    pub fn undo_package(
        &self,
        campaigns: &mut Campaigns,
        mut related: Vec<FileEdit>,
    ) -> Result<(), String> {
        let mut files = self.notes.edits.inverse_files()?;
        files.append(&mut related);
        campaigns.unregister_module_with(&self.module, &PendingEdits::new(files)?.changes)
    }
}

pub type FileEdit = (PathBuf, String, String, String);

/// Validated note edits, before a write either alone or with the local registration.
struct PendingEdits {
    files: Vec<(PathBuf, String)>,
    changes: Vec<Change<String, String>>,
}

impl PendingEdits {
    fn new(files: Vec<FileEdit>) -> Result<Self, String> {
        let mut names = Vec::with_capacity(files.len());
        let mut changes = Vec::with_capacity(files.len());
        for (root, path, before, after) in files {
            Entry::parse(&path, &after)?;
            let file = note_path(&root, &path)?;
            writable(Some(&root), &file).map_err(|e| match e {
                crate::file_act::Refusal::ReadOnly(why) => format!("{path}: {}", why.reason()),
                e => e.note_words(&path),
            })?;
            changes.push(Change {
                path: file,
                before,
                after,
            });
            names.push((root, path));
        }
        Ok(Self {
            files: names,
            changes,
        })
    }

    fn entry(&self, path: &str) -> Result<Entry, String> {
        let mut files = self.files.iter().zip(&self.changes);
        let (_, change) = files
            .find(|((_, file), _)| file == path)
            .ok_or_else(|| format!("The copy has no {path}."))?;
        Entry::parse(path, &change.after)
    }

    fn completed(self) -> ContentEdits {
        ContentEdits {
            files: self.files,
            act: FileAct::completed(self.changes),
        }
    }

    fn write(self) -> Result<ContentEdits, String> {
        Ok(ContentEdits {
            files: self.files,
            act: FileAct::write(self.changes)?,
        })
    }
}

pub struct ContentEdits {
    files: Vec<(PathBuf, String)>,
    act: FileAct<String, String>,
}

impl ContentEdits {
    /// The files that these edits wrote, and that their Undo writes.
    pub fn paths(&self) -> Vec<PathBuf> {
        let files = self.act.files().iter();
        files.map(|file| file.path.clone()).collect()
    }

    /// A switched roster can already have had a separate row from the
    /// copy. Undo of the switch alone must come first in that case.
    pub fn restored_rosters(&self, retiring: &[Uuid]) -> Result<Vec<PathBuf>, String> {
        let retiring: HashSet<_> = retiring.iter().copied().collect();
        for ((_, path), change) in self.files.iter().zip(self.act.files()) {
            let before = Entry::parse(path, &change.before)?;
            if crate::library::encounter_targets(&before).any(|id| retiring.contains(&id)) {
                return Err(format!(
                    "{path} already used the copy. Undo the encounter changes first, then remove the copied creature and save."
                ));
            }
        }
        Ok(self.paths())
    }

    pub fn inverse_files(&self) -> Result<Vec<FileEdit>, String> {
        self.act.check_receipts()?;
        let files = self.files.iter().zip(self.act.files());
        let inverse = files.map(|((root, path), change)| {
            // Other line endings on disk are no change: the write starts from the bytes there.
            let now = held(&change.path, Some(change.after.as_bytes()))
                .map_err(|why| why.words(&change.path))?;
            let after = now
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| format!("{path} has no readable text."))?;
            Ok((root.clone(), path.clone(), after, change.before.clone()))
        });
        inverse.collect()
    }

    pub fn write(files: Vec<FileEdit>) -> Result<Self, String> {
        PendingEdits::new(files)?.write()
    }

    pub fn undo(&self) -> Result<(), String> {
        for (root, path) in &self.files {
            let file = note_path(root, path)?;
            writable(Some(root), &file).map_err(|e| e.note_words(path))?;
        }
        self.act.undo()
    }
}

/// The manifest of a package that cannot be read, and its words as the page shows them.
#[derive(Clone)]
pub struct ManifestRepair {
    pub module: Module,
    pub path: String,
    /// `None` when the file is gone.
    pub seen: Option<String>,
    pub problem: String,
}

pub(crate) fn occupied_manifest(folder: &content::Folder, path: &str) -> Option<String> {
    let occupied = folder.is_plain_note(path)
        || folder
            .note(path)
            .is_some_and(|entry| entry.kind != "package");
    occupied
        .then(|| format!("{path} holds another note. Move it before writing the manifest again."))
}

impl Module {
    pub(crate) fn check_repair(&self, folder: &content::Folder, path: &str) -> Result<(), String> {
        self.check_manifest_path(folder, path, None)
    }

    pub(crate) fn check_manifest_path(
        &self,
        folder: &content::Folder,
        path: &str,
        original: Option<&Entry>,
    ) -> Result<(), String> {
        if let Some(why) = self.replacement(folder) {
            return Err(why);
        }
        if let Some(why) = occupied_manifest(folder, path) {
            return Err(why);
        }
        if manifest_path_or(folder, self, original) != path {
            let reload = crate::design::RELOAD;
            return Err(format!(
                "The package files changed. {reload}, then write the manifest."
            ));
        }
        Ok(())
    }
}

impl ManifestRepair {
    /// A note's properties, and the words below them.
    fn parts(text: &str) -> (String, String) {
        let text = splat_content::normalise_line_endings(text.trim_start_matches('\u{feff}'));
        let front = splat_content::properties_yaml(&text).unwrap_or_default();
        let body = splat_content::split_note(&text).map_or(&*text, |(_, body)| body);
        (front.to_owned(), body.to_owned())
    }

    pub fn label(&self) -> String {
        match self.seen {
            Some(_) => format!("Replace with a basic {}", self.path),
            None => "Write the manifest again".to_owned(),
        }
    }

    /// What the replacement does to the words that are there.
    pub fn help(&self) -> Option<String> {
        const WRITTEN: [&str; 5] = ["schema", "id", "kind", "name", "namespace"];
        let (front, _) = Self::parts(self.seen.as_ref()?);
        let own = |line: &&str| {
            line.contains(char::is_alphanumeric) && !line.starts_with([' ', '\t', '-', ']', '}'])
        };
        let names = front.lines().filter(own);
        let names = names.map(|line| line.split(':').next().unwrap_or(line).trim());
        let lost = names.filter(|name| {
            let field = name.strip_prefix("splat_");
            field.is_none_or(|field| !WRITTEN.contains(&field))
        });
        let lost: Vec<_> = lost.map(|name| format!("“{name}”")).collect();
        let lost = match lost.is_empty() {
            true => String::new(),
            false => format!(" It removes {}.", splat_campaign::and_list(&lost)),
        };
        Some(format!(
            "This writes the package’s name and ID in the properties of {}.{lost} The text below the properties stays.",
            self.path
        ))
    }

    fn namespace(module: &Module, entries: &[Entry]) -> String {
        let mut keys = entries.iter().filter_map(|entry| entry.key.as_deref());
        let namespace = keys.find_map(|key| Some(key.split_once(':')?.0.to_owned()));
        namespace.unwrap_or_else(|| format!("recovery_{}", module.id.simple()))
    }

    /// Write new properties over the words that the page showed.
    pub fn write(&self) -> Result<ManifestWrite, String> {
        let Self { module, path, .. } = self;
        let folder = content::read_folder(&module.path)?;
        module.check_repair(&folder, path)?;
        let seen = self.seen.as_deref();
        let text = seen.unwrap_or_default();
        let namespace = Self::namespace(module, &folder.entries);
        let mut after = patch_fields(
            &note_text(&module.name, "package", Some(&namespace)),
            &[("splat_id", Some(module.id.to_string().into()))],
        )?;
        let (_, body) = Self::parts(text);
        if !body.trim().is_empty() {
            after = format!("---\n{}---\n{body}", Self::parts(&after).0);
        }
        content::check_package_note(&module.path, path)?;
        ManifestWrite::save(&module.path, path, seen, &after)
    }
}

/// A manifest that Splat wrote again.
pub struct ManifestWrite {
    pub root: PathBuf,
    pub path: String,
    write: Wrote,
}

impl ManifestWrite {
    pub fn restore_campaign(campaign: &Campaign, path: &str, text: &str) -> Result<Self, String> {
        let folder = campaign.read_folder()?;
        folder.other_campaigns.check_destination(path)?;
        if campaign_manifest_in(&folder, None)?.is_some() {
            let reload = crate::design::RELOAD;
            return Err(format!("The campaign already has a Campaign.md. {reload}."));
        }
        if folder.is_plain_note(path) || folder.note(path).is_some() {
            return Err(occupied_campaign_path(path));
        }
        Self::save(&campaign.path, path, None, text)
    }

    fn save(root: &Path, path: &str, before: Option<&str>, after: &str) -> Result<Self, String> {
        #[allow(
            clippy::disallowed_methods,
            reason = "repair a campaign or package manifest"
        )]
        let (_, write) = save_entry(root, path, before, after)?;
        Ok(Self {
            root: root.into(),
            path: path.into(),
            write,
        })
    }

    pub fn message(&self) -> String {
        format!(
            "{} was written again. It now has the package’s name and ID in the current format.{}",
            self.path,
            if self.write.replaced().is_some() {
                " Undo puts your old text back."
            } else {
                ""
            }
        )
    }

    pub fn undo(&self) -> Result<(), String> {
        note_path(&self.root, &self.path)?;
        self.write.act().undo()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn use_in_campaign(
    campaign: &Campaign,
    package: Uuid,
    package_name: &str,
    entry: Option<Uuid>,
) -> Result<(), String> {
    let document = CampaignDocument::load(campaign)?;
    let take = entry.map_or(Take::All, Take::Also);
    document.take(
        (Some(package), package_name),
        take,
        &Default::default(),
        &Default::default(),
    )?;
    Ok(())
}

/// The open campaign and its folder at the time of an act.
pub type OpenAt = Option<(Uuid, PathBuf)>;

impl Campaigns {
    pub fn choice_campaign(&self, owner: Uuid) -> Result<Campaign, String> {
        let campaign = self
            .active_campaign()
            .filter(|active| active.id == owner)
            .ok_or("The active campaign changed. Review the package choice again.")?;
        Ok(campaign)
    }

    pub fn open_at(&self) -> OpenAt {
        self.active_campaign().map(|open| (open.id, open.path))
    }

    pub fn still_open(&self, then: &OpenAt) -> Result<(), String> {
        let same = self.open_at() == *then;
        let why = || "Another campaign is open, or its folder changed. Nothing was changed.".into();
        same.then_some(()).ok_or_else(why)
    }

    /// A choice carries the file the DM saw, even if the page has not reloaded yet.
    pub fn choose_in_campaign(
        &self,
        owner: Uuid,
        package: Uuid,
        entry: Option<&PackageEntry>,
    ) -> Result<ChoiceWrite, String> {
        let campaign = self.choice_campaign(owner)?;
        let module = self
            .registered_module(package)
            .ok_or("This package is no longer in Splat.")?;
        if let Some(entry) = entry {
            let (document, catalogue) = entry.checked(&campaign, self.modules(), package)?;
            let mut write = document.take(
                (Some(package), &module.name),
                Take::Also(entry.id),
                catalogue.links(),
                &catalogue.package_names(),
            )?;
            write.row[1]
                .links
                .push((EntryRef::id(entry.id), entry.clone()));
            return Ok(write);
        }
        let document = CampaignDocument::load(&campaign)?;
        let folder = content::read_folder(&module.path)?;
        let entries = content::formats::Readable::new(&folder.entries);
        let names = self.package_names();
        // Keep just the individual links displaced by this task. Other
        // packages and dependencies are not choices this Undo can restore.
        let mut displaced = Vec::new();
        for task in document.choices(&names) {
            if task.package.id == Some(package)
                && let Selection::Selected { entries: links } = task.selection
            {
                for link in links {
                    let id = match link.target() {
                        (Some(id), _, _) => Some(id),
                        (_, Some(key), _) => entries.identity(key),
                        _ => link
                            .link
                            .as_deref()
                            .and_then(|raw| entries.resolve(raw, |_| true).ok()),
                    };
                    if let Some(entry) = id.and_then(|id| entries.entry(id)) {
                        displaced.push((link, PackageEntry::of(entry)));
                    }
                }
            }
        }
        let mut write =
            document.take((Some(package), &module.name), Take::All, &entries, &names)?;
        write.row[0].links = displaced;
        Ok(write)
    }

    /// The names of the packages for one act, from the package files as they are now.
    pub fn package_names(&self) -> PackageNames {
        PackageNames::read(registered(self.modules()))
    }
}

#[derive(Clone, Copy, Debug)]
enum ManifestCheck {
    EntryOwner,
    SingleManifest,
}

/// The identity of a single choice. Changes to the entry’s body do not move it.
#[derive(Clone, Debug)]
pub struct PackageEntry {
    pub id: Uuid,
    manifest: ManifestCheck,
    kind: String,
    path: String,
}

impl PackageEntry {
    pub fn of(entry: &Entry) -> Self {
        Self {
            id: entry.id,
            manifest: ManifestCheck::EntryOwner,
            kind: entry.kind.clone(),
            path: entry.path.clone(),
        }
    }

    /// The finder requires one matching manifest on Choose, Undo and Redo.
    pub fn requiring_manifest(mut self) -> Self {
        self.manifest = ManifestCheck::SingleManifest;
        self
    }

    pub fn checked(
        &self,
        campaign: &Campaign,
        modules: &[Module],
        package: Uuid,
    ) -> Result<(CampaignDocument, Arc<Catalogue>), String> {
        let (document, catalogue) = self.read_owner(campaign, modules, package)?;
        self.check_in(&catalogue, package)?;
        Ok((document, catalogue))
    }

    fn read_owner(
        &self,
        campaign: &Campaign,
        modules: &[Module],
        package: Uuid,
    ) -> Result<(CampaignDocument, Arc<Catalogue>), String> {
        let module = modules
            .iter()
            .find(|module| module.id == package)
            .ok_or("This package is no longer in Splat.")?;
        match self.manifest {
            ManifestCheck::EntryOwner => module.check_entry_owner()?,
            ManifestCheck::SingleManifest => module.check_identity()?,
        }
        Catalogue::load_with_document(modules, campaign)
    }

    /// Check all entries of one choice against the same fresh catalogue.
    pub fn check_in(&self, catalogue: &Catalogue, package: Uuid) -> Result<(), String> {
        if !catalogue
            .unique_entry(&Reference::Id(self.id))
            .is_some_and(|found| {
                !found.private
                    && found.owner == package
                    && found.entry.path == self.path
                    && found.entry.kind == self.kind
            })
        {
            return Err(format!(
                "Check {} in Library. The entry changed or another file has its ID.",
                self.path
            ));
        }
        Ok(())
    }
}

pub fn builtin_manifest() -> Entry {
    static BUILTIN: OnceLock<Entry> = OnceLock::new();
    BUILTIN
        .get_or_init(|| {
            let bytes = content::builtin::source_file("Package.md").expect("bundled manifest");
            let text = std::str::from_utf8(bytes).expect("UTF-8 manifest");
            Entry::parse("Package.md", text).expect("valid manifest")
        })
        .clone()
}

fn registered<'a>(modules: impl IntoIterator<Item = &'a Module>) -> Vec<Registered> {
    let modules = modules.into_iter().cloned();
    let registered = modules.map(|Module { id, name, path }| Registered { id, name, path });
    registered.collect()
}

/// Where the definitions of an import go. A fault of the campaign’s own file stops the import.
pub fn destinations(
    root: &Path,
    campaign: Uuid,
    modules: &[Module],
) -> Result<campaign_package::Destinations, String> {
    // Discovery can find a single campaign with another ID. Keep the open campaign's ID.
    let found = campaign_manifest(root, Some(campaign))?;
    let Some(entry) = found.filter(|entry| entry.id == campaign) else {
        let to = campaign_package::Destinations::new(campaign, Vec::new());
        return Ok(to.hold_returns(
            Some("Splat cannot find a Campaign.md with this campaign’s ID. Check the file or restore it.".into()),
            BTreeMap::new(),
        ));
    };
    let document = CampaignDocument::load(&campaign_metadata(&entry, root)?)?;
    let whole = |choice: &PackageSelection| {
        choice.selection == Selection::All && choice.package.id.is_some()
    };
    let load = std::cell::LazyCell::new(|| Catalogue::load(modules, None).ok());
    let faults = content::list_formats::package_faults(&document.text, &document.path, |name| {
        load.as_deref()
            .is_some_and(|all| all.packages().is_package(name))
    });
    let catalogue = (!faults.names.is_empty() || !document.selections.iter().all(whole))
        .then(|| load.as_deref())
        .flatten();
    let empty = content::formats::Readable::default();
    let names = catalogue.map_or(&empty, Catalogue::packages);
    let (selections, missing) = resolve_packages(&document.selections, names);
    let mut answers = faults.ids;
    // CampaignDocument rejects duplicate task IDs and duplicate name-only labels.
    let mut uncertain = |id: Uuid, name: &str, why: String| {
        let line = faults
            .only_lines
            .get(&id.to_string())
            .or_else(|| faults.only_lines.get(name));
        let file = &document.path;
        let at = line.map_or_else(|| file.clone(), |line| format!("{file}, line {line}"));
        answers
            .entry(id)
            .or_default()
            .get_or_insert_with(|| format!("{at}. {why}"));
    };
    let enabled: Option<Vec<Reference>> = catalogue.map(|catalogue| {
        let closure = catalogue.closure(&selections, document.campaign.id);
        for (id, (name, entry)) in closure.unresolved {
            uncertain(
                id,
                &name,
                format!("Check “{entry}” under Only for “{name}”."),
            );
        }
        closure
            .direct
            .iter()
            .chain(closure.required.keys())
            .map(|id| Reference::Id(*id))
            .collect()
    });
    let here = |id: Uuid| modules.iter().find(|m| m.id == id);
    let away = selections.iter().filter_map(|chosen| chosen.package.id);
    let away: Vec<_> = away.filter(|id| here(*id).is_none()).collect();
    let packages = selections
        .iter()
        .filter_map(|selection| {
            let module = here(selection.package.id?)?;
            let only = match &selection.selection {
                Selection::All => None,
                Selection::Selected { entries } => Some(enabled.clone().unwrap_or_else(|| {
                    if !entries.is_empty() {
                        uncertain(
                            module.id,
                            selection.display_name(),
                            "Splat could not check the entries under Only. Reload the packages."
                                .into(),
                        );
                    }
                    entries
                        .iter()
                        .filter_map(|entry| entry.reference().ok())
                        .collect()
                })),
            };
            Some(campaign_package::EnabledPackage {
                id: module.id,
                name: module.name.clone(),
                path: module.path.clone(),
                only,
            })
        })
        .collect();
    let to = campaign_package::Destinations::new(campaign, packages).and_away(away);
    let named: Vec<_> = document
        .selections
        .iter()
        .filter_map(|choice| choice.package.words().2)
        .collect();
    let why = if named.is_empty() {
        None
    } else if missing.is_empty() {
        let names = named.join("”, “");
        Some(format!(
            "Restore this definition’s package or add package IDs in Campaign.md for “{names}”."
        ))
    } else {
        let missing = missing.join("”, “");
        Some(format!(
            "Splat cannot match “{missing}” in Campaign.md to one package. Check the name or add the package."
        ))
    };
    // An ID takes precedence even if unticked. Only a real manifest can rule out
    // an alias, even if another package has that name too.
    for id in document.selections.iter().flat_map(|choice| &choice.not) {
        answers.entry(*id).or_default();
    }
    let readable = |id: &Uuid| catalogue.is_some_and(|all| all.files.contains_key(id));
    for id in modules.iter().map(|module| module.id).filter(readable) {
        answers.entry(id).or_insert_with(|| {
            let matches = |name: &str| names.can_mean(name, id);
            for (name, why) in &faults.names {
                if name.as_deref().is_none_or(matches) {
                    return Some(why.clone());
                }
            }
            why.as_ref()
                .filter(|_| missing.iter().any(|name| matches(name)))
                .cloned()
        });
    }
    let other = faults.names.first().map(|(_, why)| why.clone()).or(why);
    Ok(to.hold_returns(other, answers))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}
impl PartialEq for EntryRef {
    fn eq(&self, other: &Self) -> bool {
        self.words() == other.words()
    }
}
impl Eq for EntryRef {}
impl EntryRef {
    /// A link counts only where neither an ID nor a key names the entry. Two links to a lost note
    /// with other labels can be two creatures.
    fn words(&self) -> (Option<Uuid>, Option<&str>, Option<&str>) {
        let named = self.id.is_some() || self.key.is_some();
        let link = self.link.as_deref().filter(|_| !named);
        (self.id, self.key.as_deref(), link)
    }

    /// The entry that these words name. The label of a link is no part of it.
    pub fn target(&self) -> (Option<Uuid>, Option<&str>, Option<&str>) {
        let (id, key, link) = self.words();
        (id, key, link.map(content::formats::Readable::bare))
    }

    pub fn id(id: Uuid) -> Self {
        Self {
            id: Some(id),
            key: None,
            link: None,
        }
    }

    /// Replace the address and its backup together. A package key can become
    /// an ID, so keep the words of a Markdown link as the wiki link's label.
    fn redirected(id: Uuid, raw: Option<&str>) -> Self {
        let mut result = Self::id(id);
        result.link = raw.map(|raw| {
            if let Some(link) = content::links::Inside::whole(raw) {
                let heading = link.target.find('#').map_or("", |at| &link.target[at..]);
                let label = link.label.unwrap_or(link.target);
                format!("[[{id}{heading}|{label}]]")
            } else {
                let label = content::list_formats::package_label(raw).unwrap_or(raw);
                format!("[[{id}|{label}]]")
            }
        });
        result
    }

    fn value(&self) -> Value {
        serde_yaml_ng::to_value(self).expect("entry reference")
    }

    pub fn reference(&self) -> Result<Reference, String> {
        match (&self.id, &self.key) {
            (Some(id), None) if !id.is_nil() => Ok(Reference::Id(*id)),
            (None, Some(key)) if content::resource_key(key) => Ok(Reference::Key(key.clone())),
            _ => Err("A content reference needs exactly one valid UUID or key.".into()),
        }
    }
    pub fn label(&self) -> String {
        self.id
            .map(|id| id.to_string())
            .or(self.key.clone())
            .or(self.link.clone())
            .unwrap_or_default()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    All,
    Selected { entries: Vec<EntryRef> },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub package: EntryRef,
    pub selection: Selection,
    /// The packages that have a task with their ID. A name beside it does not mean one of them.
    #[serde(default)]
    pub not: Vec<Uuid>,
}

impl PackageSelection {
    pub fn all(name: Option<String>, id: Uuid) -> Self {
        Self {
            name,
            package: EntryRef::id(id),
            selection: Selection::All,
            not: Vec::new(),
        }
    }

    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("A package that is no longer on this computer")
    }
}

#[derive(Clone)]
pub struct ModuleIndex {
    pub id: Uuid,
    pub name: String,
    pub entries: Vec<Uuid>,
    pub private: bool,
}
#[derive(Clone)]
pub struct IndexedEntry {
    pub entry: Entry,
    pub owner: Uuid,
    pub private: bool,
}

type FolderRead = Result<Arc<content::Folder>, String>;

/// Readers keep the exact inputs to a catalogue, even when another
/// campaign displaces it from the cache or two readers build it at once.
#[derive(Default, PartialEq)]
pub struct CatalogueKey {
    modules: Vec<Module>,
    campaign: Option<Campaign>,
    folders: Vec<Result<u64, String>>,
}

impl CatalogueKey {
    fn same_packages_and_campaign(&self, other: &Self) -> bool {
        self.campaign == other.campaign
            && self.modules == other.modules
            && self.folders[..self.modules.len()] == other.folders[..other.modules.len()]
    }

    fn from_folders(
        modules: &[Module],
        campaign: Option<&Campaign>,
        folders: &[FolderRead],
    ) -> Arc<Self> {
        let read = folders.iter().map(|folder| match folder {
            Ok(folder) => Ok(folder.generation()),
            Err(error) => Err(error.clone()),
        });
        Arc::new(Self {
            modules: modules.to_vec(),
            campaign: campaign.cloned(),
            folders: read.collect(),
        })
    }
}

/// A complete read can also answer a later check of just a few World files.
pub struct CatalogueSource {
    key: Arc<CatalogueKey>,
    campaign: Option<Arc<content::Folder>>,
    /// The latest text of each World row replaced since this complete read.
    world: HashMap<String, content::SharedText>,
}

impl CatalogueSource {
    pub(crate) fn follow_world(&mut self, path: &str, text: &content::SharedText) {
        self.world.insert(path.to_owned(), text.clone());
    }

    /// A full read must confirm the latest rows, including a file that has gone
    /// back to its old text, and see no other change to the folders.
    pub fn confirmed_by(&self, full: &Self) -> bool {
        if !full.world.is_empty() {
            return false;
        }
        if self.world.is_empty() {
            return self.key == full.key;
        }
        let (Some(before), Some(now)) = (&self.campaign, &full.campaign) else {
            return false;
        };
        self.key.same_packages_and_campaign(&full.key) && now.confirms_edits(before, &self.world)
    }

    pub(crate) fn packages(modules: &[Module], folders: &[FolderRead]) -> Self {
        Self {
            key: CatalogueKey::from_folders(modules, None, folders),
            campaign: None,
            world: HashMap::new(),
        }
    }
}

/// Lookup either read all folders or followed just these typed campaign notes.
#[derive(Clone)]
pub enum CatalogueChange {
    All(Arc<CatalogueKey>),
    World {
        from: Arc<CatalogueKey>,
        files: Arc<[(String, Option<u64>)]>,
    },
}

impl CatalogueChange {
    fn matches(&self, source: Option<&CatalogueSource>) -> bool {
        // After an in-place replacement, the old key cannot confirm a notice.
        let Some(CatalogueSource { key, campaign, .. }) = source.filter(|s| s.world.is_empty())
        else {
            return false;
        };
        match self {
            Self::All(required) => key == required,
            Self::World { from, files } => {
                let Some(folder) = campaign else { return false };
                key.same_packages_and_campaign(from)
                    && key.folders.iter().all(Result::is_ok)
                    && folder.errors.is_empty()
                    && files.iter().all(|(path, text)| {
                        !folder.other_campaigns.contains(path)
                            && !folder.is_plain_note(path)
                            && folder.text(path).map(crate::lookup::text_hash) == *text
                    })
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct Catalogue {
    built: crate::design::memo::Revised<()>,
    sources: Arc<CatalogueKey>,
    pub modules: Vec<ModuleIndex>,
    package_labels: HashMap<Uuid, String>,
    /// A namesake matters even when only one of the two rosters needs a package.
    roster_labels: HashMap<Uuid, String>,
    registered: Vec<Registered>,
    packages: content::formats::Readable,
    pub entries: BTreeMap<Uuid, IndexedEntry>,
    keys: BTreeMap<String, Uuid>,
    duplicate_keys: BTreeSet<String>,
    pub errors: Vec<String>,
    /// The files of an error, in the order that the message names them.
    pub error_files: BTreeMap<String, Vec<PathBuf>>,
    pub manifest_problems: BTreeMap<Uuid, ManifestRepair>,
    pub unreadable: BTreeMap<Uuid, UnreadableNote>,
    /// Every claimant, even when one registered package remains usable.
    claimed: BTreeMap<Uuid, Vec<IndexedEntry>>,
    pub(crate) repair_users: Arc<HashMap<Uuid, crate::library::RepairUsers>>,
    files: BTreeMap<Uuid, (PathBuf, Arc<str>)>,
    /// Each namespace names its manifest. The built-in package has no local file.
    namespaces: BTreeMap<String, Option<PathBuf>>,
    broken: Vec<Entry>,
    pub campaign_files: Option<Arc<content::Folder>>,
    links: content::formats::Readable,
    /// The entries that state a rule, by its implementation.
    pub rules: BTreeMap<String, Vec<Uuid>>,
}

#[derive(Clone)]
pub struct UnreadableNote {
    pub path: PathBuf,
    pub word: String,
    key: Option<String>,
    /// One for an unreadable file, otherwise the number of claims on this ID.
    pub copies: usize,
}

fn duplicate_warning(copies: usize, names: &str) -> String {
    match copies {
        2 => format!("These two files claim to be the same entry: {names}."),
        _ => format!("{copies} files share this ID, including {names}."),
    }
}

/// The copy among the files with one id: a copied file has the longer name.
pub fn duplicate_repair_path(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths
        .into_iter()
        .max_by_key(|path| (path.as_os_str().len(), path.clone()))
}
fn needed_by(names: &BTreeSet<String>) -> String {
    let shown: Vec<_> = names.iter().take(3).map(String::as_str).collect();
    match names.len().saturating_sub(shown.len()) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}
/// An entry that notes need and no source has.
#[derive(Default)]
pub struct MissingDependency {
    pub reference: String,
    pub target: Option<Reference>,
    pub owners: BTreeSet<Uuid>,
    pub message: String,
    names: BTreeSet<String>,
}

/// The name that a note gives beside its reference to an entry.
fn name_beside(value: &Value, target: &str) -> Option<String> {
    if let Some(values) = value.as_sequence() {
        return values.iter().find_map(|value| name_beside(value, target));
    }
    value.as_mapping()?.values().find_map(|inner| {
        if inner["id"] != target && inner["key"] != target {
            return name_beside(inner, target);
        }
        let link = inner["link"].as_str().and_then(|link| {
            let shown = content::links::shown(link).unwrap_or(link);
            shown.split('#').next()
        });
        let link =
            link.filter(|name| Uuid::parse_str(name).is_err() && !content::resource_key(name));
        let name = link.or(value["overrides"]["name"].as_str())?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// What each page says about a file whose properties are no YAML.
pub fn unread_properties(line: Option<usize>) -> String {
    let line = in_line(line);
    format!("The properties at the top of this note cannot be read{line}.")
}

fn in_line(line: Option<usize>) -> String {
    line.map_or_else(String::new, |line| format!(" (line {line})"))
}

/// Give the entries that `splat_requires` names their ids. The answer has the faults.
fn resolve_requires(entry: &mut Entry, links: &content::formats::Readable) -> Vec<String> {
    let mut faults = Vec::new();
    let values = entry
        .fields
        .get("splat_requires")
        .and_then(Value::as_sequence);
    if !values.is_some_and(|values| values.iter().any(Value::is_string)) {
        return faults;
    }
    let values = entry.fields.get_mut("splat_requires");
    let values = values.and_then(Value::as_sequence_mut);
    for value in values.into_iter().flatten() {
        let Some(raw) = value.as_str() else { continue };
        match links.resolve(raw, |_| true) {
            Ok(id) => *value = EntryRef::id(id).value(),
            Err(fault) => faults.push(fault),
        }
    }
    faults
}

/// Flag the lines of the campaign's package list that name no package.
fn flag_packages(entry: &mut Entry, names: &content::formats::Readable, source: &str) {
    use content::list_formats::{PackageLine, package_line, package_section_lines, task_parts};
    for line in package_section_lines(source) {
        if let PackageLine::Item(item) = package_line(&line.value)
            && let Ok(task) = task_parts(item)
            && task.id.is_empty()
            && names.package(task.name).is_none()
        {
            let words = "Package name not found or ambiguous".into();
            entry
                .flags
                .push(content::layout::Flag::new(line.line, words));
        }
    }
}

/// Give each task without an ID its package. Skip a name if it has no unique match or
/// would override a task with an ID.
fn with_packages(
    selections: &[PackageSelection],
    packages: &content::formats::Readable,
) -> Vec<PackageSelection> {
    resolve_packages(selections, packages).0
}

/// The import review also needs to know which names Splat could not match.
fn resolve_packages<'a>(
    selections: &'a [PackageSelection],
    packages: &content::formats::Readable,
) -> (Vec<PackageSelection>, Vec<&'a str>) {
    let mut missing = Vec::new();
    let named = selections.iter().filter_map(|task| {
        let mut selection = task.clone();
        if task.package.id.is_none() && task.package.key.is_none() {
            let name = task.package.link.as_deref()?;
            let Some(id) = packages.package(name) else {
                missing.push(name);
                return None;
            };
            if std::mem::take(&mut selection.not).contains(&id) {
                return None;
            }
            selection.package = EntryRef::id(id);
        }
        Some(selection)
    });
    (named.collect(), missing)
}

impl CampaignDocument {
    /// As `Catalogue::choices`, for an act that reads only the package files.
    pub fn choices(&self, names: &PackageNames) -> Vec<PackageSelection> {
        with_packages(&self.selections, &names.known)
    }
}

/// A reader can already be working on the catalogue that Lookup just published.
/// Check that particular reply before asking for another walk of the folders.
pub struct CatalogueRead<T, E = String> {
    pub answer: mpsc::Receiver<Result<T, E>>,
    required: Option<CatalogueChange>,
}

impl<T, E> CatalogueRead<T, E> {
    pub fn new(answer: mpsc::Receiver<Result<T, E>>) -> Self {
        Self {
            answer,
            required: None,
        }
    }

    pub fn needed(
        read: Option<&mut Self>,
        held: Option<&CatalogueSource>,
        change: &CatalogueChange,
    ) -> bool {
        let Some(read) = read else {
            return !change.matches(held);
        };
        // Only a full read can replace the evidence of an earlier change.
        if read.required.is_some() && matches!(change, CatalogueChange::World { .. }) {
            return true;
        }
        read.required = Some(change.clone());
        false
    }

    pub fn stale(&self, got: Option<&CatalogueSource>) -> bool {
        self.required
            .as_ref()
            .is_some_and(|change| !change.matches(got))
    }
}

/// One fresh disk check, before deciding whether to build a full catalogue.
pub struct CampaignRead<'a> {
    modules: &'a [Module],
    campaign: &'a Campaign,
    document: CampaignDocument,
    own: Arc<content::Folder>,
    packages: Vec<FolderRead>,
}

impl<'a> CampaignRead<'a> {
    pub fn new(modules: &'a [Module], campaign: &'a Campaign) -> Result<Self, CampaignReadError> {
        let own = campaign.read_folder()?;
        let document = CampaignDocument::read_in(campaign, &own)?;
        let packages = modules
            .iter()
            .map(|m| content::read_folder(&m.path))
            .collect();
        Ok(Self {
            modules,
            campaign,
            document,
            own,
            packages,
        })
    }

    /// Only the Encounter roster can ignore changes to a plain World note’s body.
    /// Other readers need the exact generation, including the note’s new links.
    pub fn same_for_roster(
        &self,
        held: &Catalogue,
        campaign_text: &str,
        mut accept: impl FnMut(&Entry, &Entry, Arc<str>) -> bool,
    ) -> bool {
        let sources = &held.sources;
        let Some(old) = &held.campaign_files else {
            return false;
        };
        let Some((Ok(own), packages)) = sources.folders.split_last() else {
            return false;
        };
        if self.document.text != campaign_text
            || sources.campaign.as_ref() != Some(self.campaign)
            || sources.modules != self.modules
            || !held.errors.is_empty()
            || old.generation() != *own
            || packages.len() != self.packages.len()
            || !self.packages.iter().zip(packages).all(|(read, old)| {
                matches!((read, old), (Ok(folder), Ok(id)) if folder.generation() == *id)
            })
        {
            return false;
        }
        let sessions = std::cell::LazyCell::new(|| crate::session_notes::folder_of(&self.document));
        let plain_world = |path: &str, front: Option<&str>| {
            use crate::world::{self, Role, properties::Properties};
            let root = &self.campaign.path;
            let Ok(folder) = sessions.as_ref() else {
                return false;
            };
            let Some((path, _, Role::World)) =
                world::plain_name(root, folder, &root.join(path), front)
            else {
                return false;
            };
            !campaign_package::in_folder(&path)
                && !held.entries.contains_key(&world::note_id(&path))
                && !matches!(Properties::read(front), Properties::Unread { .. })
        };
        self.own.generation() == *own
            || self.own.same_except(old, plain_world, |before, after| {
                // If catalogue resolution changed the entry, its raw replacement
                // cannot stand in for it.
                held.entries.get(&before.id).is_some_and(|found| {
                    found.private && found.owner == self.campaign.id && found.entry == *before
                }) && self
                    .own
                    .shared_text(&after.path)
                    .is_some_and(|text| accept(before, after, text))
            })
    }

    pub fn build(self) -> Result<(CampaignDocument, Arc<Catalogue>), String> {
        let (file, catalogue) = self.build_for_packages();
        Ok((file, catalogue?))
    }

    /// A package fault cannot undo the successful read of the campaign file.
    pub fn build_for_packages(mut self) -> (CampaignDocument, Result<Arc<Catalogue>, String>) {
        self.packages.push(Ok(self.own));
        let catalogue = Catalogue::from_folders(self.modules, Some(self.campaign), self.packages);
        if let Ok(catalogue) = &catalogue {
            self.document.selections = catalogue.choices(&self.document.selections);
        }
        (self.document, catalogue)
    }
}

impl Catalogue {
    /// The choices of a campaign. Every page asks this, so all of them give a name one meaning.
    pub fn choices(&self, selections: &[PackageSelection]) -> Vec<PackageSelection> {
        with_packages(selections, &self.packages)
    }

    pub fn claimed<'a>(
        &'a self,
        kinds: &'a [&'a str],
    ) -> impl Iterator<Item = &'a IndexedEntry> + 'a {
        self.claimed
            .values()
            .flatten()
            .filter(move |claimed| claimed.private && kinds.contains(&claimed.entry.kind.as_str()))
    }

    pub fn duplicate_world(&self) -> impl Iterator<Item = &IndexedEntry> {
        self.claimed(&["world", "creature"])
    }

    // The campaign package has its own content owner, but its files belong
    // to the campaign folder for both the review and the checked write.
    fn claim_owner<'a>(
        &'a self,
        item: &IndexedEntry,
        campaign: &'a Campaign,
    ) -> (OwnerKey, &'a Path) {
        if item.private {
            (OwnerKey::Campaign(campaign.id), &campaign.path)
        } else if let Some(module) = self.sources.modules.iter().find(|m| m.id == item.owner) {
            (OwnerKey::Package(module.id), &module.path)
        } else {
            (OwnerKey::Builtin, Path::new(""))
        }
    }

    /// Paths for a fresh check of a campaign requirement. Keep the root
    /// visible for a claim in a different folder, even at the same path.
    pub fn disputed_files(&self, id: Uuid) -> Vec<String> {
        let Some(campaign) = &self.sources.campaign else {
            return Vec::new();
        };
        self.claimed
            .get(&id)
            .into_iter()
            .flatten()
            .map(|claim| {
                if claim.private {
                    claim.entry.path.clone()
                } else {
                    self.claim_owner(claim, campaign)
                        .1
                        .join(&claim.entry.path)
                        .display()
                        .to_string()
                }
            })
            .collect()
    }

    pub(crate) fn world_claims(&self, campaign: &Campaign) -> HashMap<Uuid, Arc<[DuplicateCopy]>> {
        self.claimed
            .iter()
            .filter_map(|(&id, claims)| {
                let shown = claims.iter().any(|item| {
                    item.private && matches!(item.entry.kind.as_str(), "world" | "creature")
                });
                shown.then(|| (id, DuplicateCopy::campaign(claims, self, campaign)))
            })
            .collect()
    }

    /// Only a duplicate World note uses its path in place of its shared ID.
    pub fn world_copy(&self, note: &UnreadableNote) -> Option<Uuid> {
        let campaign = self.sources.campaign.as_ref()?;
        let relative = note
            .path
            .strip_prefix(&campaign.path)
            .ok()?
            .to_str()?
            .replace('\\', "/");
        let entry = self.campaign_files.as_ref()?.note(&relative)?;
        (note.copies > 1 && entry.kind == "world").then(|| crate::world::note_id(&relative))
    }

    fn insert_file(
        &mut self,
        entry: Entry,
        owner: Uuid,
        private: bool,
        root: &Path,
        text: Option<Arc<str>>,
    ) -> Result<(), String> {
        let path = note_path(root, &entry.path)?;
        if self.entries.contains_key(&entry.id) || self.claimed.contains_key(&entry.id) {
            let claims = self
                .claimed
                .entry(entry.id)
                .or_insert_with(|| self.entries.get(&entry.id).cloned().into_iter().collect());
            claims.push(IndexedEntry {
                entry: entry.clone(),
                owner,
                private,
            });
            let copies = claims.len();
            // Distinct registered packages keep the first available source.
            // The campaign and its Campaign Package share one writable root.
            let first = self.files.get(&entry.id).map(|(path, _)| path);
            if let Some(first) = first
                && self
                    .entries
                    .get(&entry.id)
                    .is_some_and(|first| !first.private && first.owner != owner)
            {
                let names = format!("{} and {}", first.display(), path.display());
                let words = duplicate_warning(copies, &names);
                self.error_files
                    .insert(words.clone(), vec![first.clone(), path]);
                self.errors.push(words);
                return Ok(());
            }
            let first = first
                .or_else(|| Some(&self.unreadable.get(&entry.id)?.path))
                .cloned();
            let mut files: Vec<_> = first.into_iter().chain([path]).collect();
            files.sort();
            let names = files
                .iter()
                .map(|file| file.strip_prefix(root).unwrap_or(file).to_string_lossy());
            let words = names.collect::<Vec<_>>().join(" and ");
            let path = duplicate_repair_path(files.iter().cloned()).unwrap_or_default();
            if let Some(first) = self.entries.remove(&entry.id)
                && let Some(key) = &first.entry.key
            {
                self.keys.remove(key);
            }
            self.files.remove(&entry.id);
            let word = duplicate_warning(copies, &words);
            self.error_files.insert(word.clone(), files);
            self.errors.push(word.clone());
            self.unreadable.insert(
                entry.id,
                UnreadableNote {
                    path,
                    word,
                    key: entry.key.clone(),
                    copies,
                },
            );
            return Ok(());
        }
        let text = match text {
            Some(text) => text,
            None => fs::read_to_string(&path)
                .map_err(splat_content::file_fault::on_read(&path))?
                .into(),
        };
        self.files.insert(entry.id, (path.clone(), text));
        self.insert(entry, owner, private)
    }

    fn name_errors(&mut self, root: &Path, folder: &content::Folder, owner: &str) {
        for error in &folder.errors {
            let path = note_path(root, &error.path).ok();
            let text = path.as_ref().and_then(|path| {
                let text = folder.text(&error.path).map(str::to_owned);
                text.or_else(|| fs::read_to_string(path).ok())
            });
            let line = text.as_ref();
            let line = line.and_then(|text| repair_problem(&error.path, text).1);
            let why = line.map(|line| unread_properties(Some(line)));
            let why = why.unwrap_or_else(|| error.message.clone());
            let words = format!("{owner}{}: {why}", error.path);
            self.errors.push(words.clone());
            let Some(path) = path else {
                continue;
            };
            self.error_files.insert(words, vec![path.clone()]);
            let Some((id, text)) = text.and_then(|text| Some((note_id(&text)?, text))) else {
                continue;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let note = UnreadableNote {
                key: note_property(&text, "splat_key:"),
                word: format!("{name} cannot be read{}", in_line(line)),
                path,
                copies: 1,
            };
            self.unreadable.insert(id, note);
        }
    }

    fn insert(&mut self, entry: Entry, owner: Uuid, private: bool) -> Result<(), String> {
        if self.entries.contains_key(&entry.id) {
            return Err(format!("Duplicate identity: {}", entry.name));
        }
        if let Some(key) = &entry.key {
            if self.keys.contains_key(key) || self.duplicate_keys.contains(key) {
                let file = |entry: &Entry| match self.files.get(&entry.id) {
                    Some((path, _)) => path.display().to_string(),
                    None => entry.path.clone(),
                };
                let others = self.entries.values().map(|other| &other.entry);
                let others = others.filter(|other| other.key.as_ref() == Some(key));
                let paths: Vec<_> = others.chain([&entry]).map(file).collect();
                self.errors.push(format!(
                    "{} share the key {key}. Choose a new identity in Library.",
                    paths.join(" and ")
                ));
                self.keys.remove(key);
                self.duplicate_keys.insert(key.clone());
            } else {
                self.keys.insert(key.clone(), entry.id);
            }
        }
        self.entries.insert(
            entry.id,
            IndexedEntry {
                entry,
                owner,
                private,
            },
        );
        Ok(())
    }
    pub fn package_label(&self, id: Uuid) -> String {
        self.package_labels
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.package_name(id))
    }

    pub fn package_name(&self, id: Uuid) -> String {
        self.modules
            .iter()
            .find(|module| module.id == id)
            .map_or_else(|| "Package".to_owned(), |module| module.name.clone())
    }
    pub fn resolve(&self, reference: &Reference) -> Result<Uuid, String> {
        self.resolved_entry(reference)
            .map(|(id, _)| id)
            .ok_or_else(|| format!("Unavailable content: {reference}"))
    }
    /// A claim from another owner can leave a usable entry with a disputed ID.
    pub(crate) fn resolves_once(&self, reference: &Reference) -> bool {
        self.unique_entry(reference).is_some()
    }

    fn unique_entry(&self, reference: &Reference) -> Option<&IndexedEntry> {
        let (id, entry) = self.resolved_entry(reference)?;
        (!self.claimed.contains_key(&id)).then_some(entry)
    }
    fn resolved_entry(&self, reference: &Reference) -> Option<(Uuid, &IndexedEntry)> {
        let id = match reference {
            Reference::Id(id) => id,
            Reference::Key(key) => self.keys.get(key)?,
        };
        Some((*id, self.entries.get(id)?))
    }
    pub fn file_path_of(&self, id: Uuid) -> Option<&Path> {
        self.files.get(&id).map(|(path, _)| path.as_path())
    }
    pub fn text_of(&self, id: Uuid) -> Option<String> {
        self.files
            .get(&id)
            .map(|(_, text)| text.to_string())
            .or_else(|| {
                content::definitions::source_file(&self.entries.get(&id)?.entry.path)
                    .map(str::to_owned)
            })
    }

    pub fn resolve_ref(&self, reference: &EntryRef) -> Result<Uuid, String> {
        if reference.id.is_none()
            && reference.key.is_none()
            && let Some(raw) = reference.link.as_deref()
        {
            return self.links.resolve(raw, |_| true);
        }
        self.resolve(&reference.reference()?)
    }

    pub fn unreadable_ref(&self, reference: &EntryRef) -> Option<&UnreadableNote> {
        reference
            .id
            .and_then(|id| self.unreadable.get(&id))
            .or_else(|| {
                let key = reference.key.as_deref()?;
                self.unreadable
                    .values()
                    .find(|note| note.key.as_deref() == Some(key))
            })
    }
    pub fn missing_package_of(&self, reference: &EntryRef) -> Option<String> {
        self.missing_package(&reference.reference().ok()?)
    }
    fn missing_package(&self, reference: &Reference) -> Option<String> {
        let Reference::Key(key) = reference else {
            return None;
        };
        let (namespace, _) = key.split_once(':')?;
        (!self.namespaces.contains_key(namespace)).then(|| namespace.to_owned())
    }
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.built.revision()
    }

    pub fn source_key(&self) -> &Arc<CatalogueKey> {
        &self.sources
    }

    pub fn source(&self) -> CatalogueSource {
        CatalogueSource {
            key: Arc::clone(&self.sources),
            campaign: self.campaign_files.clone(),
            world: HashMap::new(),
        }
    }

    pub fn load(modules: &[Module], campaign: Option<&Campaign>) -> Result<Arc<Self>, String> {
        let folders = modules
            .iter()
            .map(|module| content::read_folder(&module.path))
            .chain(campaign.map(Campaign::read_folder))
            .collect();
        Self::from_folders(modules, campaign, folders)
    }

    /// The campaign's document and its catalogue, from one read of each folder.
    pub fn load_with_document(
        modules: &[Module],
        campaign: &Campaign,
    ) -> Result<(CampaignDocument, Arc<Self>), String> {
        CampaignRead::new(modules, campaign)?.build()
    }

    pub(crate) fn from_folders(
        modules: &[Module],
        campaign: Option<&Campaign>,
        folders: Vec<FolderRead>,
    ) -> Result<Arc<Self>, String> {
        static BUILT: Mutex<Vec<Arc<Catalogue>>> = Mutex::new(Vec::new());
        let sources = CatalogueKey::from_folders(modules, campaign, &folders);
        let built = || BUILT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(catalogue) = built().iter().find(|c| c.sources == sources) {
            return Ok(Arc::clone(catalogue));
        }
        let mut catalogue = Self::build(modules, campaign, &folders)?;
        catalogue.sources = sources;
        let catalogue = Arc::new(catalogue);
        let mut built = built();
        built.retain(|kept| {
            kept.sources.modules != modules || kept.sources.campaign.as_ref() != campaign
        });
        // One that a page holds stays, or its next save reads the whole campaign again.
        let unheld = |catalogue: &Arc<Self>| Arc::strong_count(catalogue) == 1;
        while built.len() >= 2
            && let Some(oldest) = built.iter().position(unheld)
        {
            built.remove(oldest);
        }
        built.push(Arc::clone(&catalogue));
        Ok(catalogue)
    }

    fn with_builtin() -> Result<Self, String> {
        let mut result = Self {
            namespaces: BTreeMap::from([("dnd2024".to_owned(), None)]),
            ..Self::default()
        };
        let builtin = builtin_manifest();
        let builtin_id = builtin.id;
        let entries = content::builtin::catalogue_entries()?;
        let ids = entries.clone().map(|e| e.id).collect();
        for entry in entries {
            result.insert(entry.clone(), builtin_id, false)?;
        }
        result.modules.push(ModuleIndex {
            id: builtin_id,
            name: "D&D 2024 · SRD 5.2.1".into(),
            entries: ids,
            private: false,
        });
        Ok(result)
    }

    fn build(
        modules: &[Module],
        campaign: Option<&Campaign>,
        folders: &[Result<Arc<content::Folder>, String>],
    ) -> Result<Self, String> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(campaign) = campaign {
            content::work::build_catalogue(&campaign.path);
        }
        static BUILTIN: OnceLock<Result<Catalogue, String>> = OnceLock::new();
        let mut result = BUILTIN.get_or_init(Self::with_builtin).clone()?;
        result.built = Default::default();
        let mut disputed = HashSet::new();
        for (module, read) in modules.iter().zip(folders) {
            match read {
                Ok(folder) => result
                    .add_package(module, folder, &mut disputed)
                    .map_err(|why| format!("{}: {why}", module.name))?,
                Err(error) => result.errors.push(format!("{}: {error}", module.name)),
            }
        }
        let names: HashMap<_, _> = result.modules.iter().map(|m| (m.id, &m.name)).collect();
        let labels = crate::campaigns::folder_labels(modules.iter().map(|module| {
            let name = names.get(&module.id).map_or(&module.name, |name| name);
            (name.as_str(), module.path.as_path())
        }));
        result.package_labels = modules.iter().map(|m| m.id).zip(labels).collect();
        if let Some(campaign) = campaign {
            let folder = folders[modules.len()].clone()?;
            result.add_campaign(campaign, &folder)?;
            result.campaign_files = Some(folder);
        }
        let readable = content::formats::Readable::new(result.entries.values().map(|e| &e.entry));
        result.registered = registered(modules);
        let packages = result.entries.values().map(|item| &item.entry);
        // A sync copy leaves the entries available. Only the registered name
        // can identify the package in Campaign.md until one manifest remains.
        let packages = packages
            .filter(|entry| entry.kind == "package" && !disputed.contains(&entry.id))
            .cloned();
        result.packages = known_names(packages.collect(), &result.registered);
        let mut repairs = HashMap::<Uuid, crate::library::RepairUsers>::new();
        for IndexedEntry { entry, .. } in result.entries.values_mut() {
            // The roster opens the saved IDs. Resolving a short link below can
            // instead find a built-in namesake while the saved ID is disputed.
            if !result.claimed.is_empty() && entry.kind == "encounter" {
                for id in crate::library::encounter_targets(entry) {
                    if result.claimed.contains_key(&id) {
                        repairs.entry(id).or_default().add(id, entry);
                    }
                }
            }
            let source = result.files.get(&entry.id);
            let source = source.map_or("", |(_, source)| source.as_ref());
            content::list_formats::resolve(entry, &readable, source);
            if entry.kind == "campaign" {
                flag_packages(entry, &result.packages, source);
            }
            if let Some(name) = entry.fields.rule_implementation() {
                let rules = result.rules.entry(name.trim().to_owned());
                rules.or_default().push(entry.id);
            }
            let faults = resolve_requires(entry, &readable);
            if !faults.is_empty() {
                let mut lines = source.lines();
                let line = lines.position(|line| line.contains("splat_requires:"));
                let flag = |fault| content::layout::Flag::new(line.map_or(1, |at| at + 1), fault);
                entry.flags.extend(faults.into_iter().map(flag));
            }
        }
        result.repair_users = Arc::new(repairs);
        result.links = readable;
        Ok(result)
    }

    /// Add the package's notes. Without a manifest that can be read, a stand-in has its place.
    fn add_package(
        &mut self,
        module: &Module,
        folder: &content::Folder,
        disputed: &mut HashSet<Uuid>,
    ) -> Result<(), String> {
        let mut entries = folder.entries.clone();
        let path = manifest_path_in(folder, module);
        let replaced = module.replacement(folder);
        let own = |entry: &Entry| entry.kind == "package" && entry.id == module.id;
        if !entries.iter().any(own) && module.path.is_dir() {
            let text = folder.text(&path).map(str::to_owned);
            let text = text.or_else(|| fs::read_to_string(module.path.join(&path)).ok());
            let exists = module.path.join(&path).exists();
            let problem = match &replaced {
                Some(why) => why.clone(),
                _ if !exists => DELETED_MANIFEST.to_owned(),
                _ => occupied_manifest(folder, &path).unwrap_or_else(|| {
                    let line = text.as_ref().and_then(|text| repair_problem(&path, text).1);
                    format!("{path} cannot be read{}", in_line(line))
                }),
            };
            let rest = if replaced.is_some() {
                entries.clear();
                ""
            } else if exists {
                ". Entries are still available."
            } else {
                ""
            };
            self.errors
                .push(format!("{}: {problem}{rest}", module.name));
            let repair = ManifestRepair {
                module: module.clone(),
                path: path.clone(),
                seen: exists.then(|| text.unwrap_or_default()),
                problem,
            };
            self.manifest_problems.insert(module.id, repair);
            let namespace = ManifestRepair::namespace(module, &entries);
            let mut manifest = builtin_manifest();
            manifest.path = path.clone();
            manifest.id = module.id;
            manifest.key = None;
            manifest.name = module.name.clone();
            manifest.body = Default::default();
            let fields = &mut manifest.fields;
            fields.insert("splat_namespace".into(), namespace.into());
            entries.retain(|entry| entry.kind != "package");
            entries.push(manifest);
        }
        if replaced.is_none() {
            self.name_errors(&module.path, folder, &format!("{} / ", module.name));
        }
        if let Some(other) = entries.iter().find(|entry| entry.kind == "campaign") {
            self.errors.push(format!(
                "{}: {} is the file of a campaign. Move it out of this package folder.",
                module.name, other.path
            ));
            return Ok(());
        }
        let Some(manifest) = module.manifest_in(&entries) else {
            self.errors
                .push(format!("{}: {path} {OTHER_ID}.", module.name));
            return Ok(());
        };
        let manifest = manifest.clone();
        entries.retain(|entry| {
            if entry.kind != "package" || entry.path == manifest.path {
                return true;
            }
            disputed.insert(module.id);
            self.errors.push(format!(
                "{}: {} is a second package file. Keep {}, and move the other one out of this folder.",
                module.name, entry.path, manifest.path
            ));
            false
        });
        let namespace = manifest
            .fields
            .get("splat_namespace")
            .and_then(Value::as_str);
        let namespace = namespace.ok_or("Missing package namespace")?;
        let file = module.path.join(&manifest.path);
        match self.namespaces.get(namespace) {
            Some(Some(other)) => self.errors.push(format!(
                "{} and {} share the namespace {namespace}. In Library, open Manage packages… and choose Remove from Splat for one package. Its files stay on disk.",
                other.display(), file.display()
            )),
            Some(None) => self.errors.push(format!(
                "{} uses the built-in namespace {namespace}. In Library, open Manage packages… and choose Remove from Splat for this package. Its files stay on disk.",
                file.display()
            )),
            None => {
                self.namespaces.insert(namespace.to_owned(), Some(file));
            }
        }
        self.modules.push(ModuleIndex {
            id: module.id,
            name: manifest.name.clone(),
            entries: entries.iter().map(|entry| entry.id).collect(),
            private: false,
        });
        for entry in entries {
            if entry.kind == "package" && self.manifest_problems.contains_key(&module.id) {
                self.insert(entry, module.id, false)?;
            } else {
                let text = folder.shared_text(&entry.path);
                self.insert_file(entry, module.id, false, &module.path, text)?;
            }
        }
        Ok(())
    }

    fn add_campaign(
        &mut self,
        campaign: &Campaign,
        folder: &content::Folder,
    ) -> Result<(), String> {
        self.broken = folder.broken().cloned().collect();
        self.name_errors(&campaign.path, folder, "");
        let manifest = folder
            .entries
            .iter()
            .find(|e| campaign_package::is_manifest(e));
        let mut package = manifest.map(|entry| ModuleIndex {
            id: entry.id,
            name: entry.name.clone(),
            entries: Vec::new(),
            private: true,
        });
        for path in &folder.other_campaigns.files {
            if folder.other_campaigns.unidentified(path) {
                self.file_problem(campaign, path, check_campaign_id(path));
            } else {
                self.foreign_file(campaign, path, "another campaign");
            }
        }
        for entry in folder.entries.iter().cloned() {
            if entry.kind == "package" && !campaign_package::is_manifest(&entry) {
                self.foreign_file(campaign, &entry.path, "a package");
                continue;
            }
            if entry.kind == "campaign" {
                if entry.id != campaign.id {
                    return Err(format!(
                        "Campaign.md in {} has a different ID from “{}” in Settings. Check that this is the right folder and restore the campaign’s own Campaign.md before trying again.",
                        campaign.path.display(),
                        campaign.name
                    ));
                }
                let namespace = entry.fields.get("splat_namespace").and_then(Value::as_str);
                let namespace = namespace.ok_or("Missing campaign namespace")?;
                if self
                    .namespaces
                    .insert(namespace.into(), Some(campaign.path.join(&entry.path)))
                    .is_some()
                {
                    return Err(format!("Duplicate owner namespace: {namespace}"));
                }
            }
            let mut owner = campaign.id;
            if let Some(package) = &mut package
                && campaign_package::in_folder(&entry.path)
            {
                owner = package.id;
                package.entries.push(entry.id);
            }
            let text = folder.shared_text(&entry.path);
            self.insert_file(entry, owner, true, &campaign.path, text)?;
        }
        self.modules.extend(package);
        let rosters = folder
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind.as_str(), "encounter" | "encounter_group"));
        let peers = rosters.clone().map(|entry| {
            let folder = Path::new(&entry.path).parent().unwrap_or(Path::new(""));
            (entry.name.as_str(), folder)
        });
        let mut counts = HashMap::new();
        for peer in peers.clone() {
            *counts.entry(peer).or_insert(0usize) += 1;
        }
        let labels = crate::campaigns::folder_labels(peers.clone());
        for ((entry, peer), label) in rosters.zip(peers).zip(labels) {
            if counts[&peer] > 1 {
                self.roster_labels
                    .insert(entry.id, format!("{} · {}", entry.name, entry.path));
            } else if label != entry.name {
                self.roster_labels.insert(entry.id, label);
            }
        }
        Ok(())
    }

    fn note_label(&self, entry: &Entry) -> String {
        self.roster_labels
            .get(&entry.id)
            .unwrap_or(&entry.name)
            .clone()
    }

    fn foreign_file(&mut self, campaign: &Campaign, path: &str, what: &str) {
        let beside = Path::new(path).parent() == Some(Path::new(""));
        let beside = beside || campaign_package::in_folder(path);
        let it = if beside { "it" } else { "its folder" };
        let words = format!("{path} is the file of {what}. Move {it} out of this campaign folder.");
        self.file_problem(campaign, path, words);
    }

    fn file_problem(&mut self, campaign: &Campaign, path: &str, words: String) {
        self.error_files
            .insert(words.clone(), vec![campaign.path.join(path)]);
        self.errors.push(words);
    }

    /// The names of the packages for one act. Splat reads the package files again, because a
    /// folder can come or go after the page read it.
    pub fn package_names(&self) -> PackageNames {
        PackageNames::read(self.registered.clone())
    }

    /// What a name in `Campaign.md` can mean, as the page read the packages.
    pub fn packages(&self) -> &content::formats::Readable {
        &self.packages
    }

    pub fn links(&self) -> &content::formats::Readable {
        &self.links
    }
    pub fn selectable(&self, id: Uuid) -> bool {
        self.entries
            .get(&id)
            .is_some_and(|e| !["package", "reference", "campaign"].contains(&e.entry.kind.as_str()))
    }
    pub fn closure(&self, selections: &[PackageSelection], campaign: Uuid) -> Closure {
        #[cfg(any(test, feature = "test-support"))]
        content::work::entry_work(content::work::EntryWork::Closure);
        let mut result = Closure::default();
        for selection in &self.choices(selections) {
            let package = self.resolve_ref(&selection.package).ok();
            let Some(module) = self.modules.iter().find(|m| Some(m.id) == package) else {
                let name = selection.display_name();
                result
                    .errors
                    .push(format!("Selected package unavailable: {name}"));
                continue;
            };
            match &selection.selection {
                Selection::All => {
                    for &id in &module.entries {
                        if self.entries.contains_key(&id) {
                            result.direct.insert(id);
                        } else if let Some(note) = self.unreadable.get(&id)
                            && !result.errors.contains(&note.word)
                        {
                            result.errors.push(note.word.clone());
                        }
                    }
                }
                Selection::Selected { entries } => {
                    for reference in entries {
                        match self.resolve_ref(reference) {
                            Ok(id) if self.entries[&id].owner == module.id => {
                                result.direct.insert(id);
                            }
                            _ => {
                                let label = reference.label();
                                result.errors.push(format!(
                                    "Selected entry unavailable in {}: {label}",
                                    module.name,
                                ));
                                result.unresolved.entry(module.id).or_insert_with(|| {
                                    (selection.display_name().to_owned(), label)
                                });
                            }
                        }
                    }
                }
            }
        }
        let mut queue: VecDeque<_> = result.direct.iter().copied().collect();
        for entry in &self.broken {
            let content::Requirements::Known(references) = content::required_references(entry)
            else {
                continue;
            };
            for (dep, _) in references.iter().filter_map(|r| self.resolved_entry(r)) {
                let reason = format!("{} ({})", entry.name, entry.path);
                result.broken.entry(dep).or_default().insert(reason.clone());
                result.require(dep, None, &mut queue, || reason);
            }
        }
        queue.extend(
            self.entries
                .iter()
                .filter(|(_, e)| e.private && e.owner == campaign)
                .map(|(id, _)| *id),
        );
        let mut visited_private = HashSet::new();
        let mut groups = DiGraphMap::new();
        result.selection_errors = result.errors.len();
        while let Some(id) = queue.pop_front() {
            let entry = &self.entries[&id];
            if entry.private && !visited_private.insert(id) {
                continue;
            }
            let edges = self.edges(id);
            if entry.entry.kind == "rule_group" {
                groups.extend(edges.groups(self).map(|target| (id, target)));
            }
            for dep in edges.targets {
                result.require(dep, Some(id), &mut queue, || entry.entry.name.clone());
            }
            if !edges.faults.is_empty() {
                result.faults.insert(id, edges.faults);
            }
        }
        self.describe_faults(&mut result, selections::cycles(&groups).next().is_some());
        result
    }

    fn edges(&self, id: Uuid) -> Edges {
        let entry = &self.entries[&id];
        let mut edges = Edges::default();
        match content::required_references(&entry.entry) {
            content::Requirements::Unknown(e) => {
                edges
                    .faults
                    .push(LinkFault::Invalid(format!("{}: {e}", entry.entry.name)));
            }
            content::Requirements::Known(refs) => {
                for reference in refs {
                    match self.resolved_entry(&reference) {
                        Some((_, target)) if !entry.private && target.private => {
                            edges.faults.push(LinkFault::Invalid(format!(
                                "{} requires private campaign content: {}",
                                entry.entry.name, target.entry.name
                            )));
                        }
                        Some((dep, _)) => {
                            edges.targets.insert(dep);
                        }
                        None => edges.faults.push(match self.missing_package(&reference) {
                            Some(package) => LinkFault::Package(package, reference),
                            None => LinkFault::Entry(reference),
                        }),
                    }
                }
            }
        }
        edges
    }

    fn describe_faults(&self, result: &mut Closure, cycle: bool) {
        result.errors.truncate(result.selection_errors);
        result.missing_dependencies.clear();
        let mut missing_packages = BTreeSet::new();
        let mut missing_entries = BTreeMap::<String, MissingDependency>::new();
        for (&id, faults) in &result.faults {
            let entry = &self.entries[&id].entry;
            for fault in faults {
                let reference = match fault {
                    LinkFault::Invalid(words) => {
                        result.errors.push(words.clone());
                        continue;
                    }
                    LinkFault::Package(package, _) => {
                        missing_packages.insert(package);
                        continue;
                    }
                    LinkFault::Entry(reference) => reference,
                };
                let issue = missing_entries.entry(reference.to_string()).or_default();
                issue.owners.insert(id);
                issue.target.get_or_insert_with(|| reference.clone());
                let target = reference.to_string();
                let mut fields = entry.fields.values();
                issue
                    .names
                    .extend(fields.find_map(|value| name_beside(value, &target)));
            }
        }
        result.errors.extend(
            missing_packages
                .iter()
                .map(|package| format!("Package not found: {package}")),
        );
        for (reference, mut issue) in missing_entries {
            let owners = issue
                .owners
                .iter()
                .map(|id| self.note_label(&self.entries[id].entry))
                .collect();
            let owners = needed_by(&owners);
            let needs = if issue.owners.len() == 1 {
                "needs"
            } else {
                "need"
            };
            let missing = match issue.names.len() {
                0 => "an entry that cannot be found.".to_owned(),
                1 => format!("{}, which was deleted.", needed_by(&issue.names)),
                _ => format!("{}, which were deleted.", needed_by(&issue.names)),
            };
            issue.message = format!("{owners} {needs} {missing}");
            issue.reference = reference;
            result.errors.push(issue.message.clone());
            result.missing_dependencies.push(issue);
        }
        if cycle {
            result
                .errors
                .push("Rule-group dependency cycle. Repair the group references.".into());
        }
    }
}

#[derive(Clone)]
enum LinkFault {
    Invalid(String),
    Package(String, Reference),
    Entry(Reference),
}

#[derive(Default)]
struct Edges {
    targets: BTreeSet<Uuid>,
    faults: Vec<LinkFault>,
}

impl Edges {
    fn groups<'a>(&'a self, catalogue: &'a Catalogue) -> impl Iterator<Item = Uuid> + 'a {
        self.targets
            .iter()
            .copied()
            .filter(|id| catalogue.entries[id].entry.kind == "rule_group")
    }
}

#[derive(Default)]
pub struct Closure {
    selection_errors: usize,
    /// The first unresolved choice in each package, as named in the campaign.
    unresolved: BTreeMap<Uuid, (String, String)>,
    faults: BTreeMap<Uuid, Vec<LinkFault>>,
    broken: HashMap<Uuid, BTreeSet<String>>,
    pub missing_dependencies: Vec<MissingDependency>,
    pub direct: BTreeSet<Uuid>,
    pub required: BTreeMap<Uuid, BTreeSet<String>>,
    pub users: BTreeMap<Uuid, BTreeSet<Uuid>>,
    pub errors: Vec<String>,
}

impl Closure {
    /// Who needs an entry of a chosen package that Splat cannot find. A whole package has no
    /// list of its entries, so the words blame no package.
    pub fn needs_missing(&self, catalogue: &Catalogue, chosen: &Selection) -> Option<String> {
        let (listed, what) = match chosen {
            Selection::All => (None, "entries that Splat cannot find"),
            Selection::Selected { entries } => {
                let listed = entries.iter().filter_map(|entry| entry.reference().ok());
                (Some(listed.collect::<Vec<_>>()), "its entries")
            }
        };
        let gone = |fault: &LinkFault| match fault {
            LinkFault::Invalid(_) => false,
            LinkFault::Package(_, to) | LinkFault::Entry(to) => {
                listed.as_ref().is_none_or(|listed| listed.contains(to))
            }
        };
        let notes = self
            .faults
            .iter()
            .filter(|(_, faults)| faults.iter().any(gone));
        let names = notes.map(|(id, _)| catalogue.note_label(&catalogue.entries[id].entry));
        let names: BTreeSet<_> = names.collect();
        let need = if names.len() == 1 { "needs" } else { "need" };
        (!names.is_empty()).then(|| format!("{} {need} {what}.", needed_by(&names)))
    }

    fn require(
        &mut self,
        id: Uuid,
        owner: Option<Uuid>,
        queue: &mut VecDeque<Uuid>,
        reason: impl FnOnce() -> String,
    ) {
        self.users.entry(id).or_default().extend(owner);
        if !self.direct.contains(&id) {
            #[cfg(any(test, feature = "test-support"))]
            content::work::entry_work(content::work::EntryWork::User);
            self.required
                .entry(id)
                .or_insert_with(|| {
                    queue.push_back(id);
                    BTreeSet::new()
                })
                .insert(reason());
        }
    }
}

fn check_campaign_id(path: &str) -> String {
    format!("Check splat_id in {path}. Splat cannot identify the campaign.")
}

fn campaign_manifest(root: &Path, expected: Option<Uuid>) -> Result<Option<Entry>, String> {
    campaign_manifest_in(&*content::read_campaign(root, expected)?, expected)
}

fn campaign_manifest_in(
    folder: &content::Folder,
    expected: Option<Uuid>,
) -> Result<Option<Entry>, String> {
    let (entries, errors) = (&folder.entries, &folder.errors);
    if !errors.is_empty() && !entries.iter().any(|e| e.kind == "campaign") {
        let errors = folder_faults(folder).map(|(path, why)| format!("{path}: {why}"));
        return Err(errors.collect::<Vec<_>>().join("\n"));
    }
    let manifests: Vec<_> = entries.iter().filter(|e| e.kind == "campaign").collect();
    if manifests.is_empty()
        && let Some(file) = folder.other_campaigns.unidentified_file()
    {
        return Err(check_campaign_id(file));
    }
    // A campaign can contain another package by mistake. A package outside the
    // campaign's own folder is evidence the chosen parent is not that campaign.
    if expected.is_none() && manifests.len() <= 1 {
        let folder = manifests
            .first()
            .and_then(|entry| Path::new(&entry.path).parent());
        let separate = |entry: &&Entry| {
            entry.kind == "package"
                && !campaign_package::is_manifest(entry)
                && folder.is_none_or(|own| !Path::new(&entry.path).starts_with(own))
        };
        if let Some(package) = entries.iter().find(separate) {
            return Err(format!(
                "This folder has a package: {}. Choose another folder for the campaign.",
                package.path
            ));
        }
    }
    let mut own = manifests.iter().filter(|entry| Some(entry.id) == expected);
    match (&manifests[..], own.next(), own.next()) {
        ([], ..) => Ok(None),
        ([only], ..) => Ok(Some((*only).clone())),
        (_, Some(own), None) => Ok(Some((*own).clone())),
        (all, ..) => Err(more_than_one("campaign", all)),
    }
}

/// Why Splat cannot tell which of these files is the `what` of the folder. No choice of a folder
/// parts two files when the folder of one holds the other.
pub(crate) fn more_than_one(what: &str, found: &[&Entry]) -> String {
    let folder = |at: usize| Path::new(&found[at].path).parent().unwrap_or(Path::new(""));
    let pairs = (0..found.len()).flat_map(|a| (0..found.len()).map(move |b| (a, b)));
    let mut inside = pairs.filter(|&(a, b)| a != b && folder(b).starts_with(folder(a)));
    let copies = |&(a, b): &(usize, usize)| found[a].id == found[b].id;
    if let Some((a, b)) = inside.clone().find(copies) {
        let (one, other) = (&found[a].path, &found[b].path);
        return format!(
            "This folder has two copies of one {what}: {one}, {other}. Keep one file, and move or delete the other."
        );
    }
    let files: Vec<_> = found.iter().map(|entry| entry.path.as_str()).collect();
    let files = files.join(", ");
    let way = match inside.next() {
        Some((a, b)) if folder(a) == folder(b) => {
            format!("Move {} to a folder outside this one.", found[b].path)
        }
        Some((a, b)) => format!(
            "The folder of {} holds the folder {}. Move {} to another place.",
            found[a].path,
            folder(b).display(),
            folder(b).display()
        ),
        None => format!("Choose the folder of one {what}."),
    };
    format!("This folder has more than one {what}: {files}. {way}")
}

/// Whether a note of Splat lies outside the folder of each campaign and package in here. The
/// Campaign Package is a part of its campaign.
fn has_loose_note(folder: &content::Folder) -> bool {
    let holds = |e: &&Entry| match e.kind.as_str() {
        "package" => !campaign_package::is_manifest(e),
        kind => kind == "campaign",
    };
    let holders = folder.entries.iter().filter(holds);
    let holders: Vec<_> = holders
        .filter_map(|e| Path::new(&e.path).parent())
        .collect();
    let session = |front: &str| front.lines().any(|line| line.starts_with("session_id:"));
    // The timeline and the trackers have no Splat fields either.
    let own = |front: &str| session(front) || crate::world::is_own_file(front);
    let own_files = folder.plain_notes().filter_map(|(path, front)| {
        let own = front.is_some_and(|front| own(&front));
        own.then_some(path)
    });
    let unread = folder.errors.iter().map(|error| error.path.as_str());
    let unread = unread.filter(|path| path.ends_with(".md"));
    let notes = folder.entries.iter().map(|entry| entry.path.as_str());
    let mut notes = notes.chain(own_files).chain(unread);
    notes.any(|path| {
        !holders
            .iter()
            .any(|holder| Path::new(path).starts_with(holder))
    })
}

const OLD_NAMES: &str = "splat_old_names";

/// The DM can write one name as a text.
fn old_rows(entry: &Entry) -> Vec<Value> {
    match entry.fields.get(OLD_NAMES) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(rows)) => rows.clone(),
        Some(one) => vec![one.clone()],
    }
}

fn old_name(row: &Value) -> Option<String> {
    match row {
        Value::String(name) => Some(name.clone()),
        Value::Number(name) => Some(name.to_string()),
        _ => None,
    }
}

pub(crate) fn old_names(entry: &Entry) -> Vec<String> {
    old_rows(entry).iter().filter_map(old_name).collect()
}

/// A new name gets a row below the others, which stay as the DM wrote them.
fn with_old_names(text: &str, names: &[String]) -> Result<String, String> {
    use content::formats::{add_rows, patch_model};
    let entry = Entry::parse("Campaign.md", text)?;
    let (had, mut rows) = (old_names(&entry), old_rows(&entry));
    let count = rows.len();
    rows.retain(|row| old_name(row).is_none_or(|name| names.contains(&name)));
    let all_stay = count > 0 && rows.len() == count;
    let new = names.iter().filter(|name| !had.contains(name));
    rows.extend(new.cloned().map(Value::String));
    let (new, value) = (rows.len().saturating_sub(count), Value::Sequence(rows));
    let added = all_stay.then(|| add_rows(&entry, text, new, (OLD_NAMES, &value)));
    let value = Some(value).filter(|value| *value != Value::Sequence(Vec::new()));
    let changed = added.flatten();
    let changed = changed.unwrap_or_else(|| patch_model(text, &[(OLD_NAMES, value)]));
    changed.map_err(|_| "The old names (splat_old_names) in Campaign.md have a comment or a form that Splat cannot keep. Take the comments out and put each name on its own line, then try again. The file is unchanged.".into())
}

pub(crate) fn campaign_metadata(entry: &Entry, root: &Path) -> Result<Campaign, String> {
    let mut campaign = Campaign::local(entry.id, entry.name.clone(), root);
    campaign.old_names = old_names(entry);
    let read = |field: &str| match entry.fields.get(field) {
        Some(value) => {
            serde_yaml_ng::from_value(value.clone()).map_err(|_| format!("Invalid {field}."))
        }
        None => Ok(None),
    };
    campaign.dndbeyond_campaign_id = read(DNDBEYOND_CAMPAIGN_ID)?;
    campaign.dndbeyond_campaign_name = read(DNDBEYOND_CAMPAIGN_NAME)?;
    if let Some(id) = &mut campaign.dndbeyond_campaign_id {
        *id = id
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or("Invalid D&D Beyond campaign ID.")?
            .to_string();
    } else {
        campaign.dndbeyond_campaign_name = None;
    }
    Ok(campaign)
}

#[path = "content_workspace/selections.rs"]
mod selections;
pub use selections::Dependencies;

#[derive(Debug)]
pub struct CampaignDocument {
    pub campaign: Campaign,
    pub path: String,
    pub baseline: Option<String>,
    pub text: String,
    pub selections: Vec<PackageSelection>,
}

pub fn occupied_campaign_path(path: &str) -> String {
    format!("Another note uses {path}. Move or rename that note, then try again.")
}

#[derive(Debug)]
pub enum CampaignReadError {
    Absent,
    /// A plain note or another entry occupies the default path.
    Occupied,
    /// No campaign was found, but other notes prevent a safe restore.
    OtherNotes(String),
    Replaced(String),
    Unreadable(String),
    Repair(content::Diagnostic),
}

impl From<String> for CampaignReadError {
    fn from(why: String) -> Self {
        Self::Unreadable(why)
    }
}

impl From<CampaignReadError> for String {
    fn from(error: CampaignReadError) -> Self {
        error.message().to_owned()
    }
}

impl CampaignReadError {
    const MISSING: &str = "Campaign.md is missing. Use Campaign → Packages to restore the campaign file, or restore it from a backup.";

    pub fn message(&self) -> &str {
        match self {
            Self::Absent => Self::MISSING,
            Self::Occupied => {
                "Campaign.md is missing its campaign settings. Open Campaign → Packages to check where to restore the campaign file."
            }
            Self::Replaced(why) | Self::Unreadable(why) | Self::OtherNotes(why) => why,
            Self::Repair(error) => &error.message,
        }
    }

    pub fn repair(&self) -> Option<&content::Diagnostic> {
        match self {
            Self::Repair(error) => Some(error),
            _ => None,
        }
    }

    pub fn can_restore_at_free_path(&self) -> bool {
        matches!(self, Self::Absent | Self::Occupied)
    }

    pub fn can_choose_folder(&self) -> bool {
        self.can_restore_at_free_path() || matches!(self, Self::OtherNotes(_))
    }
}

#[derive(Default)]
pub struct WholePackages {
    ids: HashSet<Uuid>,
    campaign: Option<Uuid>,
    path: String,
    text: String,
}

pub enum EntryUse {
    Active(Uuid, Option<Box<ChoiceWrite>>),
    Elsewhere,
    ChoiceFailed(Uuid, String),
}

impl WholePackages {
    pub fn contains(&self, package: &Uuid) -> bool {
        self.ids.contains(package)
    }

    pub fn create<T>(
        &self,
        owner: OwnerKey,
        choose: bool,
        campaigns: &Campaigns,
        write: impl FnOnce() -> Result<(Entry, T), String>,
    ) -> Result<((Entry, T), EntryUse), String> {
        let active = campaigns.active_campaign();
        if matches!(owner, OwnerKey::Package(_))
            && self.campaign.is_some()
            && self.campaign != active.as_ref().map(|c| c.id)
        {
            return Err("The active campaign changed. Review the package choice again.".into());
        }
        let availability = match (owner, active) {
            (OwnerKey::Package(package), Some(campaign)) if self.contains(&package) => {
                self.check(&campaign)?;
                EntryUse::Active(campaign.id, None)
            }
            (OwnerKey::Package(package), Some(campaign)) if choose => {
                let entry = write()?;
                let used = match campaigns.choose_in_campaign(
                    campaign.id,
                    package,
                    Some(&PackageEntry::of(&entry.0)),
                ) {
                    Ok(choice) => EntryUse::Active(campaign.id, Some(Box::new(choice))),
                    Err(error) => EntryUse::ChoiceFailed(campaign.id, error),
                };
                return Ok((entry, used));
            }
            (OwnerKey::Campaign(id), Some(active)) if id == active.id => EntryUse::Active(id, None),
            (OwnerKey::Campaign(_) | OwnerKey::Package(_), _) => EntryUse::Elsewhere,
            (OwnerKey::Builtin, _) => return Err("Choose a writable destination.".into()),
        };
        Ok((write()?, availability))
    }

    fn check(&self, campaign: &Campaign) -> Result<(), String> {
        let path = campaign.path.join(&self.path);
        crate::file_batch::holds(&path, Some(self.text.as_bytes())).map_err(|why| {
            let why = why.words(Path::new(&self.path));
            format!("{why} Review the package choice again.")
        })
    }
}

impl CampaignDocument {
    pub fn discover(root: &Path) -> Result<Option<Campaign>, String> {
        let root = root
            .canonicalize()
            .map_err(splat_content::file_fault::on_read(root))?;
        campaign_manifest(&root, None)?
            .map(|entry| campaign_metadata(&entry, &root))
            .transpose()
    }

    /// The campaign in this folder or below it: the one with this ID, else the only one. Its folder
    /// is the one of its file when this folder has no other note of Splat, so nothing is written
    /// above it.
    pub(crate) fn find(
        root: &Path,
        id: Option<Uuid>,
        seen: &mut content::SeenCampaigns,
    ) -> Result<Option<Campaign>, String> {
        let folder = seen.read(root)?;
        if let Some((path, why)) = folder_faults(&folder).find(|(path, _)| path == "Campaign.md") {
            return Err(format!("{path}: {why}"));
        }
        let all = folder.entries.iter().filter(|e| e.kind == "campaign");
        let own: Vec<_> = all.clone().filter(|e| Some(e.id) == id).collect();
        let found = if own.is_empty() { all.collect() } else { own };
        match &found[..] {
            [only] if !has_loose_note(&folder) => {
                let file = note_path(root, &only.path)?;
                let own = file.parent().unwrap_or(root);
                let entry = campaign_manifest(own, Some(only.id))?;
                entry
                    .map(|entry| campaign_metadata(&entry, own))
                    .transpose()
            }
            [] | [_] => campaign_manifest_in(&folder, None)?
                .map(|entry| campaign_metadata(&entry, root))
                .transpose(),
            more => Err(more_than_one("campaign", more)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save_metadata(campaign: &Campaign, previous: Option<&Campaign>) -> Result<(), String> {
        crate::file_batch::apply(&[Self::metadata_change(campaign, previous)?])
    }

    pub(crate) fn metadata_change(
        campaign: &Campaign,
        previous: Option<&Campaign>,
    ) -> Result<crate::file_batch::Change, String> {
        let document = if previous.is_none()
            && campaign_manifest(&campaign.path, Some(campaign.id))?.is_none()
        {
            Self::new(campaign)?
        } else {
            Self::load(campaign)?
        };
        let text = if document.campaign == *campaign {
            document.text
        } else {
            if let Some(previous) = previous
                && !document.campaign.same_metadata(previous)
            {
                let reload = crate::design::RELOAD;
                return Err(format!(
                    "Campaign settings changed on disk. {reload}, then save."
                ));
            }
            Self::with_metadata(&document.text, campaign, Some(&document.campaign))?
        };
        Ok(crate::file_batch::Change::text(
            note_path(&campaign.path, &document.path)?,
            document.baseline.as_deref(),
            Some(&text),
        ))
    }

    /// A rename and a link change own different lines, including lines the DM omitted.
    pub(crate) fn with_metadata(
        text: &str,
        campaign: &Campaign,
        had: Option<&Campaign>,
    ) -> Result<String, String> {
        let optional =
            |value: &Option<String>| Some(value.clone().map_or(Value::Null, Value::String));
        let mut fields = Vec::new();
        if had.is_none_or(|old| old.name != campaign.name) {
            fields.push(("splat_name", Some(campaign.name.clone().into())));
        }
        let linking =
            had.is_none_or(|old| old.dndbeyond_campaign_id != campaign.dndbeyond_campaign_id);
        if linking {
            fields.push((
                DNDBEYOND_CAMPAIGN_ID,
                optional(&campaign.dndbeyond_campaign_id),
            ));
        }
        if linking
            || had
                .is_some_and(|old| old.dndbeyond_campaign_name != campaign.dndbeyond_campaign_name)
        {
            fields.push((
                DNDBEYOND_CAMPAIGN_NAME,
                optional(&campaign.dndbeyond_campaign_name),
            ));
        }
        let text = content::formats::patch_model(text, &fields)?;
        if campaign.old_names == had.map_or(&[][..], |old| old.old_names.as_slice()) {
            return Ok(text);
        }
        with_old_names(&text, &campaign.old_names)
    }

    pub fn new(campaign: &Campaign) -> Result<Self, String> {
        let text = note_text(
            &campaign.name,
            "campaign",
            Some(&format!("campaign_{}", campaign.id.simple())),
        );
        let id = Some(campaign.id.to_string().into());
        let text = content::formats::patch_model(&text, &[("splat_id", id)])?;
        let builtin = builtin_manifest();
        let package = (Some(builtin.id), builtin.name.as_str());
        let text = take_package(
            &text,
            package,
            Take::All,
            &Default::default(),
            &Default::default(),
        )?
        .text;
        let text = Self::with_metadata(&text, campaign, None)?;
        let entry = Entry::parse("Campaign.md", &text)?;
        Self::from_entry(campaign.clone(), &entry, text, None)
    }

    pub fn load(campaign: &Campaign) -> Result<Self, String> {
        let folder = campaign.read_folder()?;
        Self::from_folder(campaign, &folder)
    }

    pub(crate) fn from_folder(
        campaign: &Campaign,
        folder: &content::Folder,
    ) -> Result<Self, String> {
        Self::read_in(campaign, folder).map_err(Into::into)
    }

    /// A folder of ordinary notes can have no campaign settings. A failed read is different.
    pub(crate) fn read_in(
        campaign: &Campaign,
        folder: &content::Folder,
    ) -> Result<Self, CampaignReadError> {
        let fault = |message: String| match folder.campaign_to_repair(campaign.id) {
            Some(path) => CampaignReadError::Repair(content::Diagnostic {
                path: path.into(),
                message: if message.contains(path) {
                    message
                } else {
                    format!("{path}: {message}")
                },
            }),
            None if folder.no_campaign_found() => CampaignReadError::OtherNotes(message),
            None => CampaignReadError::Unreadable(message),
        };
        let Some(manifest) = campaign_manifest_in(folder, Some(campaign.id)).map_err(fault)? else {
            // Sync can leave the campaign file empty. That is not an unset preference.
            if folder.is_plain_note("Campaign.md") || folder.note("Campaign.md").is_some() {
                return Err(CampaignReadError::Occupied);
            }
            return Err(CampaignReadError::Absent);
        };
        if manifest.id != campaign.id {
            return Err(CampaignReadError::Replaced(format!(
                "Campaign “{}” does not match its folder. Settings has ID {}, but {} in {} has ID {}. Correct the ID or folder in settings.json, then reload.",
                campaign.name,
                campaign.id,
                manifest.path,
                campaign.path.display(),
                manifest.id,
            )));
        }
        Self::read(campaign, &manifest.path).map_err(fault)
    }

    /// Read the file again, and no other file of the folder.
    pub fn again(&self) -> Result<Self, String> {
        Self::read(&self.campaign, &self.path)
    }

    pub(crate) fn read(campaign: &Campaign, path: &str) -> Result<Self, String> {
        let text = fs::read_to_string(note_path(&campaign.path, path)?)
            .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
        let owner = Some(campaign.id);
        let entry = Entry::parse_in_campaign(path, &text, owner).map_err(|error| {
            let why = repair_problem_in(path, &text, owner).0;
            format!("{path}: {}", why.unwrap_or(error))
        })?;
        if entry.kind != "campaign" || entry.id != campaign.id {
            return Err(format!("{path} belongs to another campaign now."));
        }
        let metadata = campaign_metadata(&entry, &campaign.path)?;
        Self::from_entry(metadata, &entry, text.clone(), Some(text))
    }

    /// Change the choice of one package in the file, and no other word of it.
    pub fn take(
        &self,
        package: (Option<Uuid>, &str),
        take: Take,
        entries: &content::formats::Readable,
        names: &PackageNames,
    ) -> Result<ChoiceWrite, String> {
        let (write, edits) = self.prepare_choice(package, take, entries, names)?;
        if write.changed() {
            edits.write()?;
        }
        Ok(write)
    }

    fn prepare_choice(
        &self,
        package: (Option<Uuid>, &str),
        take: Take,
        entries: &content::formats::Readable,
        names: &PackageNames,
    ) -> Result<(ChoiceWrite, PendingEdits), String> {
        let Taken { text, row } = take_package(&self.text, package, take, entries, names)?;
        let write = ChoiceWrite {
            campaign: self.campaign.clone(),
            path: self.path.clone(),
            package: (package.0, package.1.to_owned()),
            registered: names.registered.clone(),
            text,
            row: row.map(|text| ChoiceRow {
                text,
                links: Vec::new(),
            }),
        };
        let mut files = Vec::new();
        if write.changed() {
            let now = self.checked(package, &write.text, &names.known)?;
            let wrong = match take {
                Take::Nothing => now.is_some(),
                Take::Only { entries: [], .. } => false,
                Take::All => now != Some(Selection::All),
                Take::Also(_) | Take::Only { .. } => now.is_none(),
            };
            if wrong {
                return Err(cannot_choose(package.1));
            }
            let (root, path) = (write.campaign.path.clone(), write.path.clone());
            files.push((root, path, self.text.clone(), write.text.clone()));
        }
        Ok((write, PendingEdits::new(files)?))
    }

    fn with_text(&self, text: &str) -> Result<Self, String> {
        let entry = Entry::parse(&self.path, text)?;
        let campaign = self.campaign.clone();
        Self::from_entry(campaign, &entry, text.into(), Some(text.into()))
    }

    /// The file has this text now.
    pub fn wrote(&mut self, text: &str, catalogue: &Catalogue) -> Result<(), String> {
        *self = self.with_text(text)?;
        self.selections = catalogue.choices(&self.selections);
        Ok(())
    }

    /// The choice of a package in `text`, which one act or its Undo writes. The act changes no
    /// other choice. It takes no entry away while a note that Splat cannot read can need it.
    fn checked(
        &self,
        package: (Option<Uuid>, &str),
        text: &str,
        packages: &content::formats::Readable,
    ) -> Result<Option<Selection>, String> {
        let of = |text: &str| {
            let choices = self.with_text(text)?.selections;
            let choices = with_packages(&choices, packages).into_iter();
            Ok::<_, String>(choices.partition::<Vec<_>, _>(|choice| match package.0 {
                Some(id) => choice.package.id == Some(id),
                None => choice.display_name() == package.1,
            }))
        };
        let ((mut was, others), (mut now, kept)) = (of(&self.text)?, of(text)?);
        if others != kept || now.len() > 1 {
            return Err(cannot_choose(package.1));
        }
        let now = now.pop().map(|choice| choice.selection);
        let less = match (was.pop().map(|choice| choice.selection), &now) {
            (None, _) | (_, Some(Selection::All)) => false,
            (Some(Selection::All), _) => true,
            (Some(Selection::Selected { entries }), Some(Selection::Selected { entries: now })) => {
                let now: BTreeSet<_> = now.iter().map(EntryRef::target).collect();
                entries.iter().any(|entry| !now.contains(&entry.target()))
            }
            (Some(Selection::Selected { entries }), None) => !entries.is_empty(),
        };
        if less && let Some(path) = self.campaign.read_folder()?.may_require_anything() {
            return Err(format!("Fix {path} first."));
        }
        Ok(now)
    }

    /// The words of every task that can be the one of a package.
    pub fn words(
        &self,
        package: (Option<Uuid>, &str),
        packages: &content::formats::Readable,
    ) -> String {
        package_words(&self.text, package, packages)
    }

    /// The words of the task of one package, for an act on it.
    pub fn task(
        &self,
        package: (Option<Uuid>, &str),
        names: &PackageNames,
    ) -> Result<String, String> {
        let entries = Default::default();
        let [now, _] = take_package(&self.text, package, Take::Nothing, &entries, names)?.row;
        Ok(now)
    }

    fn from_entry(
        campaign: Campaign,
        entry: &Entry,
        text: String,
        baseline: Option<String>,
    ) -> Result<Self, String> {
        let selections = selections_of(entry)?;
        let mut seen = BTreeSet::new();
        for selection in &selections {
            if selection.package.link.is_none() {
                selection.package.reference()?;
            }
            if !seen.insert(selection.package.label()) {
                return Err("Duplicate package selection.".into());
            }
            if let Selection::Selected { entries } = &selection.selection {
                for entry in entries {
                    if entry.link.is_none() {
                        entry.reference()?;
                    }
                }
            }
        }
        Ok(Self {
            campaign,
            path: entry.path.clone(),
            baseline,
            text,
            selections,
        })
    }
    pub fn whole_packages(self, catalogue: &Catalogue) -> WholePackages {
        let choices = catalogue.choices(&self.selections);
        let ids = choices
            .iter()
            .filter(|choice| choice.selection == Selection::All)
            .filter_map(|choice| catalogue.resolve_ref(&choice.package).ok())
            .collect();
        WholePackages {
            ids,
            campaign: Some(self.campaign.id),
            path: self.path,
            text: self.text,
        }
    }

    /// Write `selections` as one act on each package.
    #[cfg(any(test, feature = "test-support"))]
    pub fn save(&mut self) -> Result<(), String> {
        let entries = content::formats::Readable::new(content::builtin::entries());
        let names = PackageNames::read(Vec::new());
        let key = |choice: &PackageSelection| {
            let link = choice.package.link.clone();
            let id = choice.package.id.map(|id| id.to_string());
            let name = choice.name.clone().or(link).or(id).unwrap_or_default();
            (choice.package.id, name)
        };
        let mut text = self.text.clone();
        let mut act = |choice: &PackageSelection, take: Take| {
            let (id, name) = key(choice);
            text = take_package(&text, (id, &name), take, &entries, &names)?.text;
            Ok::<_, String>(())
        };
        for old in selections_of(&Entry::parse(&self.path, &self.text)?)? {
            if !self.selections.iter().any(|new| new.package == old.package) {
                act(&old, Take::Nothing)?;
            }
        }
        for choice in &self.selections {
            let Selection::Selected { entries: chosen } = &choice.selection else {
                act(choice, Take::All)?;
                continue;
            };
            let ids = chosen.iter().map(|entry| {
                let known = entry.id.ok_or("");
                known.or_else(|_| entries.resolve(&entry.label(), |_| true))
            });
            let ids = ids.collect::<Result<Vec<_>, _>>()?;
            let (entries, own) = (&ids, &|_| true);
            act(choice, Take::Only { entries, own })?;
        }
        #[allow(clippy::disallowed_methods, reason = "write a test campaign")]
        save_entry(
            &self.campaign.path,
            &self.path,
            self.baseline.as_deref(),
            &text,
        )?;
        (self.baseline, self.text) = (Some(text.clone()), text);
        Ok(())
    }
}

fn selections_of(entry: &Entry) -> Result<Vec<PackageSelection>, String> {
    match entry.fields.get("splat_packages") {
        Some(value) => serde_yaml_ng::from_value(value.clone())
            .map_err(|e| format!("Invalid package selection: {e}")),
        None => Ok(Vec::new()),
    }
}

pub fn check_destination(
    root: &Path,
    id: Uuid,
    private: bool,
    relative: &str,
) -> Result<(), String> {
    let folder = content::read_campaign(root, private.then_some(id))?;
    let other = if private {
        folder.other_campaigns.clone()
    } else {
        // An empty manifest can still belong to a campaign the writer saw.
        folder.campaigns_in_package(root, Some(Path::new(relative)))?
    };
    other.check_destination(relative)?;
    let (kind, file) = if private {
        ("campaign", "Campaign.md")
    } else {
        ("package", "Package.md")
    };
    let owner = |entry: &Entry| {
        entry.id == id
            || (!private
                && matches!(entry.kind.as_str(), "campaign" | "package")
                && !campaign_package::is_manifest(entry))
    };
    for error in &folder.errors {
        if other.contains(&error.path) {
            continue;
        }
        if error.path == file
            || folder.known(&error.path).is_some_and(owner)
            || folder.text(&error.path).and_then(note_id) == Some(id)
        {
            return Err(format!("{}: {}", error.path, error.message));
        }
    }
    let mut claims = folder
        .entries
        .iter()
        .filter(|entry| owner(entry) && !other.contains(&entry.path));
    let Some(manifest) = claims.next() else {
        return Err(format!(
            "Cannot find {file}. Check the destination folder and try again."
        ));
    };
    if manifest.id != id || manifest.kind != kind || claims.next().is_some() {
        return Err(format!(
            "Check {}. The destination owner changed. {} before you copy.",
            manifest.path,
            crate::design::RELOAD
        ));
    }
    Ok(())
}

pub fn fresh_copy(source_text: &str, entry: &Entry, name: &str) -> Result<(Uuid, String), String> {
    let (new_id, mut text) = copy_identity(source_text, entry, name)?;
    if entry.kind == "world" {
        text = redirect_reference(&text, entry, new_id)?;
    }
    Ok((new_id, text))
}

// Leave named links alone until all the files of a shared copy are known.
fn copy_identity(source_text: &str, entry: &Entry, name: &str) -> Result<(Uuid, String), String> {
    let new_id = crate::hermetic::new_uuid();
    let copied = content::generated::parts(source_text);
    let normalized = [copied.generated(), copied.notes().unwrap_or_default()].concat();
    let source_text = if entry.kind == "world" {
        normalized
    } else {
        own_references_to(&normalized, entry, new_id)
    };
    // A copy has no key. The comment beside the key stays in the original.
    let (front, body) = crate::session_notes::split_note(&source_text).unwrap_or_default();
    let mut lines = front.split_inclusive('\n').collect::<Vec<_>>();
    lines.retain(|line| content::line_key(line).as_deref() != Some("splat_key"));
    let mut text = patch_fields(
        &(lines.concat() + body),
        &[
            ("splat_id", Some(new_id.to_string().into())),
            ("splat_name", Some(name.into())),
            ("splat_origin", Some(entry.id.to_string().into())),
        ],
    )?;
    let copied = Entry::parse(&entry.path, &text)?;
    if let Some(Value::Mapping(setup)) = copied.fields.get("splat_encounter")
        && setup.contains_key("repeatable")
    {
        let mut setup = setup.clone();
        setup.remove("repeatable");
        let setup = Some(Value::Mapping(setup));
        text = content::formats::patch_model(&text, &[("splat_encounter", setup)])?;
    }
    Ok((new_id, rename_first_heading(text, &entry.name, name)))
}

fn own_references_to(text: &str, entry: &Entry, new_id: Uuid) -> String {
    let own_id = entry.id.to_string();
    let line = |line: &str| {
        let words = line.trim_end();
        let field = words.trim_start();
        let field = field.strip_prefix("- ").unwrap_or(field);
        let own = match field.split_once(": ") {
            Some(("id", value)) => Some(value.trim_matches(['"', '\''])) == Some(&own_id),
            Some(("key", value)) => Some(value.trim_matches(['"', '\''])) == entry.key.as_deref(),
            _ => false,
        };
        match own {
            true => {
                let (start, end) = (words.len() - field.len(), words.len());
                format!("{}id: {new_id}{}", &line[..start], &line[end..])
            }
            false => line.to_owned(),
        }
    };
    text.split_inclusive('\n').map(line).collect()
}

pub fn redirect_reference(text: &str, old: &Entry, new_id: Uuid) -> Result<String, String> {
    Redirects::new([(old, new_id)]).apply(&old.path, text)
}

/// Resolve links in the original catalogue when available. With only the copied
/// folder, keep roster cells whose saved ID or key has no unique owner there.
struct Redirects {
    readable: content::formats::Readable,
    replacements: HashMap<Uuid, Uuid>,
}

impl Redirects {
    fn new<'a>(pairs: impl IntoIterator<Item = (&'a Entry, Uuid)>) -> Self {
        let (entries, replacements): (Vec<_>, HashMap<_, _>) = pairs
            .into_iter()
            .map(|(entry, id)| (entry, (entry.id, id)))
            .unzip();
        Self {
            readable: content::formats::Readable::new(entries),
            replacements,
        }
    }

    fn among<'a>(&'a self, catalogue: Option<&'a Catalogue>) -> Rewrite<'a> {
        Rewrite {
            copies: &self.replacements,
            entries: catalogue.map_or(&self.readable, Catalogue::links),
            catalogue,
        }
    }

    fn apply(&self, path: &str, text: &str) -> Result<String, String> {
        let rewrite = self.among(None);
        rewrite.apply(path, text, |target| rewrite.link(target))
    }
}

struct Rewrite<'a> {
    copies: &'a HashMap<Uuid, Uuid>,
    entries: &'a content::formats::Readable,
    catalogue: Option<&'a Catalogue>,
}

// Prose uses the same identity, alias, ambiguity and campaign-copy rules
// as Lookup. Only the set of files available in a copied folder differs.
impl content::links::LinkIndex for Rewrite<'_> {
    type At = Uuid;

    fn exact(&self, reference: &Reference) -> Option<Uuid> {
        self.identity(&reference.to_string())
    }

    fn named(&self, lower: &str) -> Vec<Uuid> {
        self.entries
            .files_named(lower)
            .into_iter()
            .filter(|entry| crate::lookup::is_content(entry))
            .map(|entry| entry.id)
            .collect()
    }

    fn origin(&self, id: Uuid) -> Option<Uuid> {
        self.exact(&content::links::copy_origin(self.entries.entry(id)?)?)
    }

    fn campaign_own(&self, id: Uuid) -> bool {
        self.catalogue.is_some_and(|cat| cat.entries[&id].private)
    }
}

impl Rewrite<'_> {
    fn identity(&self, raw: &str) -> Option<Uuid> {
        if let Some(catalogue) = self.catalogue {
            let reference =
                Uuid::parse_str(raw).map_or_else(|_| Reference::Key(raw.into()), Reference::Id);
            return catalogue.resolve(&reference).ok();
        }
        self.entries.identity(raw)
    }

    fn replacement(&self, id: Uuid) -> Option<Uuid> {
        self.copies.get(&id).copied()
    }

    fn link(&self, target: &str) -> Option<Uuid> {
        use content::links::{Leads, LinkText, leads_to};
        if LinkText::of(target).event().is_some() {
            return None;
        }
        let Leads::One(id) = leads_to(self, target).0 else {
            return None;
        };
        self.replacement(id)
    }

    fn replace(&self, value: &mut Value) -> Result<(), String> {
        match value {
            Value::Mapping(map)
                if map
                    .keys()
                    .all(|key| matches!(key.as_str(), Some("key" | "id" | "link"))) =>
            {
                let raw = match (map.get("id"), map.get("key")) {
                    (Some(raw), None) | (None, Some(raw)) => raw.as_str(),
                    _ => None,
                };
                if let Some(old) = raw.and_then(|raw| self.identity(raw))
                    && let Some(id) = self.replacement(old)
                {
                    *value =
                        EntryRef::redirected(id, map.get("link").and_then(Value::as_str)).value();
                }
            }
            Value::Mapping(map) => {
                if let Some(related) = map.get_mut("related").and_then(Value::as_mapping_mut) {
                    let mut moved = Vec::new();
                    for key in related.keys() {
                        if let Some(old) = key.as_str().and_then(|raw| self.identity(raw))
                            && let Some(id) = self.replacement(old)
                        {
                            moved.push((key.clone(), id.to_string()));
                        }
                    }
                    for (key, id) in moved {
                        if let Some(label) = related.remove(key)
                            && related.insert(id.into(), label).is_some()
                        {
                            return Err("Two related links would have the same target. Check their labels first.".into());
                        }
                    }
                }
                for value in map.values_mut() {
                    self.replace(value)?;
                }
            }
            Value::Sequence(values) => {
                for value in values {
                    self.replace(value)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn property(id: Uuid, raw: &str) -> EntryRef {
        let Some(link) = content::links::Inside::whole(raw) else {
            return EntryRef::id(id);
        };
        EntryRef::redirected(
            id,
            (link.label.is_some() || link.target.contains('#')).then_some(raw),
        )
    }

    fn world_target(&self, value: &Value) -> Option<Uuid> {
        let exact = |to: &Reference| self.identity(&to.to_string());
        let named = |lower: &str| {
            self.entries
                .files_named(lower)
                .into_iter()
                .map(|entry| {
                    let own = self
                        .catalogue
                        .is_none_or(|cat| cat.entries[&entry.id].private);
                    (entry.id, entry, own)
                })
                .collect()
        };
        self.replacement(crate::lookup::world_link(value, exact, named)?)
    }

    fn redirect_world(&self, world: &mut Value) {
        for field in content::formats::WORLD_REFERENCES {
            if let Some(value) = world.get_mut(field)
                && let Some(id) = self.world_target(value)
            {
                let raw = value
                    .as_str()
                    .or_else(|| value["link"].as_str())
                    .unwrap_or("");
                *value = Self::property(id, raw).value();
            }
        }
        for &field in content::formats::WORLD_LISTS {
            if let Some(values) = world.get_mut(field).and_then(Value::as_sequence_mut) {
                for value in values {
                    if let Some(raw) = value.as_str()
                        && let Some(id) = self.world_target(value)
                    {
                        *value = Self::property(id, raw)
                            .link
                            .unwrap_or_else(|| id.to_string())
                            .into();
                    }
                }
            }
        }
        let relationships = world.get_mut("relationships");
        let relationships = relationships.and_then(Value::as_sequence_mut);
        for value in relationships.into_iter().flatten() {
            if let Some(words) = value.as_str()
                && let Some((_, link)) = crate::world::named_relationship(words)
            {
                let replacement = crate::world::redirect_links(link, |target| self.link(target));
                *value = words.replacen(link, &replacement, 1).into();
            }
        }
    }

    // The table reader owns creature cells. Other references in a copied
    // encounter still follow the batch, including those in a member's overrides.
    fn redirect_setup(&self, setup: &mut serde_yaml_ng::Mapping) -> Result<(), String> {
        for (key, field) in setup.iter_mut() {
            if !matches!(key.as_str(), Some("members" | "roster")) {
                self.replace(field)?;
                continue;
            }
            let rows = field.as_sequence_mut().into_iter().flatten();
            for row in rows.filter_map(Value::as_mapping_mut) {
                for (key, value) in row.iter_mut() {
                    if key != "creature" {
                        self.replace(value)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn apply(
        &self,
        path: &str,
        text: &str,
        body_target: impl Fn(&str) -> Option<Uuid>,
    ) -> Result<String, String> {
        self.rewrite(text, body_target)
            .map_err(|why| format!("{path}: {why}"))
    }

    fn rewrite(
        &self,
        text: &str,
        body_target: impl Fn(&str) -> Option<Uuid>,
    ) -> Result<String, String> {
        let entry = Entry::parse("reference.md", text)?;
        let mut changes = Vec::new();
        for (key, value) in entry.fields.iter() {
            let key = key.as_str().ok_or("Invalid field name")?;
            if !key.starts_with("splat_") || matches!(key, "splat_id" | "splat_origin") {
                continue;
            }
            let mut updated = value.clone();
            match (key, &mut updated) {
                ("splat_requires", Value::Sequence(values)) => {
                    for value in values {
                        if let Some(raw) = value.as_str()
                            && let Ok(old) = self.entries.resolve(raw, |_| true)
                            && let Some(id) = self.replacement(old)
                        {
                            *value = Self::property(id, raw).value();
                        } else {
                            self.replace(value)?;
                        }
                    }
                }
                ("splat_world", world) => self.redirect_world(world),
                ("splat_encounter" | "splat_encounter_group", Value::Mapping(setup)) => {
                    self.redirect_setup(setup)?;
                }
                _ => self.replace(&mut updated)?,
            }
            if updated != *value {
                changes.push((key, Some(updated)));
            }
        }
        let mut updated = content::formats::patch_model(text, &changes)?;
        let mut protected = Vec::new();
        if matches!(entry.kind.as_str(), "encounter" | "encounter_group") {
            let source = match self.catalogue {
                Some(_) => RosterSource::Catalogue(self.entries),
                None => RosterSource::Folder(self.entries),
            };
            let roster =
                content::list_formats::redirect_creatures(&updated, source, |old, raw| {
                    Ok(old
                        .and_then(|raw| self.entries.identity(raw))
                        .and_then(|id| self.replacement(id))
                        .map(|id| EntryRef::redirected(id, raw).value()))
                })?;
            updated = roster.text;
            protected = roster.protected;
        }
        let Some((front, body)) = crate::session_notes::split_note(&updated) else {
            return Ok(updated);
        };
        // Keep the prose resolver out of creature cells and unread rows.
        let mut protected = protected.into_iter().peekable();
        let body = crate::world::redirect_links_at(body, |at, target| {
            let at = front.len() + at;
            while protected.next_if(|range| range.end <= at).is_some() {}
            if protected.peek().is_some_and(|range| range.contains(&at)) {
                return None;
            }
            body_target(target)
        });
        Ok(format!("{front}{body}"))
    }
}

#[derive(Clone)]
pub struct CopySource {
    pub entry: Entry,
    pub text: String,
    pub root: Option<PathBuf>,
    pub campaign: Option<Campaign>,
}
pub struct CopyPlan {
    pub root: PathBuf,
    pub relative: String,
    pub text: String,
    source_path: Option<PathBuf>,
    source_text: String,
    dependency_files: Vec<(PathBuf, Arc<str>)>,
    /// Labels for the review and IDs that become available by name after the copy.
    /// These requirements stay in their original packages.
    pub dependencies: Vec<(String, Uuid)>,
    pub shared: Vec<SharedCopy>,
    only_in_campaign: Option<String>,
}

pub struct SharedCopy {
    pub relative: String,
    pub text: String,
    pub name: String,
    /// A name link could reach another entry when this package is in use.
    pub name_warning: Option<String>,
    /// The original file and the entries whose links require this copy.
    pub source: String,
    pub required_by: Vec<String>,
}

type SavedCopy = (Entry, FileAct<Option<String>, String>);

/// Why Splat makes no plan for a copy.
#[derive(Debug)]
pub enum CopyRefusal {
    /// The name or the folder needs another word.
    Words(&'static str),
    /// Splat could not check what the copy needs.
    Check(String),
}

impl From<String> for CopyRefusal {
    fn from(why: String) -> Self {
        Self::Check(why)
    }
}

impl From<CopyRefusal> for String {
    fn from(refusal: CopyRefusal) -> Self {
        match refusal {
            CopyRefusal::Words(why) => why.into(),
            CopyRefusal::Check(why) => why,
        }
    }
}

impl CopyPlan {
    /// A proposed file for a single copy in the owner's root. The write still
    /// requires that exact file to be absent.
    pub fn free_stem(root: &Path, name: &str) -> Result<String, String> {
        let name = name.trim();
        Self::check_stem(name)?;
        let numbered = (2..10_000).map(|n| format!("{name} {n}"));
        for stem in std::iter::once(name.to_owned()).chain(numbered) {
            if !note_path(root, &format!("{stem}.md"))?.exists() {
                return Ok(stem);
            }
        }
        Err(format!("No free file name for “{name}”."))
    }

    fn requirements(entry: &Entry, catalogue: &Catalogue) -> Result<Vec<Reference>, String> {
        let mut entry = entry.clone();
        match resolve_requires(&mut entry, &catalogue.links)
            .into_iter()
            .next()
        {
            Some(fault) => Err(fault),
            None => content::required_references(&entry).or_stop(),
        }
    }

    /// A copy of one entry. It refuses a requirement that only another campaign holds.
    pub fn prepare(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        name: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        Self::single(
            source,
            destination,
            destination_campaign,
            (name, name),
            catalogue,
        )
    }

    /// Repair one package link. A numbered filename does not rename the entry.
    pub fn linked(
        source: &CopySource,
        destination: &Path,
        stem: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        Self::single(
            source,
            destination,
            None,
            (&source.entry.name, stem),
            catalogue,
        )
    }

    fn single(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        file: (&str, &str),
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        let plan = Self::build(
            source,
            destination,
            destination_campaign,
            file,
            "",
            catalogue,
        )?;
        match plan.only_in_campaign {
            Some(needed) => Err(format!(
                "{} needs {needed}, which is in this campaign only.",
                source.entry.name
            )),
            None => Ok(plan),
        }
    }

    /// A copy of an entry, with copies of the campaign entries that it needs.
    pub fn review(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        name: &str,
        folder: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, CopyRefusal> {
        Self::build(
            source,
            destination,
            destination_campaign,
            (name, name),
            folder,
            catalogue,
        )
    }

    fn build(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        (name, stem): (&str, &str),
        folder: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, CopyRefusal> {
        Self::check_name(&source.entry, name)?;
        Self::check_stem(stem)?;
        let mut queue = VecDeque::from([&source.entry]);
        let mut seen = BTreeSet::from([source.entry.id]);
        let mut required_by = BTreeMap::<Uuid, BTreeSet<Uuid>>::new();
        let mut only_in_campaign = None;
        while let Some(entry) = queue.pop_front() {
            for reference in Self::requirements(entry, catalogue)? {
                let id = catalogue.resolve(&reference)?;
                required_by.entry(id).or_default().insert(entry.id);
                if !seen.insert(id) {
                    continue;
                }
                let dependency = &catalogue.entries[&id];
                if dependency.private && destination_campaign != Some(dependency.owner) {
                    only_in_campaign.get_or_insert_with(|| dependency.entry.name.clone());
                }
                queue.push_back(&dependency.entry);
            }
        }
        // A shared file can itself need a private file. Every parent on the way back
        // to the source must be copied too, so its link can point at the new file.
        let mut copying = BTreeSet::new();
        if only_in_campaign.is_some() {
            copying.extend(
                seen.iter()
                    .copied()
                    .filter(|id| catalogue.entries.get(id).is_some_and(|e| e.private)),
            );
            let mut pending = VecDeque::from_iter(copying.iter().copied());
            while let Some(id) = pending.pop_front() {
                for &parent in required_by.get(&id).into_iter().flatten() {
                    if copying.insert(parent) {
                        pending.push_back(parent);
                    }
                }
            }
            copying.remove(&source.entry.id);
        }
        let entry = |id: &Uuid| {
            if *id == source.entry.id {
                &source.entry
            } else {
                &catalogue.entries[id].entry
            }
        };
        let mut names = HashSet::new();
        let mut repeated = HashSet::new();
        for name in seen.iter().map(|id| entry(id).name.as_str()) {
            if !names.insert(name) {
                repeated.insert(name);
            }
        }
        let label = |id: &Uuid| {
            let note = entry(id);
            if !repeated.contains(note.name.as_str()) {
                return note.name.clone();
            }
            let owner = match catalogue.entries.get(id) {
                Some(indexed) if !indexed.private => catalogue.package_label(indexed.owner),
                _ => "Campaign".to_owned(),
            };
            format!("{} · {owner}/{}", note.name, note.path)
        };
        let mut dependencies: Vec<_> = seen
            .difference(&copying)
            .filter(|id| **id != source.entry.id)
            .map(|id| (label(id), *id))
            .collect();
        dependencies.sort();
        let (id, file) =
            Self::copy_file(&source.entry, &source.text, destination, name, stem, folder)?;
        let mut plan = Self {
            root: destination.into(),
            shared: Vec::new(),
            relative: file.relative,
            text: file.text,
            dependency_files: seen
                .iter()
                .filter(|id| **id != source.entry.id)
                .filter_map(|id| catalogue.files.get(id).cloned())
                .collect(),
            dependencies,
            source_path: source
                .root
                .as_ref()
                .map(|r| note_path(r, &source.entry.path))
                .transpose()?,
            source_text: source.text.clone(),
            only_in_campaign,
        };
        if !copying.is_empty() || source.entry.kind == "world" {
            let shared = copying.into_iter().map(|id| {
                let mut parents: Vec<_> = required_by[&id].iter().map(label).collect();
                parents.sort();
                (id, label(&id), parents)
            });
            plan.prepare_sharing(&source.entry, id, folder, catalogue, shared)?;
        }
        Ok(plan)
    }

    fn prepare_sharing(
        &mut self,
        source: &Entry,
        new_id: Uuid,
        folder: &str,
        catalogue: &Catalogue,
        copying: impl Iterator<Item = (Uuid, String, Vec<String>)>,
    ) -> Result<(), CopyRefusal> {
        let mut mapping = vec![(source, new_id)];
        for (id, label, parents) in copying {
            let entry = &catalogue.entries[&id].entry;
            let (_, text) = catalogue.files.get(&id).ok_or_else(|| {
                format!(
                    "{} has no readable file. {}, then try again.",
                    entry.name,
                    crate::design::RELOAD
                )
            })?;
            Self::check_name(entry, &entry.name).map_err(|why| match why {
                CopyRefusal::Words(_) => CopyRefusal::Check(format!(
                    "{} comes along, but no file can have its name “{}”. Rename that entry, then try again.",
                    entry.path, entry.name
                )),
                check => check,
            })?;
            let (id, mut file) =
                Self::copy_file(entry, text, &self.root, &entry.name, &entry.name, folder)?;
            mapping.push((entry, id));
            file.source = label;
            file.required_by = parents;
            self.shared.push(file);
        }
        let redirects = Redirects::new(mapping.iter().copied());
        let rewrite = redirects.among(Some(catalogue));
        let redirect =
            |path: &str, text: &str| rewrite.apply(path, text, |target| rewrite.link(target));
        self.text = redirect(&source.path, &self.text)?;
        for (dependency, (entry, _)) in self.shared.iter_mut().zip(&mapping[1..]) {
            dependency.text = redirect(&entry.path, &dependency.text)?;
        }
        // Only a possible collision needs a look at the destination.
        self.check_paths(str::to_lowercase).or_else(|why| {
            if self.folds_case() {
                Err(why)
            } else {
                self.check_paths(str::to_owned)
            }
        })
    }

    // Check an existing name without writing a probe into the DM's folder.
    // If the chosen folder is new or empty, look up the path to the owner.
    fn folds_case(&self) -> bool {
        let path = self.root.join(&self.relative);
        for folder in path
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(&self.root))
        {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let mut other = name.to_ascii_lowercase();
                if other == name {
                    other.make_ascii_uppercase();
                }
                if other != name {
                    // A case-sensitive folder can contain both spellings.
                    return folder.join(&other).exists()
                        && fs::read_dir(folder).is_ok_and(|mut all| {
                            all.all(|file| file.is_ok_and(|f| f.file_name() != other.as_str()))
                        });
                }
            }
        }
        false
    }

    fn check_paths(&self, key: fn(&str) -> String) -> Result<(), CopyRefusal> {
        let copy = key(&self.relative);
        let mut paths = BTreeSet::new();
        for file in &self.shared {
            let path = key(&file.relative);
            if path == copy {
                return Err(CopyRefusal::Words(
                    "An entry that comes along needs this file name. Choose another name.",
                ));
            }
            if !paths.insert(path) {
                return Err(CopyRefusal::Check(format!(
                    "Two entries that come along need the file {}. Rename one of them, then try again.",
                    file.relative
                )));
            }
        }
        Ok(())
    }

    fn check_name(entry: &Entry, name: &str) -> Result<(), CopyRefusal> {
        if !crate::lookup::is_content(entry) {
            let why = "Copy a content entry, not an owner manifest or source archive.";
            return Err(why.to_owned().into());
        }
        Self::check_stem(name)
    }

    fn check_stem(name: &str) -> Result<(), CopyRefusal> {
        if name.trim().is_empty()
            || name.contains(['/', '\\', '\n', '\r'])
            || [".", ".."].contains(&name)
        {
            return Err(CopyRefusal::Words(
                "Enter a note name without path separators or line breaks.",
            ));
        }
        Ok(())
    }

    fn copy_file(
        entry: &Entry,
        source_text: &str,
        destination: &Path,
        name: &str,
        stem: &str,
        folder: &str,
    ) -> Result<(Uuid, SharedCopy), CopyRefusal> {
        let (id, mut text) = copy_identity(source_text, entry, name.trim())?;
        if entry
            .key
            .as_ref()
            .is_some_and(|k| k.starts_with("dnd2024:"))
            && !text.contains(content::builtin::ATTRIBUTION)
        {
            text.push_str("\n\n");
            text.push_str(content::builtin::ATTRIBUTION);
            text.push('\n');
        }
        let relative = if folder.trim().is_empty() || folder == "." {
            format!("{}.md", stem.trim())
        } else {
            format!("{}/{}.md", folder.trim().trim_end_matches('/'), stem.trim())
        };
        if let Some(rule) = note_path_rule(&relative) {
            return Err(CopyRefusal::Words(rule));
        }
        if note_path(destination, &relative)?.exists() {
            return Err(CopyRefusal::Words(
                "A note already exists at this destination. Choose another name or folder.",
            ));
        }
        let name = Entry::parse(&relative, &text)?.name.clone();
        Ok((
            id,
            SharedCopy {
                relative,
                text,
                name,
                name_warning: None,
                source: String::new(),
                required_by: Vec::new(),
            },
        ))
    }

    fn validate(&self) -> Result<(), String> {
        for (path, original) in &self.dependency_files {
            if fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?
                != original.as_ref()
            {
                return Err("A required entry changed after review. Close the dialog and review a new copy.".into());
            }
        }
        if let Some(path) = &self.source_path
            && fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?
                != self.source_text
        {
            return Err("The source changed on disk. Close this and start the copy again.".into());
        }
        Ok(())
    }
    pub fn save_act(&self) -> Result<SavedCopy, String> {
        self.save_together(None)
    }

    /// Save the copy, and point the note at `path` at it.
    pub fn save_linked(
        &self,
        source: &Entry,
        path: &str,
        before: &str,
        catalogue: &Catalogue,
        index: &crate::lookup::ContentIndex,
    ) -> Result<LinkedCopy, String> {
        let copy = Entry::parse(&self.relative, &self.text)?;
        let host = Entry::parse(path, before)?;
        let from = crate::lookup::NoteFile::of(&host);
        let redirects = Redirects::new([(source, copy.id)]);
        let rewrite = redirects.among(Some(catalogue));
        let after = rewrite.apply(path, before, |target| {
            let crate::world::Go::Item(at, _) = index.resolve_link(target, Some(&from)) else {
                return None;
            };
            rewrite.replacement(index.items[at].entry.id)
        })?;
        let mut checked = Entry::parse(path, &after)?;
        resolve_requires(&mut checked, catalogue.links());
        let uses = content::uses::of_file(&after, "", Some(&checked));
        let related = checked
            .reading()?
            .is_some_and(|reading| reading.related.contains_key(&copy.id.to_string()));
        let still_needs_source = index
            .campaign_dependencies(&checked)
            .into_iter()
            .any(|at| index.items[at].entry.id == source.id);
        if still_needs_source || !(related || uses.contains(&content::uses::UseTarget::Id(copy.id)))
        {
            return Err(format!(
                "Check the link to {} in {path}. Use its full path. Nothing was changed.",
                source.path
            ));
        }
        let file = note_path(&self.root, path)?;
        writable(Some(&self.root), &file).map_err(|e| e.note_words(path))?;
        let link = Change {
            path: file,
            before: Some(before.to_owned()),
            after,
        };
        let (_, act) = self.save_together(Some(link))?;
        Ok(LinkedCopy { act })
    }

    fn save_together(
        &self,
        link: Option<Change<Option<String>, String>>,
    ) -> Result<SavedCopy, String> {
        self.validate()?;
        let mut changes = Vec::new();
        let mut entry = None;
        let shared = self.shared.iter().map(|f| (&f.relative, &f.text));
        for (relative, text) in shared.chain([(&self.relative, &self.text)]) {
            let path = note_path(&self.root, relative)?;
            entry = Some(Entry::parse(relative, text)?);
            writable(Some(&self.root), &path).map_err(|e| e.note_words(relative))?;
            changes.push(Change {
                path,
                before: None,
                after: text.clone(),
            });
        }
        changes.extend(link);
        let act = FileAct::write(changes)?;
        Ok((entry.ok_or("Nothing to copy.")?, act))
    }
}

/// A copy and the note that now links to it. The Library checks both owners.
pub struct LinkedCopy {
    act: FileAct<Option<String>, String>,
}

impl LinkedCopy {
    pub fn new_ids(&self) -> Vec<Uuid> {
        self.act
            .files()
            .iter()
            .filter(|file| file.before.is_none())
            .filter_map(|file| note_id(&file.after))
            .collect()
    }

    /// Check the same files and bytes for the offer and the act.
    pub fn changed_file(&self) -> Option<&Path> {
        self.act.changed_file()
    }

    pub fn undo(&self, root: &Path, path: &str) -> Result<(), String> {
        let link = note_path(root, path)?;
        writable(Some(root), &link).map_err(|e| e.note_words(path))?;
        match self.changed_file() {
            Some(file) if file != link => Err(COPY_CHANGED.into()),
            _ => self.act.undo_linked_copy(&link),
        }
    }
}

/// Notes that an act created in one campaign, or without one, and the campaign's choice of them.
pub struct Made {
    act: FileAct<Option<String>, String>,
    /// A copy may go to a different campaign than the one that is open.
    destination: RepairKey,
    campaign: OpenAt,
    usage: EntryUse,
}

impl Made {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        &self.act
    }

    pub fn new(
        act: FileAct<Option<String>, String>,
        root: &Path,
        owner: OwnerKey,
        campaigns: &Campaigns,
        usage: EntryUse,
    ) -> Self {
        Self {
            act,
            destination: RepairKey {
                owner,
                root: root.to_owned(),
            },
            campaign: campaigns.open_at(),
            usage,
        }
    }

    pub fn failed_choice(&self) -> Option<(Uuid, Uuid, &str)> {
        match (&self.usage, self.destination.owner) {
            (EntryUse::ChoiceFailed(campaign, why), OwnerKey::Package(package)) => {
                Some((*campaign, package, why))
            }
            _ => None,
        }
    }

    pub fn choice_file(&self) -> Option<PathBuf> {
        match &self.usage {
            EntryUse::Active(_, Some(choice)) => Some(choice.file()),
            _ => None,
        }
    }

    fn check_files(&self, campaigns: &Campaigns) -> Result<Vec<&str>, String> {
        campaigns.still_open(&self.campaign)?;
        let root = &self.destination.root;
        let mut paths = Vec::new();
        for file in self.act.files() {
            let relative = file.path.strip_prefix(root).ok();
            let relative = relative.and_then(Path::to_str).unwrap_or_default();
            note_path(root, relative)?;
            paths.push(relative);
        }
        self.destination
            .check_undo(campaigns, paths.iter().map(Path::new))?;
        for (file, path) in self.act.files().iter().zip(&paths) {
            writable(Some(root), &file.path).map_err(|why| match why {
                crate::file_act::Refusal::ReadOnly(why) => format!("{path}: {}", why.reason()),
                why => why.note_words(path),
            })?;
        }
        Ok(paths)
    }

    /// Restore only the new files, with the same IDs. A new package choice must go back
    /// with them in the same batch, over the current campaign text.
    pub fn redo(&mut self, campaigns: &Campaigns) -> Result<(), String> {
        let paths = self.check_files(campaigns)?;
        let RepairKey { root, owner } = &self.destination;
        let (id, private) = match *owner {
            OwnerKey::Campaign(id) => (id, true),
            OwnerKey::Package(id) => (id, false),
            OwnerKey::Builtin => return Err("Choose a writable destination.".into()),
        };
        // All files in a copy share a folder. Check its manifest once and look for
        // any of the IDs that sync could have put back at a different path.
        check_destination(
            root,
            id,
            private,
            paths.first().ok_or("Nothing to restore.")?,
        )?;
        let mut files = self.act.files().to_vec();
        let mut group = CopyGroup::default();
        for (file, path) in files.iter().zip(paths) {
            if file.before.is_some() {
                return Err(format!("{path} was not a new file."));
            }
            group.ids.insert(Entry::parse(path, &file.after)?.id);
        }
        let packages = campaigns.modules().iter().map(|module| RepairKey {
            owner: OwnerKey::Package(module.id),
            root: module.path.clone(),
        });
        let campaign = if private {
            Some(self.destination.clone())
        } else {
            campaigns.open_at().map(|(id, root)| RepairKey {
                owner: OwnerKey::Campaign(id),
                root,
            })
        };
        group.check(packages.chain(campaign))?;
        if let EntryUse::Active(_, Some(choice)) = &self.usage {
            let now = CampaignDocument::read(&choice.campaign, &choice.path)?;
            let [before, after] = &choice.row;
            let edit =
                choice.replace_row(now, &campaigns.package_names(), [&before.text, &after.text])?;
            let pending = PendingEdits::new(vec![edit])?;
            files.extend(pending.changes.into_iter().map(|row| Change {
                path: row.path,
                before: Some(row.before),
                after: row.after,
            }));
        }
        crate::file_batch::apply(&files)?;
        files.truncate(self.act.files().len());
        self.act = FileAct::completed(files);
        Ok(())
    }

    pub fn undo(&self, campaigns: &Campaigns) -> Result<(), String> {
        self.check_files(campaigns)?;
        let EntryUse::Active(_, Some(choice)) = &self.usage else {
            return self.act.undo();
        };
        self.act.verify_undo()?;
        let choice = choice.undo()?;
        self.act.undo().map_err(|why| match choice.undo() {
            Ok(()) => why,
            Err(left) => format!("{why} {left}"),
        })
    }
}

/// An act on the campaign's choice of one package: the words of its task before and after.
#[derive(Clone, Debug)]
pub struct ChoiceWrite {
    campaign: Campaign,
    path: String,
    package: (Option<Uuid>, String),
    registered: Vec<Registered>,
    /// The file as the act left it.
    pub text: String,
    row: [ChoiceRow; 2],
}

/// A Library choice keeps the entries to check with the words that restore them.
#[derive(Clone, Debug)]
struct ChoiceRow {
    text: String,
    links: Vec<(EntryRef, PackageEntry)>,
}

impl ChoiceWrite {
    pub fn file(&self) -> PathBuf {
        self.campaign.path.join(&self.path)
    }

    pub fn changed(&self) -> bool {
        self.row[0].text != self.row[1].text
    }

    /// Put the task of this one package back. Everything else in the file stays as it is now.
    pub fn undone(&self) -> Result<FileEdit, String> {
        let now = CampaignDocument::read(&self.campaign, &self.path)?;
        self.undone_in(now, &PackageNames::read(self.registered.clone()))
    }

    fn undone_in(&self, now: CampaignDocument, names: &PackageNames) -> Result<FileEdit, String> {
        let [before, after] = &self.row;
        self.replace_row(now, names, [&after.text, &before.text])
    }

    fn replace_row(
        &self,
        now: CampaignDocument,
        names: &PackageNames,
        row: [&str; 2],
    ) -> Result<FileEdit, String> {
        let package = (self.package.0, self.package.1.as_str());
        let text = swap_package_row(&now.text, package, row, names)?
            .ok_or_else(|| choice_changed(package.1))?;
        now.checked(package, &text, &names.known)?;
        Ok((self.campaign.path.clone(), now.path, now.text, text))
    }

    pub fn undo(&self) -> Result<ContentEdits, String> {
        ContentEdits::write(vec![self.undone()?])
    }

    /// Only this package row belongs to the choice. Keep its words for a refused Redo.
    pub fn written_row(&self) -> Arc<str> {
        Arc::from(self.row[1].text.as_str())
    }

    pub fn swap_current(&mut self, campaigns: &Campaigns) -> Result<(), String> {
        let links = &self.row[0].links;
        if let Some((_, first)) = links.first() {
            let package = self.package.0.ok_or("This choice has no package ID.")?;
            let (now, catalogue) =
                first.read_owner(&self.campaign, campaigns.modules(), package)?;
            if self.path != now.path {
                return Err("The campaign file moved. Check the package choice again.".into());
            }
            for (link, entry) in links {
                entry.check_in(&catalogue, package)?;
                if link.id.is_none() && catalogue.resolve_ref(link).ok() != Some(entry.id) {
                    return Err(format!(
                        "Check {} in Library. Its link changed.",
                        entry.path
                    ));
                }
            }
            return self.swap(now, &catalogue.package_names());
        }
        let now = CampaignDocument::read(&self.campaign, &self.path)?;
        self.swap(now, &campaigns.package_names())
    }

    /// Undo the act in the file as read now, or make it again after its Undo.
    pub fn swap(&mut self, now: CampaignDocument, names: &PackageNames) -> Result<(), String> {
        let edit = self.undone_in(now, names)?;
        self.text.clone_from(&edit.3);
        ContentEdits::write(vec![edit])?;
        self.row.swap(0, 1);
        Ok(())
    }
}

fn cannot_choose(name: &str) -> String {
    format!(
        "Splat cannot change the choice for “{name}”. Check the list of packages in Campaign.md."
    )
}

pub fn choice_changed(name: &str) -> String {
    format!("The choice for “{name}” changed in Campaign.md.")
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use splat::content::formats::patch_model as patch_fields;

    #[test]
    fn a_new_identity_keeps_a_different_heading_and_other_fields() {
        let before =
            note_text("Rook", "creature", None).replace("# Rook", "# Watch captain") + "\n# Rook\n";
        let original = Entry::parse("Rook.md", &before).unwrap();
        let id = Uuid::new_v4();
        // A copy has no key, so a comment beside the key does not stop it. The others stay.
        let keyed = before.replacen("\n---\n", "\nsplat_key: rook # mine\n---\n", 1);
        let keyed = keyed.replacen("splat_name: Rook", "splat_name:\tRook # the captain", 1);
        for (after, name) in [
            (new_note_identity(&before, "Rook copy.md", id), "Rook copy"),
            (
                fresh_copy(&keyed, &original, "Dusk").map(|copy| copy.1),
                "Dusk",
            ),
        ] {
            let after = after.unwrap();
            let named = after.contains("\nsplat_name:\tDusk # the captain\n");
            assert_eq!(named, name == "Dusk", "{after}");
            let parsed = Entry::parse("Rook copy.md", &after).unwrap();
            assert_eq!(parsed.name, name);
            assert_ne!(parsed.id, original.id);
            assert!(!parsed.fields.contains_key("splat_key"));
            let field = "splat_creature";
            assert_eq!(parsed.fields[field], original.fields[field]);
            assert!(parsed.body.contains("# Watch captain\n"));
            assert!(parsed.body.contains("# Rook\n"));
        }
        // The DM's words below a checksum line stay, also when that line got a space at its end.
        let sum = "<!-- splat-generated-sha256:0 --> ";
        let generated = format!("{before}\n{sum}\n\nMine.\n\n<!-- secret -->\n");
        let (_, copy) = fresh_copy(&generated, &original, "Dusk").unwrap();
        assert!(copy.ends_with("\nMine.\n\n<!-- secret -->\n"), "{copy}");
        assert!(!copy.contains(sum.trim_end()), "{copy}");
    }

    #[test]
    fn a_copy_check_reads_each_owner_and_reports_the_first_change_in_order() {
        let temp = tempfile::tempdir().unwrap();
        let [first, second] = ["One", "Two"].map(|name| {
            let root = temp.path().join(name);
            fs::create_dir(&root).unwrap();
            RepairKey {
                owner: OwnerKey::Package(Uuid::new_v4()),
                root,
            }
        });
        let note = note_text("Wolf", "rule", None);
        let mut group = CopyGroup::default();
        for (key, path) in [(&first, "Wolf.md"), (&second, "Copy.md")] {
            fs::write(key.root.join(path), &note).unwrap();
            let entry = Entry::parse(path, &note).unwrap();
            group.ids.insert(entry.id);
            group
                .files
                .insert(Arc::new(Claim::new(key.owner, &key.root, &entry)));
        }
        let check = || group.check([first.clone(), second.clone()]);
        // reads_in includes workers. folders_walked counts only the current thread.
        let before = content::work::folders_walked();
        let reads = content::work::reads_in(temp.path(), || check().unwrap());
        assert_eq!((reads.folders, reads.notes), (2, 2));
        assert_eq!(
            content::work::folders_walked() - before,
            1,
            "one independent read on the worker"
        );

        // Two visits to the same folder must still account for each file.
        let before = content::work::folders_walked();
        let repeated = || group.check([first.clone(), first.clone()]);
        let reads = content::work::reads_in(temp.path(), || {
            assert_eq!(
                repeated().unwrap_err(),
                "The copies of Wolf.md changed. Check the files and try again."
            );
        });
        assert_eq!((reads.folders, reads.notes), (2, 2));
        assert_eq!(content::work::folders_walked() - before, 2);

        fs::write(second.root.join("Another.md"), &note).unwrap();
        let changed = "The copies of Another.md changed. Check the files and try again.";
        assert_eq!(check().unwrap_err(), changed);
        // The first owner's refusal takes precedence over the new copy in the second.
        let campaign = note_text("Other", "campaign", Some("other"));
        fs::write(first.root.join("Campaign.md"), campaign).unwrap();
        let ownership = content::check_package_note(&first.root, "Wolf.md").unwrap_err();
        assert!(ownership.contains("Campaign.md"));
        assert_eq!(check().unwrap_err(), ownership);
        assert_eq!(
            group.check([second.clone(), first.clone()]).unwrap_err(),
            changed
        );
    }

    #[test]
    fn duplicate_keys_keep_both_files_and_other_content_available() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("Package.md"),
            note_text("Test", "package", Some("test")),
        )
        .unwrap();
        let module = crate::library::local_module(temp.path()).unwrap();
        let mut ids = Vec::new();
        for name in ["First", "Second", "Third"] {
            let text = patch_fields(
                &note_text(name, "creature", None),
                &[("splat_key", Some("test:wolf".into()))],
            )
            .unwrap();
            ids.push(Entry::parse(name, &text).unwrap().id);
            fs::write(temp.path().join(format!("{name}.md")), text).unwrap();
        }
        let catalogue = Catalogue::load(&[module], None).unwrap();
        assert!(ids.iter().all(|id| catalogue.entries.contains_key(id)));
        assert!(
            catalogue
                .resolve(&Reference::Key("test:wolf".into()))
                .is_err()
        );
        let errors = catalogue.errors.join("\n");
        assert!(
            errors.contains("First.md")
                && errors.contains("Second.md")
                && errors.contains("Third.md")
        );
    }

    #[test]
    fn package_copy_refuses_broken_files_without_changing_the_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let manifest = note_text("Original", "package", Some("original"));
        fs::write(temp.path().join("Package.md"), &manifest).unwrap();
        let folder = temp.path().join("Rules");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("Broken.md");
        fs::write(&path, "---\nsplat_id: [\n---\n").unwrap();
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        let source = crate::library::local_module(temp.path()).unwrap();
        let mut register =
            || PackageCopy::register(&mut campaigns, temp.path(), &source, "Copy", None);
        let copy = register();
        assert!(copy.is_err_and(|why| why.contains("Broken.md")));
        let kept = fs::read_to_string(temp.path().join("Package.md")).unwrap();
        assert_eq!(kept, manifest);

        // A campaign can arrive after Add folder and before Add package.
        let other = note_text("Other", "campaign", Some("other"));
        fs::write(&path, &other).unwrap();
        let copy = register();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            other,
            "the copy changed a campaign ID"
        );
        assert!(copy.is_err_and(|why| why.contains("campaign")));
    }

    fn test_module(path: &Path) -> (Module, String) {
        let module = Module {
            id: Uuid::new_v4(),
            name: "Test".into(),
            path: path.into(),
        };
        let manifest = fixture(&format!(
            "splat_id: {}\nsplat_kind: package\nsplat_name: Test\nsplat_namespace: test\n",
            module.id
        ));
        (module, manifest)
    }

    fn fixture(fields: &str) -> String {
        content::formats::fixture("Fixture.md", fields, "").expect("schema-2 fixture")
    }

    #[test]
    fn broken_or_deleted_package_manifest_keeps_entries_and_reports_repair() {
        let temp = tempfile::tempdir().unwrap();
        let (module, before) = test_module(temp.path());
        let text = note_text("Wolf", "creature", None);
        let id = Entry::parse("Wolf.md", &text).unwrap().id;
        fs::write(temp.path().join("Wolf.md"), text).unwrap();
        let manifest = temp.path().join("Package.md");
        fs::write(&manifest, "---\nsplat_id: [\n---\n").unwrap();
        for deleted in [false, true] {
            if deleted {
                fs::remove_file(&manifest).unwrap();
            }
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
            assert_eq!(catalogue.entries[&id].owner, module.id);
            assert!(
                catalogue.manifest_problems[&module.id]
                    .problem
                    .contains(if deleted { "deleted" } else { "cannot be read" })
            );
            assert!(
                catalogue
                    .closure(&[PackageSelection::all(None, module.id)], Uuid::new_v4())
                    .direct
                    .contains(&id)
            );
        }
        let other = before.replace(&module.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&manifest, &other).unwrap();
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        assert!(
            catalogue.manifest_problems[&module.id]
                .problem
                .contains(OTHER_ID)
        );
        assert!(
            !catalogue.entries.contains_key(&id),
            "a replacement supplied its entries under the registered ID"
        );
        let repair = &catalogue.manifest_problems[&module.id];
        assert!(repair.write().is_err());
        assert_eq!(fs::read_to_string(&manifest).unwrap(), other);
        fs::write(&manifest, &before).unwrap();
        for (path, kind, words) in [
            (
                "Package copy.md",
                "package",
                "is a second package file. Keep Package.md",
            ),
            ("Campaign.md", "campaign", "is the file of a campaign."),
        ] {
            let kind = format!("splat_kind: {kind}");
            let extra = temp.path().join(path);
            fs::write(&extra, before.replace("splat_kind: package", &kind)).unwrap();
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
            let errors = catalogue.errors.join("\n");
            assert!(errors.contains(&format!("{path} {words}")), "{errors}");
            if path == "Package copy.md" {
                assert!(catalogue.entries.contains_key(&id), "a sync copy hid Wolf");
                assert_eq!(catalogue.entries[&module.id].entry.path, "Package.md");
                fs::write(&extra, &other).unwrap();
                let folder = content::read_folder(temp.path()).unwrap();
                assert!(module.check_repair(&folder, path).is_err());
                assert!(module.check_repair(&folder, "Package.md").is_ok());
            }
            fs::remove_file(&extra).unwrap();
        }
        fs::write(&manifest, before).unwrap();
        assert!(
            Catalogue::load(&[module], None)
                .unwrap()
                .manifest_problems
                .is_empty()
        );
    }

    #[test]
    fn unreadable_package_note_keeps_its_id_path_and_file_line() {
        let temp = tempfile::tempdir().unwrap();
        let (module, before) = test_module(temp.path());
        fs::write(module.path.join("Package.md"), before).unwrap();
        let id = Uuid::new_v4();
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: '{id}' # keep identity\nsplat_kind: [\nsplat_key: test:creatures/wolf\n---\n"
        );
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        let note = &catalogue.unreadable[&id];
        assert_eq!(note.path, module.path.join("Wolf.md"));
        assert_eq!(note.word, "Wolf.md cannot be read (line 4)");
        assert!(!catalogue.entries.contains_key(&id));
        assert_eq!(
            catalogue
                .unreadable_ref(&EntryRef {
                    key: Some("test:creatures/wolf".into()),
                    id: None,
                    link: None,
                })
                .unwrap()
                .path,
            note.path
        );
        assert_eq!(note_id(&format!("No front matter\nsplat_id: {id}")), None);
        assert_eq!(
            note_id(&format!("---\nsplat_id: [\n---\nsplat_id: {id}")),
            None
        );
        let simple = id.simple().to_string().to_uppercase();
        assert_eq!(
            note_id(&format!("---\nsplat_id: {simple}\nsplat_name: [\n---\n")),
            Some(id)
        );
        assert_eq!(note_id("---\nsplat_id: [\nsplat_name: x\n---\n"), None);
    }

    fn standalone(entry: Entry, text: String) -> CopySource {
        CopySource {
            entry,
            text,
            root: None,
            campaign: None,
        }
    }

    #[test]
    fn copied_aboleth_keeps_book_stats_in_readable_tables() {
        let catalogue = Catalogue::load(&[], None).unwrap();
        let entry = catalogue
            .entries
            .values()
            .find(|e| e.entry.name == "Aboleth" && e.entry.kind == "creature")
            .unwrap()
            .entry
            .clone();
        let text = catalogue.text_of(entry.id).unwrap();
        let source = standalone(entry, text);
        let temp = tempfile::tempdir().unwrap();
        let plan =
            CopyPlan::prepare(&source, temp.path(), None, "Watch Aboleth", &catalogue).unwrap();
        let copied = Entry::parse(&plan.relative, &plan.text).unwrap();
        assert!(plan.text.contains("| Hit Points | 150 (20d10 + 40) |"));
        assert!(plan.text.contains("| Speed | 10 ft., Swim 40 ft. |"));
        assert!(plan.text.contains("| Size | Large |"));
        for key in ["splat_creature", "splat_stats"] {
            assert_eq!(copied.fields.get(key), source.entry.fields.get(key));
            assert!(
                !plan
                    .text
                    .split("\n---")
                    .next()
                    .unwrap()
                    .contains(&format!("{key}:"))
            );
            assert!(!copied.body.contains(&format!("path={key} ")));
        }
        assert!(
            copied
                .body
                .contains("The aboleth can breathe air and water.")
        );
        assert!(plan.text.contains(content::builtin::ATTRIBUTION));
    }

    fn entry(name: &str, kind: &str) -> Entry {
        Entry::parse(&format!("{name}.md"), &note_text(name, kind, None)).unwrap()
    }
    use crate::test_support::{temp_campaign, with_document};

    fn campaign(path: &std::path::Path) -> Campaign {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", path);
        with_document(campaign)
    }

    #[test]
    fn fmt_f1_readable_requirements_resolve_or_stay_flagged() {
        let (dir, campaign) = temp_campaign(campaign);
        fs::create_dir(dir.path().join("Rules")).unwrap();
        let target = note_text("Beacon", "rule", None);
        let target_id = note_id(&target).unwrap();
        fs::write(dir.path().join("Rules/Beacon.md"), target).unwrap();
        let source = patch_fields(
            &note_text("Rook", "rule", None),
            &[(
                "splat_requires",
                Some(Value::Sequence(vec!["[[Rules/Beacon|Beacon]]".into()])),
            )],
        )
        .unwrap();
        let source_id = note_id(&source).unwrap();
        fs::write(dir.path().join("Rook.md"), &source).unwrap();
        let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            content::required_references(&cat.entries[&source_id].entry)
                .or_stop()
                .unwrap(),
            [Reference::Id(target_id)]
        );
        assert!(cat.entries[&source_id].entry.flags.is_empty());
        let copy_source = CopySource {
            entry: Entry::parse("Rook.md", &source).unwrap(),
            text: source.clone(),
            root: Some(dir.path().into()),
            campaign: Some(campaign.clone()),
        };
        let destination = tempfile::tempdir().unwrap();
        let plan = CopyPlan::review(
            &copy_source,
            destination.path(),
            None,
            "Rook copy",
            "",
            &cat,
        )
        .unwrap();
        assert_eq!(plan.shared.len(), 1);
        let copied = plan.save_act().unwrap().0;
        let dependency = Entry::parse(
            "Beacon.md",
            &fs::read_to_string(destination.path().join("Beacon.md")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            content::required_references(&copied).or_stop().unwrap(),
            [Reference::Id(dependency.id)]
        );
        fs::remove_file(dir.path().join("Rules/Beacon.md")).unwrap();
        let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert!(
            content::required_references(&cat.entries[&source_id].entry)
                .or_stop()
                .is_err()
        );
        assert_eq!(cat.entries[&source_id].entry.flags.len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("Rook.md")).unwrap(),
            source
        );
    }
    fn add_module(catalogue: &mut Catalogue, id: Uuid, entries: &[Uuid]) {
        let mut manifest = entry("Module", "rule");
        manifest.kind = "package".into();
        manifest.id = id;
        catalogue.insert(manifest, id, false).unwrap();
        catalogue.modules.push(ModuleIndex {
            id,
            name: "Module".into(),
            entries: entries.to_vec(),
            private: false,
        });
    }

    fn require(entry: &mut Entry, id: Uuid) {
        entry.fields.insert(
            "splat_requires".into(),
            serde_yaml_ng::to_value(vec![EntryRef::id(id)]).unwrap(),
        );
    }

    #[test]
    fn sharing_checks_every_file_name_before_making_the_folder() {
        let temp = tempfile::tempdir().unwrap();
        let source_root = temp.path().join("campaign");
        let destination = temp.path().join("package");
        fs::create_dir_all(&source_root).unwrap();
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("Package.md"), "Package").unwrap();
        let folded = destination.join("package.md").exists();
        let owner = Uuid::new_v4();
        let source_text = note_text("Watch Orders", "rule", None);
        for (copy, names, file) in [
            ("watch", &["Watch"][..], None),
            ("Orders", &["Enlarge/Reduce"], Some("Needed 0.md")),
            ("Orders", &["Watch", "Watch"], Some("New/Watch.md")),
            ("Orders", &["Watch", "watch"], Some("New/Watch.md")),
        ] {
            let mut catalogue = Catalogue::default();
            let mut needs = Vec::new();
            for (at, name) in names.iter().enumerate() {
                let text = note_text(name, "creature", None);
                let entry = Entry::parse(&format!("Needed {at}.md"), &text).unwrap();
                needs.push(EntryRef::id(entry.id));
                let file = (source_root.join(&entry.path), text.as_str().into());
                catalogue.files.insert(entry.id, file);
                catalogue.insert(entry, owner, true).unwrap();
            }
            let needs = Some(serde_yaml_ng::to_value(needs).unwrap());
            let text = patch_fields(&source_text, &[("splat_requires", needs)]).unwrap();
            let entry = Entry::parse("Watch Orders.md", &text).unwrap();
            catalogue.insert(entry.clone(), owner, true).unwrap();
            let source = CopySource {
                entry,
                text,
                root: Some(source_root.clone()),
                campaign: None,
            };
            let plan = CopyPlan::review(&source, &destination, None, copy, "New", &catalogue);
            assert!(!destination.join("New").exists());
            if !folded && (copy == "watch" || names.contains(&"watch")) {
                assert!(plan.is_ok(), "the disk keeps the two names apart");
            } else if let Some(file) = file {
                // A dependency needs a repair in the source.
                let named = matches!(plan, Err(CopyRefusal::Check(why))
                    if why.contains(file) || names.contains(&"watch") && why.contains("New/watch.md"));
                assert!(named, "try again after a repair of {names:?}");
            } else {
                assert!(
                    matches!(plan, Err(CopyRefusal::Words(_))),
                    "the copy would replace Watch.md"
                );
            }
        }
    }

    #[test]
    fn sharing_reconnects_dependencies_and_checks_every_source_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        let source_root = temp.path().join("campaign");
        let destination = temp.path().join("package");
        fs::create_dir_all(&source_root).unwrap();
        fs::create_dir_all(&destination).unwrap();
        let owner = Uuid::new_v4();
        let dependency_text = note_text("Captain Varra", "creature", None);
        let dependency = Entry::parse("Captain Varra.md", &dependency_text).unwrap();
        let source_text = patch_fields(
            &note_text("Watch Orders", "rule", None),
            &[(
                "splat_requires",
                Some(serde_yaml_ng::to_value(vec![EntryRef::id(dependency.id)]).unwrap()),
            )],
        )
        .unwrap();
        let source_entry = Entry::parse("Watch Orders.md", &source_text).unwrap();
        let mut catalogue = Catalogue::default();
        for (entry, text) in [
            (&source_entry, &source_text),
            (&dependency, &dependency_text),
        ] {
            let path = source_root.join(&entry.path);
            fs::write(&path, text).unwrap();
            catalogue
                .files
                .insert(entry.id, (path, text.as_str().into()));
            catalogue.insert(entry.clone(), owner, true).unwrap();
        }
        let source = CopySource {
            entry: source_entry.clone(),
            text: source_text.clone(),
            root: Some(source_root.clone()),
            campaign: None,
        };
        let plan = CopyPlan::review(
            &source,
            &destination,
            None,
            "Watch Orders",
            "Watch",
            &catalogue,
        )
        .unwrap();
        fs::write(
            source_root.join(&dependency.path),
            format!("{dependency_text}\nExternal change"),
        )
        .unwrap();
        assert!(plan.save_act().is_err());
        assert!(!destination.join("Watch/Watch Orders.md").exists());
        assert!(!destination.join("Watch/Captain Varra.md").exists());
        fs::write(source_root.join(&dependency.path), &dependency_text).unwrap();
        let (copied, act) = plan.save_act().unwrap();
        let copied_dependency = Entry::parse(
            "Watch/Captain Varra.md",
            &fs::read_to_string(destination.join("Watch/Captain Varra.md")).unwrap(),
        )
        .unwrap();
        assert_ne!(copied_dependency.id, dependency.id);
        assert_ne!(copied.id, source_entry.id);
        assert_eq!(
            content::required_references(&copied).or_stop().unwrap(),
            vec![Reference::Id(copied_dependency.id)]
        );
        assert_eq!(
            fs::read_to_string(source_root.join(&source_entry.path)).unwrap(),
            source_text
        );
        assert_eq!(
            fs::read_to_string(source_root.join(&dependency.path)).unwrap(),
            dependency_text
        );
        for (name, folder) in [
            ("Watch Orders", "Watch"),
            ("Orders", "Watch"),
            ("Captain Varra", "New"),
            ("Orders", "../New"),
            ("Orders/Watch", "New"),
        ] {
            let plan = CopyPlan::review(&source, &destination, None, name, folder, &catalogue);
            assert!(
                matches!(plan, Err(CopyRefusal::Words(_))),
                "another word is the next try: {name} in {folder}"
            );
        }
        let other = destination.join("Other.md");
        fs::write(&other, "Other words").unwrap();
        let dependency_file = destination.join("Watch/Captain Varra.md");
        let saved = fs::read(&dependency_file).unwrap();
        fs::write(&dependency_file, "Updated outside").unwrap();
        assert!(
            act.undo().unwrap_err().contains("Captain Varra.md"),
            "Name the changed dependency"
        );
        fs::write(&dependency_file, saved).unwrap();
        act.undo().unwrap();
        assert!(
            !destination.join("Watch/Watch Orders.md").exists() && !dependency_file.exists(),
            "Undo removes the whole shared copy"
        );
        assert_eq!(
            fs::read_to_string(other).unwrap(),
            "Other words",
            "Undo leaves the unrelated note"
        );
    }

    #[test]
    fn sharing_follows_a_cycle_once_and_copies_the_public_intermediates() {
        use content::formats::Readable;

        let dir = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut catalogue = Catalogue::default();
        let owner = Uuid::new_v4();
        let mut note = |name: &str, target: &str, private| {
            let text = patch_fields(
                &note_text(name, "rule", None),
                &[(
                    "splat_requires",
                    Some(Value::Sequence(vec![format!("[[{target}]]").into()])),
                )],
            )
            .unwrap();
            let entry = Entry::parse(&format!("{name}.md"), &text).unwrap();
            let path = dir.path().join(&entry.path);
            fs::write(&path, &text).unwrap();
            catalogue
                .files
                .insert(entry.id, (path, text.as_str().into()));
            catalogue.insert(entry.clone(), owner, private).unwrap();
            CopySource {
                entry,
                text,
                root: Some(dir.path().into()),
                campaign: None,
            }
        };
        let source = note("Orders", "Watch", false);
        note("Watch", "Route", false);
        note("Route", "Hideout", false);
        note("Hideout", "Orders", true);
        catalogue.links = Readable::new(catalogue.entries.values().map(|e| &e.entry));
        let plan =
            CopyPlan::review(&source, destination.path(), None, "Copy", "", &catalogue).unwrap();
        let mut next = plan.save_act().unwrap().0;
        for name in ["Watch", "Route", "Hideout", "Copy"] {
            let path = format!("{name}.md");
            let text = fs::read_to_string(destination.path().join(&path)).unwrap();
            let target = Entry::parse(&path, &text).unwrap();
            assert_eq!(
                content::required_references(&next).or_stop().unwrap(),
                [Reference::Id(target.id)],
                "Each copied link points to the next file in the cycle"
            );
            next = target;
        }
    }

    #[test]
    fn i19_source_change_replaces_a_named_link_and_its_backup_together() {
        let mut old = entry("Wolf", "creature");
        old.key = Some("test:creatures/wolf".into());
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Wolves\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [Wolf](splat:test:creatures/wolf) %% splat id={} %% | | HP +5 | keep |\n",
            Uuid::new_v4(),
            old.id
        );
        let new_id = Uuid::new_v4();
        let bad = "| 2d4 | [[Wolf]] | | | Ask [[Wolves]] |";
        let mixed = source.replace("| 2 |", &format!("{bad}\n| 2 |"));
        let separate = new_note_identity(&mixed, "Wolves copy.md", new_id).unwrap();
        assert!(
            separate.ends_with(mixed.split_once("## Members").unwrap().1),
            "{separate}"
        );
        let changed = redirect_reference(&source, &old, new_id).unwrap();
        let changed_mixed = redirect_reference(&mixed, &old, new_id).unwrap();
        // Only the folder is known. A backup outside it can disambiguate a shared file name.
        for saved in [
            format!("id={}", Uuid::new_v4()),
            "key=other:creatures/wolf".into(),
        ] {
            let external = format!("| 1 | [[Wolf\\|Scout]] %% splat {saved} %% | | | keep |");
            let both = format!("{external}\n{bad}");
            let with_outside = mixed.replace(bad, &both);
            assert_eq!(
                redirect_reference(&with_outside, &old, new_id).unwrap(),
                changed_mixed.replace(bad, &both),
                "Separate must keep the other Wolf and still move the local one"
            );
        }
        assert_eq!(
            changed_mixed,
            changed.replace("| 2 |", &format!("{bad}\n| 2 |"))
        );
        let parsed = Entry::parse("Wolves.md", &changed).unwrap();
        let creature = &parsed.fields["splat_encounter_group"]["members"][0]["creature"];
        assert_eq!(creature["id"], Value::from(new_id.to_string()));
        assert!(!changed.contains("test:creatures/wolf"));
        assert!(changed.contains("HP +5 | keep"));
        for raw in [
            "[the elder wolf](splat:test:creatures/wolf)".to_owned(),
            format!(
                "[the elder wolf](splat:test:creatures/wolf) %% splat id={} %%",
                old.id
            ),
        ] {
            let labelled = source.replace(
                &format!(
                    "[Wolf](splat:test:creatures/wolf) %% splat id={} %%",
                    old.id
                ),
                &raw,
            );
            assert!(labelled.contains(&raw));
            let changed = redirect_reference(&labelled, &old, new_id).unwrap();
            let parsed = Entry::parse("Wolves.md", &changed).unwrap();
            let creature = &parsed.fields["splat_encounter_group"]["members"][0]["creature"];
            assert_eq!(creature["id"], Value::from(new_id.to_string()));
            assert_eq!(
                creature["link"],
                Value::from(format!("[[{new_id}|the elder wolf]]"))
            );
            assert!(changed.contains("HP +5 | keep"));
            assert!(!changed.contains("test:creatures/wolf"));
        }
    }

    #[test]
    fn a_world_copy_keeps_the_heading_and_label_of_each_property() {
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Watch\nsplat_type: organization\nsplat_leader: '[[Watch#Ranks|our captain]]'\nsplat_allies: ['[[Watch#Crew|our friends]]', '[[West#Crew|their friends]]']\n---\n",
            Uuid::new_v4()
        );
        let own = Entry::parse("Watch.md", &source).unwrap();
        let (copy_id, copied) = fresh_copy(&source, &own, "Dawn").unwrap();
        let repair = Uuid::new_v4();
        let repaired = new_note_identity(&source, "Watch.md", repair).unwrap();
        let (_dir, campaign) = temp_campaign(campaign);
        for (id, after) in [(copy_id, copied), (repair, repaired)] {
            let entry = Entry::parse("Watch.md", &after).unwrap();
            let world = &entry.fields["splat_world"];
            assert_eq!(
                world["leader"]["link"],
                Value::from(format!("[[{id}#Ranks|our captain]]"))
            );
            assert_eq!(world["leader"]["id"], Value::from(id.to_string()));
            assert_eq!(
                world["allies"][0],
                Value::from(format!("[[{id}#Crew|our friends]]"))
            );
            assert_eq!(
                world["allies"][1],
                Value::from("[[West#Crew|their friends]]")
            );
            fs::write(campaign.path.join("Watch.md"), &after).unwrap();
            let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
            let own = index.position(id).unwrap();
            for value in [&world["leader"], &world["allies"][0]] {
                assert_eq!(index.world_value_target(value), Some(own));
            }
        }
    }

    #[test]
    fn reconnecting_a_related_entry_preserves_prose_and_unrelated_fields() {
        let mut old = entry("Captain Varra", "creature");
        old.path = "Docks/Captain.md".into();
        let original = splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: rule\nsplat_name: Ash Exposure\nsplat_rule: {{}}\nsplat_reading:\n  title: Ash Exposure\n  summary: Keep these words.\n  related:\n    {}: Read Captain Varra\n", Uuid::new_v4(), old.id), "\nCaptain Varra keeps her name here.\n").expect("schema-2 fixture");
        let original = original.replacen("---\n\n", "custom: 'keep the quotes'\n---\n\n", 1);
        let new_id = Uuid::new_v4();
        let changed = redirect_reference(&original, &old, new_id).unwrap();
        assert!(changed.contains(&new_id.to_string()));
        assert!(!changed.contains(&old.id.to_string()));
        assert!(changed.contains("custom: 'keep the quotes'"));
        assert!(changed.contains("Captain Varra keeps her name here.\n"));

        let mut other = old.clone();
        other.id = Uuid::new_v4();
        other.path = "Harbour/Watch.md".into();
        let other_id = Uuid::new_v4();
        let text = format!("{original}\n[[Captain Varra]] and [[Harbour/Watch#Docks|the watch]]\n");
        for pair in [
            [(&old, new_id), (&other, other_id)],
            [(&other, other_id), (&old, new_id)],
        ] {
            let batch = Redirects::new(pair).apply("Fixture.md", &text).unwrap();
            assert!(batch.contains(&format!(
                "[[Captain Varra]] and [[{other_id}#Docks|the watch]]"
            )));
            assert!(
                batch.contains(&new_id.to_string()),
                "The exact related ID still moves"
            );
        }
        other.name = "East Watch".into();
        let redirects = Redirects::new([(&old, new_id), (&other, other_id)]);
        let batch = redirects.apply("Fixture.md", &text).unwrap();
        assert!(
            batch.contains(&format!(
                "[[{new_id}|Captain Varra]] and [[{other_id}#Docks|the watch]]"
            )) && batch
                == redirect_reference(
                    &redirect_reference(&text, &old, new_id).unwrap(),
                    &other,
                    other_id
                )
                .unwrap(),
            "copy-link-order: preserve the unique name match and each explicit path"
        );
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Watch\nsplat_type: organization\nsplat_leader: Captain Varra\nsplat_allies: ['[[Harbour/Watch]]', Stranger]\nsplat_relationships: ['Advised by [[Docks/Captain|the captain]]']\nsplat_category: Captain Varra\n---\n",
            Uuid::new_v4()
        );
        let batch = redirects.apply("Fixture.md", &text).unwrap();
        let note = Entry::parse("Watch.md", &batch).unwrap();
        let world = &note.fields["splat_world"];
        assert_eq!(world["leader"]["id"], Value::from(new_id.to_string()));
        assert_eq!(world["allies"][0], Value::from(other_id.to_string()));
        assert_eq!(world["allies"][1], Value::from("Stranger"));
        assert_eq!(
            world["relationships"][0],
            Value::from(format!("Advised by [[{new_id}|the captain]]"))
        );
        assert_eq!(world["category"], Value::from("Captain Varra"));
        let self_link = text.replace("Docks/Captain", "Watch");
        let source = Entry::parse("Watch.md", &self_link).unwrap();
        let (copy_id, copied) = fresh_copy(&self_link, &source, "New Watch").unwrap();
        assert!(copied.contains(&format!("Advised by [[{copy_id}|the captain]]")));
        assert!(
            copied.contains("[[Harbour/Watch]]"),
            "A different file keeps its link"
        );
    }

    #[test]
    fn selections_keep_dependency_reasons_and_optional_entries_separate() {
        let owner = Uuid::new_v4();
        let mut cat = Catalogue::default();
        let dep = entry("Required spell", "spell");
        let dep_id = dep.id;
        let optional = entry("Optional item", "item");
        let optional_id = optional.id;
        let mut creature = entry("Creature", "creature");
        let creature_id = creature.id;
        require(&mut creature, dep_id);
        creature.fields.insert(
            "splat_optional".into(),
            serde_yaml_ng::to_value(vec![EntryRef::id(optional_id)]).unwrap(),
        );
        cat.insert(dep, owner, false).unwrap();
        cat.insert(optional, owner, false).unwrap();
        cat.insert(creature, owner, false).unwrap();
        add_module(&mut cat, owner, &[creature_id, dep_id, optional_id]);
        let selection = vec![PackageSelection {
            selection: Selection::Selected {
                entries: vec![EntryRef::id(creature_id)],
            },
            ..PackageSelection::all(None, owner)
        }];
        let closure = cat.closure(&selection, Uuid::new_v4());
        assert_eq!(closure.direct, BTreeSet::from([creature_id]));
        assert_eq!(
            closure.required[&dep_id],
            BTreeSet::from(["Creature".into()])
        );
        assert!(!closure.required.contains_key(&optional_id));
        assert!(closure.errors.is_empty());
        let later = entry("Later addition", "item");
        let later_id = later.id;
        cat.insert(later, owner, false).unwrap();
        cat.modules[0].entries.push(later_id);
        assert!(
            !cat.closure(&selection, Uuid::new_v4())
                .direct
                .contains(&later_id)
        );
        let all = cat.closure(&[PackageSelection::all(None, owner)], Uuid::new_v4());
        assert!(all.direct.contains(&optional_id));
        assert!(all.direct.contains(&later_id));
        let unavailable = cat.closure(
            &[PackageSelection::all(None, Uuid::new_v4())],
            Uuid::new_v4(),
        );
        assert_eq!(unavailable.errors.len(), 1);
    }

    #[test]
    fn package_dependency_choices_follow_reachable_entries() {
        for second_kind in ["rule_group", "rule"] {
            let owner = Uuid::from_u128(100);
            let ids = [1, 2, 3, 4, 5].map(Uuid::from_u128);
            let [left, right, first, second, self_link] = ids;
            let mut catalogue = Catalogue::default();
            add_module(&mut catalogue, owner, &ids);
            for (id, name, kind, target) in [
                (left, "Left", "rule", first),
                (right, "Right", "rule", first),
                (first, "First group", "rule_group", second),
                (second, "Second group", second_kind, first),
                (self_link, "Self link", "rule_group", self_link),
            ] {
                let mut note = entry(name, kind);
                note.id = id;
                require(&mut note, target);
                catalogue.insert(note, owner, false).unwrap();
            }

            // The box ticked, the direct and the required entries, the users of the first group.
            type Step<'a> = (Uuid, bool, &'a [Uuid], &'a [Uuid], &'a [Uuid]);
            let steps: [Step; 8] = [
                (left, true, &[left], &[first, second], &[left, second]),
                (
                    right,
                    true,
                    &[left, right],
                    &[first, second],
                    &[left, right, second],
                ),
                (left, false, &[right], &[first, second], &[right, second]),
                (first, true, &[right, first], &[second], &[right, second]),
                (right, false, &[first], &[second], &[second]),
                (first, false, &[], &[], &[]),
                (self_link, true, &[self_link], &[], &[]),
                (self_link, false, &[], &[], &[]),
            ];
            let mut live = Closure::default();
            let mut dependencies = Dependencies::new(&catalogue);
            for (id, checked, direct, required, users) in steps {
                let selection = PackageSelection {
                    selection: Selection::Selected {
                        entries: direct.iter().copied().map(EntryRef::id).collect(),
                    },
                    ..PackageSelection::all(None, owner)
                };
                let loaded = catalogue.closure(&[selection], owner);
                dependencies.tick(&catalogue, &mut live, id, checked);
                let own_cycle = direct.contains(&self_link);
                let cycle = own_cycle || second_kind == "rule_group" && !direct.is_empty();
                for actual in [&live, &loaded] {
                    let context = format!("{second_kind}, {id}, checked {checked}");
                    assert!(actual.direct.iter().eq(direct), "{context}");
                    assert!(actual.required.keys().eq(required), "{context}");
                    let first_users = actual.users.get(&first).into_iter().flatten();
                    assert!(first_users.eq(users), "{context}");
                    assert_eq!(actual.errors.len(), usize::from(cycle), "{context}");
                }
                if checked && id == right {
                    dependencies.reset(&loaded, &catalogue);
                }
            }
        }
    }

    #[test]
    fn manifest_mismatch_names_what_to_repair() {
        let temp = tempfile::tempdir().unwrap();
        let registered = campaign(temp.path());
        CampaignDocument::load(&registered).unwrap().save().unwrap();
        let stale = campaign(temp.path());
        let error = CampaignDocument::load(&stale).err().unwrap();
        for detail in [
            stale.name,
            stale.id.to_string(),
            registered.id.to_string(),
            "Campaign.md".into(),
            temp.path().display().to_string(),
        ] {
            assert!(error.contains(&detail), "{detail} missing from: {error}");
        }
    }

    #[test]
    fn a_copied_campaign_clears_the_link_in_its_payload() {
        let (temp, campaign) = temp_campaign(campaign);
        let file = temp.path().join("Campaign.md");
        let original = fs::read_to_string(&file).unwrap();
        let linked = "  splat_dndbeyond_campaign_id: '42'\n  splat_dndbeyond_campaign_name: Winter # guests\n";
        let clear = linked.replace("'42'", "null").replace("Winter", "null");
        let text = original
            .replace("splat_dndbeyond_campaign_id: null\n", "")
            .replace(
                "splat_dndbeyond_campaign_name: null\n",
                &format!("splat_payload:\n{linked}  note: Friday\n"),
            );
        fs::write(&file, &text).unwrap();
        let copy = tempfile::tempdir().unwrap();
        let other = copy.path().join("Campaign.md");
        fs::copy(&file, &other).unwrap();
        let guard = note_text("Ford Guard", "creature", None);
        let creature = copy.path().join("Ford Guard.md");
        let wolf = copy.path().join("Wolf.md");
        let local = note_text("Grey Fang", "creature", None);
        fs::write(&wolf, &local).unwrap();
        let outside = Uuid::new_v4();
        let package =
            format!("| enemies | 1 | [[Wolf\\|Wolf]] %% splat id={outside} %% | | | keep |");
        fs::write(&creature, &guard).unwrap();
        let fight = copy.path().join("Bridge.md");
        let bad = "| enemies | 2d4 | [[Ford Guard]] | | | Ask [[Ford Guard]] |";
        let good = "| enemies | 2 | [[Ford Guard\\|the sentry]] | | HP +5 | wait |";
        let roster = format!(
            "{}## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n{bad}\n{package}\n{good}\n",
            note_text("Bridge", "encounter", None)
        );
        fs::write(&fight, &roster).unwrap();
        let source = CampaignDocument::discover(copy.path()).unwrap().unwrap();
        assert_eq!(source.dndbeyond_campaign_id.as_deref(), Some("42"));
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        let original = CampaignDocument::discover(temp.path()).unwrap().unwrap();
        campaigns.open_for_test(&original);
        campaigns.set_form_path(&source.path.to_string_lossy());
        campaigns.set_form_name("Copy");
        campaigns.inspect_folder(&Default::default());
        campaigns.wait_for_folder();
        campaigns.commit_form();
        campaigns.register_copy();
        let id = campaigns.active_id().unwrap();
        assert_ne!(id, original.id, "{:?}", campaigns.error());
        let copied = note_id(&fs::read_to_string(&creature).unwrap()).unwrap();
        assert_ne!(Some(copied), note_id(&guard));
        let redirected = good.replace(
            "[[Ford Guard\\|the sentry]]",
            &format!("[[{copied}\\|the sentry]] %% splat id={copied} %%"),
        );
        let saved_fight = fs::read_to_string(&fight).unwrap();
        assert!(
            saved_fight.ends_with(&format!("{bad}\n{package}\n{redirected}\n")),
            "{saved_fight}"
        );
        let saved = fs::read_to_string(&other).unwrap();
        assert!(
            saved.contains(&format!("splat_payload:\n{clear}  note: Friday\n")),
            "{saved}"
        );
        assert!(
            Entry::parse("Campaign.md", &saved)
                .unwrap()
                .flags
                .is_empty()
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        let undo = campaigns.acts.of(id).unwrap().id;
        assert_eq!(
            crate::design::acts::undo(&mut campaigns, |c| &mut c.acts, undo),
            None
        );
        assert_eq!(fs::read_to_string(&other).unwrap(), text);
        assert_eq!(fs::read_to_string(&fight).unwrap(), roster);
        assert_eq!(fs::read_to_string(&creature).unwrap(), guard);
        assert_eq!(fs::read_to_string(&wolf).unwrap(), local);
        let before = CampaignDocument::load(&campaign).unwrap().campaign;
        CampaignDocument::save_metadata(&campaign, Some(&before)).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            text.replace(linked, &clear)
        );
    }

    #[test]
    fn campaign_selection_save_preserves_notes() {
        let (temp, campaign) = temp_campaign(campaign);
        let mut doc = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(doc.selections.len(), 1);
        doc.save().unwrap();
        let original_choices = doc.selections;
        let saved = fs::read_to_string(temp.path().join("Campaign.md")).unwrap();
        assert_eq!(Entry::parse("Campaign.md", &saved).unwrap().id, campaign.id);
        let edited = saved.replacen(
            "## Packages",
            "## Packages\n\n- [x]\n* [X]é\n+ [ ] Missing package\n\n~~~\n- [x] Example\n~~~",
            1,
        );
        let path = temp.path().join("Campaign.md");
        fs::write(&path, &edited).unwrap();
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let entry = &catalogue.entries[&campaign.id].entry;
        assert_eq!(
            entry
                .flags
                .iter()
                .map(|flag| edited.lines().nth(flag.line - 1))
                .collect::<Vec<_>>(),
            [Some("- [x]"), Some("* [X]é"), Some("+ [ ] Missing package")]
        );
        assert_eq!(
            CampaignDocument::load(&campaign).unwrap().selections,
            original_choices
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }

    #[test]
    fn a_task_without_an_id_is_the_choice_of_the_one_package_with_its_name() {
        let (_temp, campaign) = temp_campaign(campaign);
        let path = campaign.path.join("Campaign.md");
        let text = fs::read_to_string(&path).unwrap();
        let head = text.split_once("## Packages").unwrap().0;
        let folders = tempfile::tempdir().unwrap();
        let modules = [("guide", 0xabc2), ("other", 0xabc3)].map(|(namespace, id)| {
            let folder = folders.path().join(namespace);
            let id = Uuid::from_u128(id);
            write_package(&folder, namespace, "Guide", "dnd2024:package", id);
            crate::library::local_module(&folder).unwrap()
        });
        let guide = modules[0].id;
        let named = "- [x] Guide\n";
        let off = format!("{named}- [ ] Guide ^{guide}\n");
        let on = format!("{named}- [x] Guide ^{guide}\n");
        for (tasks, modules, chosen) in [
            (named, &modules[..1], Some(guide)),
            (named, &modules[..], None),
            (&off, &modules[..1], None),
            (&on, &modules[..1], Some(guide)),
        ] {
            fs::write(&path, format!("{head}## Packages\n\n{tasks}")).unwrap();
            let before = content::work::folders_walked();
            let (document, _) = Catalogue::load_with_document(modules, &campaign).unwrap();
            let walked = content::work::folders_walked() - before;
            assert_eq!(walked, modules.len() + 1, "each folder is read once");
            let ids: Vec<_> = document.selections.iter().map(|s| s.package.id).collect();
            assert_eq!(ids, chosen.map(Some).into_iter().collect::<Vec<_>>());
            // An act changes the task that the page reads.
            if tasks.contains('^') {
                let names = PackageNames::read(registered(modules));
                let package = (Some(guide), "Guide");
                let act = document.take(package, Take::All, &names.known, &names);
                let all = tasks.replace("[ ]", "[x]");
                assert_eq!(act.unwrap().text, format!("{head}## Packages\n\n{all}"));
            }
        }

        // The name can be either package. The task with the name stays, and the chosen package
        // gets a task with its ID.
        let named = "- [x] Guide\n  - Only:   [[Goblin]]\n";
        let before = format!("{head}## Packages\n\n{named}");
        fs::write(&path, &before).unwrap();
        let mut campaigns = Campaigns::at(folders.path().join("settings.json"));
        for module in &modules {
            campaigns.register_module(module.clone()).unwrap();
        }
        campaigns.open_for_test(&campaign);
        let after = format!("{before}- [x] Guide ^{}\n", modules[1].id);
        let act = campaigns.choose_in_campaign(campaign.id, modules[1].id, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), after);
        act.unwrap().undo().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        // The Packages page.
        let (document, catalogue) = Catalogue::load_with_document(&modules, &campaign).unwrap();
        assert!(document.selections.is_empty());
        let package = (Some(modules[1].id), "Guide");
        let act = document
            .take(
                package,
                Take::All,
                catalogue.links(),
                &catalogue.package_names(),
            )
            .unwrap();
        assert_eq!(act.text, after);
        act.undo().unwrap();
    }

    /// Packages and the encounters, the Library, and Lookup.
    #[test]
    fn every_page_gives_a_task_without_an_id_the_same_package() {
        let (_temp, campaign) = temp_campaign(campaign);
        let path = campaign.path.join("Campaign.md");
        let text = fs::read_to_string(&path).unwrap();
        let head = text.split_once("## Packages").unwrap().0;
        let folders = tempfile::tempdir().unwrap();
        let modules = [("guide", 0xabc2), ("other", 0xabc3)].map(|(namespace, id)| {
            let folder = folders.path().join(namespace);
            let id = Uuid::from_u128(id);
            write_package(&folder, namespace, "Guide", "dnd2024:package", id);
            write_creature(&folder, &format!("{namespace} wolf"), "dnd2024:package");
            crate::library::local_module(&folder).unwrap()
        });
        let wolves = modules.clone().map(|module| {
            let folder = content::read_folder(&module.path).unwrap();
            let mut entries = folder.entries.iter();
            entries.find(|entry| entry.kind == "creature").unwrap().id
        });
        let away = modules[0].path.join("Package.md");
        let good = fs::read_to_string(&away).unwrap();
        let named = "- [x] Guide\n";
        for (tasks, fault, modules, used) in [
            (named, "", &modules[1..], &wolves[1..]),
            (named, "", &modules[..], &wolves[..0]),
            (named, "broken", &modules[..], &wolves[..0]),
            (named, "two files", &modules[..], &wolves[..0]),
            (named, "away", &modules[..], &wolves[..0]),
        ] {
            fs::write(&path, format!("{head}## Packages\n\n{tasks}")).unwrap();
            let copy = away.with_file_name("Package (conflict).md");
            match fault {
                "broken" => fs::write(&away, "---\nsplat_id: [\n---\n").unwrap(),
                "two files" => {
                    fs::write(&away, &good).unwrap();
                    fs::write(&copy, &good).unwrap();
                }
                "away" => {
                    fs::rename(&modules[0].path, folders.path().join("gone")).unwrap();
                }
                _ => {}
            }
            let (document, catalogue) = Catalogue::load_with_document(modules, &campaign).unwrap();
            let packages = catalogue.closure(&document.selections, campaign.id).direct;
            let library = crate::library::load_all(modules, Some(&campaign)).unwrap();
            let library = library.chosen.unwrap();
            let index = crate::lookup::ContentIndex::load(modules, Some(&campaign)).unwrap();
            let lookup = index.items.iter().filter(|item| index.usable_in_play(item));
            let lookup: BTreeSet<_> = lookup.map(|item| item.entry.id).collect();
            for (page, has) in [
                ("Packages", wolves.map(|wolf| packages.contains(&wolf))),
                ("Library", wolves.map(|wolf| library.contains(&wolf))),
                ("Lookup", wolves.map(|wolf| lookup.contains(&wolf))),
            ] {
                let wanted = wolves.map(|wolf| used.contains(&wolf));
                assert_eq!(has, wanted, "{page}, {tasks:?}, {fault}");
            }
        }
    }

    #[test]
    fn a_built_in_that_names_itself_copies_and_the_copy_names_the_copy() {
        let catalogue = Catalogue::load(&[], None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        for key in [
            "creatures/werewolf",
            "creatures/werebear",
            "creatures/ochre_jelly",
            "creatures/shadow",
            "spells/foresight",
        ] {
            let key = format!("dnd2024:{key}");
            let indexed = catalogue
                .entries
                .values()
                .find(|e| e.entry.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("{key} is built in"));
            let name = &indexed.entry.name;
            let source = standalone(
                indexed.entry.clone(),
                catalogue.text_of(indexed.entry.id).unwrap(),
            );
            let plan = CopyPlan::prepare(
                &source,
                temp.path(),
                None,
                &format!("{name} copy"),
                &catalogue,
            )
            .unwrap_or_else(|e| panic!("{name}: {e}"));
            let copy = Entry::parse(&plan.relative, &plan.text).unwrap();
            assert_ne!(copy.id, indexed.entry.id);
            let own_key = indexed.entry.key.clone().unwrap();
            let references = content::required_references(&copy).or_stop().unwrap();
            assert!(
                !references.contains(&Reference::Key(own_key))
                    && !references.contains(&Reference::Id(indexed.entry.id)),
                "{name} still refers to the original"
            );
        }
    }

    #[test]
    fn independent_copy_keeps_original_and_blocks_private_transitive_dependencies() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("module");
        fs::create_dir(&dest).unwrap();
        let private_owner = Uuid::new_v4();
        let module = Uuid::new_v4();
        let mut cat = Catalogue::default();
        let private = entry("Secret rule", "rule");
        let private_id = private.id;
        cat.insert(private, private_owner, true).unwrap();
        let mut shared = entry("Shared rule", "rule");
        let shared_id = shared.id;
        require(&mut shared, private_id);
        cat.insert(shared, module, false).unwrap();
        let mut original = entry("Original", "creature");
        require(&mut original, shared_id);
        let text = note_text("Original", "creature", None);
        let source = standalone(original.clone(), text);
        let error = CopyPlan::prepare(&source, &dest, None, "Copy", &cat)
            .err()
            .unwrap();
        assert!(error.contains("rule has no readable file"), "{error}");
        let text = note_text("Original", "creature", None);
        let original = Entry::parse("Original.md", &text).unwrap();
        let source = standalone(original.clone(), text);
        cat.errors.push("Unrelated invalid note".into());
        let plan = CopyPlan::prepare(&source, &dest, None, "Copy", &cat).unwrap();
        let copy = plan.save_act().unwrap().0;
        assert_ne!(copy.id, original.id);
        assert!(copy.key.is_none());
        assert_eq!(
            copy.fields["splat_origin"]["id"].as_str(),
            Some(original.id.to_string().as_str())
        );
        assert!(
            content::validate(&[copy]).errors.is_empty(),
            "Copy provenance is optional"
        );
        assert!(plan.save_act().is_err());
    }

    #[test]
    fn private_character_pulls_shared_rules_without_explicit_package_selection() {
        let mut cat = Catalogue::build(&[], None, &[]).unwrap();
        let campaign = Uuid::new_v4();
        let spell = cat
            .resolve(&Reference::Key("dnd2024:spells/fire_bolt".into()))
            .unwrap();
        let mut character = entry("Imported character", "creature");
        require(&mut character, spell);
        cat.insert(character, campaign, true).unwrap();
        let closure = cat.closure(&[], campaign);
        assert!(closure.errors.is_empty(), "{:?}", closure.errors);
        assert!(closure.required.contains_key(&spell));
        assert!(!cat.entries[&spell].private);
        assert_eq!(cat.entries[&spell].owner, builtin_manifest().id);
    }
    fn write_package(folder: &Path, namespace: &str, name: &str, requires: &str, id: Uuid) {
        fs::create_dir(folder).unwrap();
        fs::write(
            folder.join("Package.md"),
            fixture(&format!("splat_id: \"{id}\"\nsplat_kind: \"package\"\nsplat_key: \"{namespace}:package\"\nsplat_name: \"{name}\"\nsplat_namespace: \"{namespace}\"\nsplat_requires:\n  - key: \"{requires}\"\n")),
        )
        .unwrap();
    }
    fn write_creature(folder: &Path, name: &str, requires: &str) {
        let requires = format!("---\nsplat_requires: [\"{requires}\"]\n");
        let text = note_text(name, "creature", None).replacen("---\n", &requires, 1);
        fs::write(folder.join(format!("{name}.md")), text).unwrap();
    }

    #[test]
    fn iter_2_c_missing_member_names_its_owner_and_retained_name() {
        let owner = Uuid::new_v4();
        let missing = Uuid::new_v4();
        for (link, name) in [(Some("[[Scout]]"), Some("Scout")), (None, None)] {
            let mut cat = Catalogue::default();
            let mut group = entry("Lost Patrol", "encounter_group");
            group.fields.insert(
                "splat_encounter_group".into(),
                serde_yaml_ng::from_str::<Value>(&format!(
                    "members: [{{creature: {{id: {missing}{}}}}}]",
                    link.map_or(String::new(), |link| format!(", link: '{link}'"))
                ))
                .unwrap(),
            );
            cat.insert(group, owner, true).unwrap();
            let closure = cat.closure(&[], owner);
            assert_eq!(
                closure.errors,
                [name.map_or_else(
                    || "Lost Patrol needs an entry that cannot be found.".to_owned(),
                    |name| format!("Lost Patrol needs {name}, which was deleted.")
                )]
            );
        }
    }

    #[test]
    fn a_missing_package_names_each_affected_roster_among_all_its_peers() {
        let (dir, campaign) = temp_campaign(campaign);
        let missing = Uuid::new_v4();
        let other = Uuid::new_v4();
        for (folder, id) in [("West", missing), ("East", missing), ("North", other)] {
            let root = dir.path().join(folder);
            fs::create_dir(&root).unwrap();
            let group = format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Pack\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [[{id}]] | | | |\n",
                Uuid::new_v4()
            );
            fs::write(root.join("Pack.md"), group).unwrap();
        }
        let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
        let closure = cat.closure(&[], campaign.id);
        let needs = |id| {
            closure
                .needs_missing(
                    &cat,
                    &Selection::Selected {
                        entries: vec![EntryRef::id(id)],
                    },
                )
                .unwrap()
        };
        assert_eq!(needs(missing), "Pack · East, Pack · West need its entries.");
        assert_eq!(needs(other), "Pack · North needs its entries.");
        assert!(
            closure
                .errors
                .iter()
                .any(|why| why.starts_with("Pack · East, Pack · West need "))
        );
    }

    #[test]
    fn each_missing_package_and_entry_is_one_issue() {
        let temp = tempfile::tempdir().unwrap();
        let book = temp.path().join("Monster Manual");
        let id = Uuid::new_v4();
        write_package(&book, "book", "Monster Manual", "phb:package", id);
        write_creature(&book, "Arch-hag", "phb:spells/plane_shift");
        write_creature(&book, "Blue Slaad", "phb:spells/wish");
        write_creature(&book, "Cambion", "phb:spells/plane_shift");
        for name in ["Devil", "Elf", "Fiend", "Ghoul"] {
            write_creature(&book, name, "book:spells/lost");
        }
        let modules = [Module {
            id,
            name: "Monster Manual".into(),
            path: book,
        }];
        let issues = || {
            Catalogue::load(&modules, None)
                .unwrap()
                .closure(&[PackageSelection::all(None, id)], Uuid::new_v4())
                .errors
        };
        let lost = "Devil, Elf, Fiend and 1 more need an entry that cannot be found.";
        assert_eq!(issues(), ["Package not found: phb", lost]);
        let catalogue = Catalogue::load(&modules, None).unwrap();
        let reference = |key: &str| EntryRef {
            id: None,
            key: Some(key.into()),
            link: None,
        };
        assert_eq!(
            catalogue
                .missing_package_of(&reference("phb:spells/wish"))
                .as_deref(),
            Some("phb")
        );
        assert_eq!(
            catalogue.missing_package_of(&reference("book:spells/lost")),
            None
        );
    }

    #[test]
    fn the_campaign_package_is_private_and_listed_with_the_packages() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let package = campaign_package::package_id(id);
        let folder = root.path().join("Campaign Package/Rules");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            root.path().join("Campaign.md"),
            fixture(&format!("splat_id: {id}\nsplat_kind: campaign\nsplat_name: Test\nsplat_namespace: test_campaign\n")),
        )
        .unwrap();
        fs::write(
            root.path().join("Campaign Package/Package.md"),
            fixture(&format!("splat_id: {package}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: test_campaign_package\n")),
        )
        .unwrap();
        let rule = Uuid::new_v4();
        fs::write(
            folder.join("Rule.md"),
            fixture(&format!(
                "splat_id: {rule}\nsplat_kind: rule\nsplat_name: Rule\nsplat_rule: {{}}\n"
            )),
        )
        .unwrap();
        let discovered = CampaignDocument::discover(root.path()).unwrap().unwrap();
        assert_eq!(discovered.id, id);
        let catalogue = Catalogue::load(&[], Some(&discovered)).unwrap();
        assert!(catalogue.errors.is_empty(), "{:?}", catalogue.errors);
        let entry = &catalogue.entries[&rule];
        assert!(entry.private);
        assert_eq!(entry.owner, package);
        assert_eq!(catalogue.package_name(package), "Campaign Package");
    }

    #[test]
    fn a_partial_selection_can_route_to_what_its_entries_require() {
        let root = tempfile::tempdir().unwrap();
        let (campaign_root, folder) = (root.path().join("campaign"), root.path().join("package"));
        fs::create_dir_all(&campaign_root).unwrap();
        fs::create_dir_all(&folder).unwrap();
        let (campaign, package, chosen, needed, other) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        fs::write(
            folder.join("Package.md"),
            fixture(&format!(
                "splat_id: {package}\nsplat_kind: package\nsplat_name: P\nsplat_namespace: p\naliases: [Guide]\n"
            )),
        )
        .unwrap();
        let item = |id: Uuid, name: &str, extra: &str| {
            fs::write(
                folder.join(format!("{name}.md")),
                fixture(&format!("splat_id: {id}\nsplat_kind: item\nsplat_name: {name}\nsplat_item:\n  category: gear\n{extra}")),
            )
            .unwrap();
        };
        item(
            chosen,
            "Chosen",
            &format!("splat_requires:\n- id: {needed}\n"),
        );
        item(needed, "Needed", "splat_dndbeyond_ids:\n- item:needed\n");
        item(other, "Other", "splat_dndbeyond_ids:\n- item:other\n");
        fs::write(
            campaign_root.join("Campaign.md"),
            fixture(&format!("splat_id: {campaign}\nsplat_kind: campaign\nsplat_name: C\nsplat_namespace: c\nsplat_packages:\n- package:\n    id: {package}\n  selection:\n    mode: selected\n    entries:\n    - id: {chosen}\n")),
        )
        .unwrap();
        let modules = [Module {
            id: package,
            name: "P".into(),
            path: folder,
        }];
        let routes = |modules: &[Module]| destinations(&campaign_root, campaign, modules).unwrap();
        let enabled = routes(&modules);
        assert!(enabled.lists("item:needed"));
        assert!(!enabled.lists("item:other"));

        // The sheet uses a definition in P. Only a known change of choice can bring it back.
        use campaign_package::{Move, apply, check};
        let mut sheet = crate::test_support::sheets::sample_sheet();
        sheet.inventory[0].definition["definitionKey"] = "needed".into();
        sheet
            .save_campaign_copy_to(&campaign_root, &enabled)
            .unwrap();
        let sheets = [sheet];
        let manifest = campaign_root.join("Campaign.md");
        let words = fs::read_to_string(&manifest).unwrap();
        let head = words.split_once("## Packages").unwrap().0;
        let choose = |tasks: &str| {
            fs::write(&manifest, format!("{head}## Packages\n\n{tasks}\n")).unwrap();
        };
        let review = |to: &campaign_package::Destinations| {
            let rows = check(&campaign_root, to, &sheets).unwrap();
            rows.into_iter().find(|row| row.key == "item:needed")
        };
        choose("- [ ] P");
        let back = review(&routes(&[])).unwrap();
        assert_eq!(back.change, Move::ToCampaign);
        assert_eq!(back.blocked, None);
        // An unrelated missing name or a task that cannot override an ID does not stop the move.
        choose("- [x] Other");
        assert_eq!(review(&routes(&modules)).as_ref(), Some(&back));
        choose(&format!("- [x] P\n- [ ] P ^{package}"));
        assert_eq!(review(&routes(&[])).as_ref(), Some(&back));

        let file = campaign_root.join("Campaign Package/Package.md");
        let before = fs::read(&file).unwrap();
        let held = |modules: &[Module], why: &str| {
            let words = fs::read(&manifest).ok();
            let to = routes(modules);
            let row = review(&to).unwrap();
            assert_eq!(
                row.change,
                Move::Unknown,
                "{why} cannot prove a change of choice"
            );
            assert!(
                row.blocked
                    .as_deref()
                    .is_some_and(|text| text.contains(why)),
                "{row:?}"
            );
            let applied = apply(&campaign_root, &to, &sheets, std::slice::from_ref(&back));
            assert_eq!(applied.done(), 0);
            assert_eq!(applied.lines()[0].outcome, campaign_package::Outcome::Stale);
            assert_eq!(fs::read(&file).unwrap(), before);
            assert_eq!(fs::read(&manifest).ok(), words);
        };
        choose("- [x] P");
        held(&[], "“P”");
        let second = Module {
            id: Uuid::new_v4(),
            name: "P".into(),
            path: root.path().join("away"),
        };
        held(&[modules[0].clone(), second], "“P”");

        fs::remove_file(&manifest).unwrap();
        held(&modules, "Campaign.md");
        let old = campaign_root.join("Old");
        fs::create_dir(&old).unwrap();
        fs::write(
            old.join("Campaign.md"),
            note_text("Old", "campaign", Some("old")),
        )
        .unwrap();
        held(&modules, "Campaign.md with this campaign’s ID");
        choose("- [x] P");
        assert!(review(&routes(&modules)).is_none());

        // Settings knows P, but only its own file can say whether Guide is an alias.
        choose("- [x] Guide");
        assert!(routes(&modules).lists("item:needed"));
        assert!(review(&routes(&modules)).is_none());
        let folder = &modules[0].path;
        let away = root.path().join("away");
        fs::rename(folder, &away).unwrap();
        held(&modules, "“Guide”");
        // Another registered match does not rule out the absent package.
        let guide =
            crate::library::create_module(&root.path().join("guide"), "Guide", "guide").unwrap();
        held(
            &[modules[0].clone(), guide],
            "add package IDs in Campaign.md for “Guide”",
        );
        choose("- [x] P");
        held(&modules, "“P”");
        choose(&format!("- [x] Guide\n- [x] P ^{package}"));
        assert!(review(&routes(&modules)).is_none());
        choose(&format!("- [x] Guide\n- [ ] P ^{package}"));
        assert_eq!(review(&routes(&modules)).as_ref(), Some(&back));
        fs::rename(&away, folder).unwrap();
        choose("- [x] Guide");
        let path = folder.join("Package.md");
        let readable = fs::read(&path).unwrap();
        fs::write(&path, "---\nsplat_id: [\n---\n").unwrap();
        held(&modules, "“Guide”");
        fs::write(&path, &readable).unwrap();
        assert!(review(&routes(&modules)).is_none());

        // The X or the underscores can belong to the name, even after a paste or a bad ID.
        let rename = |name: &str| {
            fs::write(
                &path,
                fixture(&format!(
                    "splat_id: {package}\nsplat_kind: package\nsplat_name: \"{name}\"\nsplat_namespace: p\n"
                )),
            )
            .unwrap();
            [crate::library::local_module(folder).unwrap()]
        };
        let books = rename("X Marks the Spot");
        choose(&format!("- [ ]X Marks _the_ Spot ^{package}"));
        assert_eq!(review(&routes(&books)).as_ref(), Some(&back));
        let line = head.lines().count() + 3;
        for (title, task) in [
            ("X Marks the Spot", "- [x] X Marks the Spot ^bad"),
            ("X Marks the Spot", "- [x] _X_ Marks the Spot"),
            ("X Marks the Spot", "- [x] X Marks _the_ Spot"),
            ("X Marks the Spot", "- **[x]** _X_ Marks the Spot"),
            ("_Q_", "- [x] **- [x] _Q_**"),
            ("Field Guide", "- [x] **x Field _Guide_**"),
            ("Field Guide", "- **[x]**Field _Guide_"),
            ("Field Guide", "- [x] [x]Field _Guide_"),
            ("Field Guide", "- **[x]**_Field_ Guide"),
            ("Field Guide Book", "- [x] Field _Guide_ Book"),
            ("Field Guide: Book", "- [x] Field _Guide_: Book"),
        ] {
            choose(task);
            held(&rename(title), &format!("Campaign.md, line {line}."));
        }
        fs::write(&path, readable).unwrap();

        // A bad task is not a decision to give up its package.
        let other = crate::library::create_module(&root.path().join("other"), "Q", "q").unwrap();
        let q = other.id;
        let both = [modules[0].clone(), other];
        for tasks in [
            "- [x] **[x]** **P**".to_owned(),
            "- [x] _**[x]** **P**_".to_owned(),
            "- [x] ***[x]* *P***".to_owned(),
            "- _**[x]** **P**_".to_owned(),
            "- [x] *[ ]* *P*".to_owned(),
            "- [x] **x** **P**".to_owned(),
            "- [x] **-** **P**".to_owned(),
            "- [x] ***x Guide***".to_owned(),
            "- [x] **x P**".to_owned(),
            "- [x] **- P**".to_owned(),
            "- [x] **x _Guide_**".to_owned(),
            "- [x] **- P** ^bad".to_owned(),
            "- [x] x **P**".to_owned(),
            "- [x] **P** ^bad".to_owned(),
            "- [x]x[P](P.md)".to_owned(),
            "- [x] [ ] - P".to_owned(),
            "- [x] [ ]P".to_owned(),
            "- [x] [ ] **P**".to_owned(),
            "- [x]x **P**".to_owned(),
            "- [x]x`Guide`".to_owned(),
            "- [x] [Homebrew]: [P](P.md)".to_owned(),
            "- [x] [P] (P.md)".to_owned(),
            "- [ ]x **P**".to_owned(),
            "- [ ]X `Guide`".to_owned(),
            "- [x] [Homebrew] [P](P.md)".to_owned(),
            "- [x] [P]P.md)".to_owned(),
            "- [x] [P](P.md".to_owned(),
            "- [x] [P](P.md).".to_owned(),
            "- [x] [P](P.md) core rules".to_owned(),
            format!("- x[ ] P ^{package}"),
            format!("- [ ]X Q ^{package}"),
            "- X[ ] [[Guide|Q]]".to_owned(),
            "- [ ]x Guide".to_owned(),
            "- [x] `P`".to_owned(),
            "- `[x] Guide`".to_owned(),
            "- [x] **P".to_owned(),
            "- [x] Guide**".to_owned(),
            "- [x] **P*".to_owned(),
            "- [x] P ^not-a-uuid".to_owned(),
            "- [?] P".to_owned(),
            "- [x ] P".to_owned(),
            "- [ x] P".to_owned(),
            "- [x]] P".to_owned(),
            "- [x]] [[P]]".to_owned(),
            "- [[x] P".to_owned(),
            "- [[x] [[P]]".to_owned(),
            "- [[x] [[Guide]]".to_owned(),
            "- [[x] [[P]] ^bad".to_owned(),
            "- [[x] [[Guide|Shown]]".to_owned(),
            "- [[x]] P".to_owned(),
            "- [[x]] [[Guide]]".to_owned(),
            "- [x]] Old name ^bad".to_owned(),
            format!("- [x]] Old name ^{package}"),
            "- [x ] P ^bad".to_owned(),
            "- x] P".to_owned(),
            format!("- [x] **Q ^{package}**"),
            "- x[] P".to_owned(),
            "-[ x] P".to_owned(),
            r"\- \[x\] P".to_owned(),
            "- [x] - P".to_owned(),
            "- **[x] P**".to_owned(),
            "- **[x]** P".to_owned(),
            "- [x] **P**".to_owned(),
            "- [x] [P](P.md)".to_owned(),
            "- [x] [Guide](splat:p)".to_owned(),
            "- **[x] P**  ".to_owned(),
            "**- [x] P**".to_owned(),
            "- [x] **_P_**".to_owned(),
            "- *[x]* *P*".to_owned(),
            "- [x] ==Guide==".to_owned(),
            "- [x] [x] P".to_owned(),
            format!("- [x] ^{package}"),
            "- ~~[x] P~~".to_owned(),
            "- __[X] [[Guide|Shown]]__".to_owned(),
            format!("- **[x] Q ^{package}**"),
            "- [x [[Guide]]".to_owned(),
            "- [ x [[Guide]]".to_owned(),
            "- [x]P".to_owned(),
            // A checked box can still have a broken link or a damaged separator.
            "- [x] [[P]".to_owned(),
            "- [x] [Guide]]".to_owned(),
            "- [x] ] P".to_owned(),
            "- [x] [[Guide|Shown]".to_owned(),
            "- [x] [[P]]]".to_owned(),
            "- [x] [[P]]~".to_owned(),
            r"- [x]\ P".to_owned(),
            "- [x]x P".to_owned(),
            "* [X]é Guide".to_owned(),
            "- [x]$ [[Guide]]".to_owned(),
            "- [x]~P".to_owned(),
            // A second mark or an escaped box is still a damaged choice.
            "- - [x] P".to_owned(),
            "[- [x] P".to_owned(),
            "-[ [x] [[Guide]]".to_owned(),
            "- .[x] P".to_owned(),
            r"- \[x] P".to_owned(),
            r"- \[x\] [[Guide]]".to_owned(),
            "- a[X] [[P]]".to_owned(),
            "- – [X] Guide".to_owned(),
            ". [x] P".to_owned(),
            "1. [x] [[Guide]]".to_owned(),
            "> - [x] P".to_owned(),
            format!("> - [x] Old label ^{package}"),
            format!("1) [X] Q ^{package}"),
            format!(". [x] Q ^{package}"),
            "-[x] P".to_owned(),
            "*\t[X] Guide".to_owned(),
            "[x] P".to_owned(),
            "[X] [[Guide]]".to_owned(),
            format!("[x] Old name ^{package}"),
            "- (x) P".to_owned(),
            "- {x} P".to_owned(),
            "* (X) [[Guide]]".to_owned(),
            "+ {X} Guide".to_owned(),
            "- [x] P^bad".to_owned(),
            format!("- [x] P {package}"),
            format!("- [x] Old name {package}"),
            format!("- [x] [[Guide]] {package}"),
            format!("- [x] P^{package}"),
            format!("- [x] Old name^{package}"),
            "- [x P".to_owned(),
            "- [[Guide]]".to_owned(),
            "- [?] Q\n- [?] P".to_owned(),
            "- [x]".to_owned(),
            format!("- [ ] P ^{package}\n- [x] P ^{package}"),
            format!("- [?] Old name ^{package}"),
            format!("- [x] Q ^{q}\n- [?] Guide"),
            format!("- [x] P ^{package}\n  - Only: [[unclosed"),
            // A valid link can still be missing or in another package.
            format!("- [x] P ^{package}\n  - Only: [[Neded]]"),
            "- [x] Guide\n  - Only: [[Other]], [[Neded]]".to_owned(),
            format!("- [x] P ^{package}\n  - Only: [[{q}]]"),
            format!("- [x] P ^{package}\n  - Only: [[{}]]", Uuid::new_v4()),
            "- [x] P\n  - Only: [No such item](splat:p:items/lost)".to_owned(),
        ] {
            choose(&tasks);
            let line = head.lines().count() + 2 + tasks.lines().count();
            held(&both, &format!("Campaign.md, line {line}."));
        }
        choose("- [x] Guide ^damaged");
        held(&[], "Campaign.md, line");
        choose(&format!("- [ ] P ^{package}\n- [?] Guide"));
        assert_eq!(review(&routes(&[])).as_ref(), Some(&back));
        for tasks in [
            "- [ ] P ^damaged".to_owned(),
            format!("- [ ] P ^{package}\n  - Only: [[unclosed"),
            format!("- [ ] P ^{package}\n  - Only: [[Neded]]"),
            format!("- [x] P ^{package}\n  - Only: [[Other]]"),
            format!("- [x] P ^{package}\n  - Only:"),
            format!("- [x] P ^{package}\n  - Only: [[Other]]\n- [x] Q ^{q}\n  - Only: [[Neded]]"),
            format!("- [x] Guide\n  - Only: [[Neded]]\n- [ ] P ^{package}"),
            "- [?] Q".to_owned(),
            "- [x] Unrelated ^bad".to_owned(),
            "- [x ] Q".to_owned(),
            "- x] Q".to_owned(),
            "- [x [[Q]]".to_owned(),
            "- [?] [[Q|P]]".to_owned(),
            "- [?] [[Q|[P] guide]]".to_owned(),
            format!("- [[x] [[P]] ^{q}"),
            "- [?] [[Unrelated]]".to_owned(),
            "- [x] [[Unrelated]]".to_owned(),
            "- [x] [[Q|[P] guide]]".to_owned(),
            "- [ ] [[P]".to_owned(),
            r"- [x]\ Q".to_owned(),
            "- [x]$ [[Q]]".to_owned(),
            format!("- [x] [[P] ^{q}"),
            format!(r"- [x]\ P ^{q}"),
            format!("- [ ] P ^{package}\n- [x] [[Guide]"),
            "- See [[Notes]]".to_owned(),
            "- See [[P]]".to_owned(),
            "- [[Notes]] today".to_owned(),
            "- **See** [Notes](P)".to_owned(),
            "- See [x](P)".to_owned(),
            "- See [x] P".to_owned(),
            "- [x] [Homebrew] Monsters".to_owned(),
            "- [x] Import [Tome](url)".to_owned(),
            "- Read [P](P.md).".to_owned(),
            "- [x] Import [P](P.md".to_owned(),
            "- [x] [Homebrew] Monsters [II]".to_owned(),
            "- [x] [Homebrew] See [Tome](url).".to_owned(),
            "- [x] [Homebrew] See [Tome](url)".to_owned(),
            "- [x] [Homebrew] Monsters (2014)".to_owned(),
            "- [x] [Homebrew] [DM] Monsters".to_owned(),
            "- [x] **[x]** **[[Q|P]]**".to_owned(),
            "- [x] _**[x]** **[[Q|P]]**_".to_owned(),
            "- [x] [[Q|P]]*".to_owned(),
            "- [x] **x** **[[Q|P]]**".to_owned(),
            "- [x] ***- [[Q|P]]***".to_owned(),
            "- [x] **x [[Q|P]]**".to_owned(),
            "- [x] **- [[Q|P]]**".to_owned(),
            "- [x] x **[[Q|P]]**".to_owned(),
            "- [x] [ ] - [[Q|P]]".to_owned(),
            "- [ ] - [x] P".to_owned(),
            "- [x] [ ]Q".to_owned(),
            "- [x] [ ] **[[Q|P]]**".to_owned(),
            "- [x]X `[[Q|P]]`".to_owned(),
            "- [x] [Homebrew]: See [P](P.md)".to_owned(),
            format!("- [x] [P] (P.md) ^{q}"),
            "- [ ] [Homebrew] [P](P.md)".to_owned(),
            "- [ ]x **Q**".to_owned(),
            "- [ ]x `[[Q|P]]`".to_owned(),
            format!("- [ ]x `Guide` ^{q}"),
            format!("- [x] [Homebrew] [P](P.md) ^{q}"),
            format!("- [x] [P]P.md) ^{q}"),
            "- [ ] [P](P.md".to_owned(),
            format!("- [x] [P](P.md ^{q}"),
            format!("- [ ] P ^{package}\n- [x] [P](P.md)."),
            format!("- x[ ] Guide ^{q}"),
            format!("- [ ]x P ^{q}"),
            "- [ ]x [[Q|P]]".to_owned(),
            format!("- [ ] x P ^{package}"),
            format!("- `[ ] P` ^{package}"),
            "- [x] `[[Q|P]]`".to_owned(),
            "- [x] **Q".to_owned(),
            "- [ ] [P](P.md)".to_owned(),
            format!("- [x] [P](P.md) ^{q}"),
            "- [x] **_[[Q|P]]_**".to_owned(),
            "- ==[x] Q==  ".to_owned(),
            "- **[x] [[Q|P]]**".to_owned(),
            "- [x] **[[Q|P]]**".to_owned(),
            "- [x] [x] Q".to_owned(),
            format!("- [x] ^{q}"),
            "- [x] - [[Q|P]]".to_owned(),
            format!("- ~~[x] P ^{q}~~"),
            format!("- [x] **P ^{q}**"),
            format!("- - [ ] P ^{package}"),
            format!("- [ ] P ^{package}\n- **[x] Guide**"),
            "- See [[x]] today".to_owned(),
            "- - [ ] P".to_owned(),
            "- - [x] Q".to_owned(),
            r"- \[x\] [[Q|P]]".to_owned(),
            r"- \[ \] P".to_owned(),
            ". [x] Q".to_owned(),
            "2. [x] Q".to_owned(),
            "1. [x](P)".to_owned(),
            "> - [ ] P".to_owned(),
            format!("- .[x] P ^{q}"),
            format!("> - [x] P ^{q}"),
            format!("- [ ] P ^{package}\n- - [x] P"),
            format!("- [x]] P ^{q}"),
            format!("- [ ] P ^{package}\n- [[x] P"),
            "-[x] Q".to_owned(),
            "-[ ] P".to_owned(),
            "See -[x] P".to_owned(),
            "[x] Q".to_owned(),
            "- (x) Q".to_owned(),
            "- {x} [[Q]]".to_owned(),
            "- (one) P".to_owned(),
            "[ ] P".to_owned(),
            "See [x] P".to_owned(),
            "[x](P)".to_owned(),
            "## Notes\n[x] P".to_owned(),
            format!("- [ ] P ^{package}\n[x] Guide"),
            format!("- (x) P ^{q}"),
            "- [ ] P^bad".to_owned(),
            format!("- [x] P {q}"),
            format!("- [ ] P {package}"),
            format!("- [x] P^{q}"),
            format!("- [x] Q^{q}"),
            format!("- [ ] P ^{package}\n- [x ] Guide"),
            format!("- [ ] Q ^{q}\n- [x] Q ^{q}"),
            format!("- [?] P ^{q}\n- [ ] P ^{package}"),
        ] {
            choose(&tasks);
            assert_eq!(review(&routes(&both)).as_ref(), Some(&back), "{tasks}");
        }
        choose(&format!("- [x] P ^{package}\n- [x] Q ^damaged"));
        let active = routes(&both);
        assert!(active.lists("item:needed"));
        assert!(review(&active).is_none());
        choose(&format!("- [x] [[Old name] ^{package}"));
        assert!(review(&routes(&both)).is_none());

        // Q has the same label on a separate task with its own ID.
        choose(&format!(
            "- [x] Absent\n- [x] Guide\n  - Only: [[Neded]]\n- [x] Guide ^{q}\n  - Only: [[Other]]"
        ));
        let line = head.lines().count() + 5;
        held(
            &both,
            &format!("Campaign.md, line {line}. Check “[[Neded]]” under Only for “Guide”."),
        );

        // A real name can begin with a round tick.
        let book =
            crate::library::create_module(&root.path().join("round"), "(x) P", "round").unwrap();
        let books = [both[0].clone(), book];
        for task in ["- (x) P", "- [x] (x) P"] {
            choose(task);
            assert_eq!(review(&routes(&books)).as_ref(), Some(&back), "{task}");
        }

        // An exact name takes priority over a possible marker or emphasis.
        for (folder, name) in [
            ("bold", "**[x] P**"),
            ("name", "**P**"),
            ("dash", "- P"),
            ("title", "[Homebrew] P"),
            ("markdown", "[P](P.md)"),
            ("tagged", "[Homebrew] [P](P.md)"),
            ("initial", "X P"),
            ("pasted", "x **P**"),
            ("bulleted", "[ ] - P"),
            ("double", "[ ]P"),
            ("colon", "[Homebrew]: [P](P.md)"),
            ("space", "[P] (P.md)"),
            ("target", "[P]P.md)"),
            ("highlight", "==Guide=="),
            ("destination", "[P](P.md"),
            ("inline", "`Guide`"),
            ("italic", "*Guide*"),
            ("open", "**P"),
            ("early", "x[ ] P"),
            ("late", "[ ]x P"),
        ] {
            let literal =
                crate::library::create_module(&root.path().join(folder), name, folder).unwrap();
            let books = [both[0].clone(), literal];
            for task in [
                format!("- {name}"),
                format!("- [x] {name}"),
                format!("- [x] {name} ^bad"),
                format!("- [x] **{name}** ^bad"),
            ] {
                choose(&task);
                assert_eq!(review(&routes(&books)).as_ref(), Some(&back), "{task}");
            }
        }

        // The unavailable entry does not undo a valid direct choice or its requirements.
        for entry in ["Needed", "Chosen"] {
            choose(&format!(
                "- [x] P ^{package}\n  - Only: [[{entry}]], [[Neded]]"
            ));
            let to = routes(&both);
            assert!(to.lists("item:needed"));
            assert!(review(&to).is_none());
        }

        // A replaced folder can stop the catalogue from checking Chosen's requirements.
        #[cfg(unix)]
        {
            let path = root.path().join("linked");
            std::os::unix::fs::symlink(folder, &path).unwrap();
            let linked = [Module {
                path,
                ..modules[0].clone()
            }];
            choose(&format!("- [x] P ^{package}\n  - Only: [[{chosen}]]"));
            held(&linked, "could not check the entries under Only");
            choose(&format!("- [x] P ^{package}\n  - Only: [[{needed}]]"));
            assert!(routes(&linked).lists("item:needed"));
            choose(&format!("- [x] P ^{package}\n  - Only:"));
            assert_eq!(review(&routes(&linked)).as_ref(), Some(&back));
        }

        // A second match for the same name puts the route in doubt until the DM clarifies it.
        let copy = both[1].path.join("Needed.md");
        let duplicate = Uuid::new_v4();
        fs::write(
            copy,
            fixture(&format!(
                "splat_id: {duplicate}\nsplat_kind: item\nsplat_name: Needed\nsplat_item:\n  category: gear\n"
            )),
        )
        .unwrap();
        choose(&format!("- [x] P ^{package}\n  - Only: [[Needed]]"));
        held(&both, "Campaign.md, line");
        choose(&format!("- [x] P ^{package}\n  - Only: [[{needed}]]"));
        assert!(review(&routes(&both)).is_none());

        // Brackets can be part of a real name, even after a damaged tick.
        let book = crate::library::create_module(&root.path().join("folio"), "Book [II]", "folio")
            .unwrap();
        let books = [both[0].clone(), book];
        for task in [
            "- [?] Book [II]",
            "- [?] [[Book [II]]]",
            "- [x] Book [II]",
            "- [x] [[Book [II]]]",
            "- [x]Book [II]",
        ] {
            choose(task);
            assert_eq!(review(&routes(&books)).as_ref(), Some(&back), "{task}");
            // P is still unrelated if this campaign's other book is not registered here.
            assert_eq!(review(&routes(&modules)).as_ref(), Some(&back), "{task}");
        }

        // A real package name can end in another package’s ID.
        let name = format!("Book {package}");
        let edition =
            crate::library::create_module(&root.path().join("edition"), &name, "edition").unwrap();
        choose(&format!("- [x] {name}"));
        assert_eq!(
            review(&routes(&[both[0].clone(), edition])).as_ref(),
            Some(&back)
        );

        // A caret can be part of a real package name.
        let literal =
            crate::library::create_module(&root.path().join("book"), "P^bad", "book").unwrap();
        choose("- [x] P^bad");
        assert_eq!(
            review(&routes(&[both[0].clone(), literal])).as_ref(),
            Some(&back)
        );

        // The first letter of a name can touch a clear box.
        let renamed = rename("Xanathar");
        choose("- [x] Xanathar");
        assert!(routes(&renamed).lists("item:needed"));
        choose("- [x] [ ]Xanathar");
        held(&renamed, "Campaign.md, line");

        // Settings keeps the registered name even if the package file is missing.
        let saved = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        choose(&format!("- [ ]Xanathar ^{package}"));
        assert_eq!(review(&routes(&renamed)).as_ref(), Some(&back));
        fs::write(&path, saved).unwrap();
        choose("- [ ]Xanathar");
        let words = fs::read(&manifest).unwrap();
        let to = routes(&renamed);
        assert_eq!(review(&to).as_ref(), Some(&back));
        let applied = apply(&campaign_root, &to, &sheets, &[back]);
        assert_eq!(applied.lines()[0].outcome, campaign_package::Outcome::Moved);
        assert_eq!(fs::read(&manifest).unwrap(), words);
        assert!(
            matches!(applied.undo(), campaign_package::Undone::Done { faults, .. } if faults.is_empty())
        );
        assert_eq!(fs::read(&file).unwrap(), before);
    }

    #[test]
    fn new_work_extends_partial_selections_and_keeps_whole_packages() {
        let (_dir, campaign) = temp_campaign(campaign);
        let package = Uuid::new_v4();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        use_in_campaign(&campaign, package, "Test package", Some(first)).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(second)).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(first)).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        let selection = document
            .selections
            .iter()
            .find(|s| s.package.id == Some(package))
            .unwrap();
        assert_eq!(selection.name.as_deref(), Some("Test package"));
        assert_eq!(
            selection.selection,
            Selection::Selected {
                entries: vec![EntryRef::id(first), EntryRef::id(second)]
            }
        );
        assert!(
            document
                .selections
                .iter()
                .any(|s| s.package.id == Some(builtin_manifest().id))
        );
        use_in_campaign(&campaign, package, "Test package", None).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(Uuid::new_v4())).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(
            document
                .selections
                .iter()
                .find(|s| s.package.id == Some(package))
                .unwrap()
                .selection,
            Selection::All
        );
    }

    #[test]
    fn old_package_selections_load_and_missing_names_stay_out_of_identifiers() {
        let id = Uuid::new_v4();
        let old = format!("package: {{id: {id}}}\nselection: {{mode: all}}\n");
        let mut selection: PackageSelection = serde_yaml_ng::from_str(&old).unwrap();
        let message = selection.display_name();
        assert!(message.starts_with("A package that is no longer on this computer"));
        assert!(!message.contains(&id.to_string()));
        selection.name = Some("Ashen Marches".into());
        let text = splat::content::yaml::words(&selection).unwrap();
        assert_eq!(
            serde_yaml_ng::from_str::<PackageSelection>(&text).unwrap(),
            selection
        );
        let errors = Catalogue::default()
            .closure(&[selection], Uuid::nil())
            .errors;
        assert!(errors.iter().all(|error| !error.contains(&id.to_string())));
    }

    #[test]
    fn a_campaign_or_a_package_inside_the_campaign_stops_only_itself() {
        let (temp, campaign) = temp_campaign(campaign);
        for (path, name, kind) in [
            ("Old/Campaign.md", "Old table", "campaign"),
            ("Old/Campaign Package/Package.md", "Old package", "package"),
            ("Old/Rules/Magic.md", "Old magic", "rule"),
            ("Campaign Package/Package.md", "Own package", "package"),
            (
                "Campaign Package/Package (conflict).md",
                "Own package",
                "package",
            ),
            ("Shared/Package.md", "Shared rules", "package"),
        ] {
            let path = temp.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, note_text(name, kind, Some("other"))).unwrap();
        }
        let write = |path: &str, words: &str| fs::write(temp.path().join(path), words).unwrap();
        // A copy under Old must not make the original look like a duplicate.
        fs::create_dir(temp.path().join("Older")).unwrap();
        let watch = note_text("Watch", "creature", None);
        write("Older/Watch.md", &watch);
        write("Old/Watch.md", &watch);
        write("Old/Alehouse.md", "Words of the other campaign.");
        write("Old/Broken.md", "---\nsplat_id: [\n---\n");
        write("Old/Map.png", "Map");
        write("Older/Board.png", "Board");
        let document = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(document.campaign.id, campaign.id);
        let found = CampaignDocument::discover(temp.path());
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert!(catalogue.entries.contains_key(&campaign.id));
        let paths = catalogue.entries.values().filter(|item| item.private);
        let paths: Vec<_> = paths.map(|item| item.entry.path.as_str()).collect();
        assert!(
            paths.contains(&"Older/Watch.md"),
            "the open campaign keeps its note: {paths:?}"
        );
        assert!(
            !paths.iter().any(|path| path.starts_with("Old/")),
            "{paths:?}"
        );
        let mut errors = catalogue.errors.clone();
        errors.sort();
        assert_eq!(
            errors,
            [
                "Campaign Package/Package (conflict).md is the file of a package. Move it out of this campaign folder.",
                "Old/Campaign.md is the file of another campaign. Move its folder out of this campaign folder.",
                "Shared/Package.md is the file of a package. Move its folder out of this campaign folder.",
            ]
        );
        assert_eq!(
            check_destination(temp.path(), campaign.id, true, "Older/Guard.md"),
            Ok(())
        );
        let check_library = || {
            let library = crate::library::load_all(&[], Some(&campaign)).unwrap();
            let mut paths = library.notes.iter().map(|note| note.path.as_str());
            assert!(paths.clone().any(|path| path == "Older/Watch.md"));
            assert!(
                !paths.any(|path| path.starts_with("Old/")),
                "Old is a separate campaign"
            );
            library
        };
        check_library();
        let lookup = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let check = |index: &crate::lookup::ContentIndex| {
            let mut paths = index.items.iter().map(|item| item.entry.path.as_str());
            assert!(paths.clone().any(|path| path == "Older/Watch.md"));
            assert!(!paths.any(|path| path.starts_with("Old/")));
            assert!(index.broken_world.is_empty());
            assert_eq!(index.image("Map.png"), crate::world::ImageFound::Missing);
            assert_eq!(
                index.image("Board.png"),
                crate::world::ImageFound::Found(&temp.path().join("Older/Board.png"))
            );
        };
        check(&lookup);
        write("Old/More.md", "Brought by sync after the first read.");
        let added = BTreeSet::from(["Old/More.md".into()]);
        let lookup = lookup.followed(&added).unwrap();
        check(&lookup);

        // The open campaign's file can go away while sync brings another campaign.
        let own = temp.path().join("Campaign.md");
        let words = fs::read(&own).unwrap();
        fs::remove_file(&own).unwrap();
        assert!(
            check_library()
                .issues(None)
                .rows
                .iter()
                .any(|issue| issue.words.contains("Campaign.md is missing"))
        );
        let lookup = lookup
            .followed(&BTreeSet::from(["Campaign.md".into()]))
            .unwrap();
        check(&lookup);
        write(
            "Older/Campaign.md",
            &note_text("Older", "campaign", Some("older")),
        );
        let changed = BTreeSet::from(["Older/Campaign.md".into()]);
        let hidden = lookup.followed(&changed).unwrap();
        assert!(
            !hidden
                .items
                .iter()
                .any(|item| item.entry.path == "Older/Watch.md")
        );
        assert_eq!(hidden.image("Board.png"), crate::world::ImageFound::Missing);
        fs::remove_file(temp.path().join("Older/Campaign.md")).unwrap();
        check(&hidden.followed(&changed).unwrap());

        write(
            "Campaign.md",
            &note_text("Wrong", "campaign", Some("wrong")),
        );
        let why = Catalogue::load(&[], Some(&campaign)).err().unwrap();
        assert!(why.contains("different ID"), "{why}");
        fs::write(own, words).unwrap();
        // The same folder opens again on another computer when it holds one campaign.
        assert!(found.is_err(), "two campaigns: the DM chooses the folder");
        fs::remove_dir_all(temp.path().join("Old")).unwrap();
        let found = CampaignDocument::discover(temp.path()).unwrap();
        assert_eq!(found.map(|found| found.id), Some(campaign.id));
    }

    #[test]
    fn moving_the_campaign_file_changes_which_creature_a_group_can_use() {
        let (dir, campaign) = temp_campaign(campaign);
        let root = dir.path();
        let shared = root.join("Admin");
        fs::create_dir(&shared).unwrap();
        let own = root.join("Campaign.md");
        let inside = shared.join("Campaign.md");
        fs::rename(&own, &inside).unwrap();
        fs::write(
            shared.join("Old.md"),
            note_text("Old", "campaign", Some("old")),
        )
        .unwrap();
        let wolf = note_text("Wolf", "creature", None);
        let target = content::uses::UseTarget::Id(note_id(&wolf).unwrap());
        fs::write(shared.join("Wolf.md"), wolf).unwrap();
        let group = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Pack\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [[Wolf]] | | | |\n",
            Uuid::new_v4()
        );
        fs::write(root.join("Pack.md"), group).unwrap();
        let uses_wolf = || {
            campaign
                .read_folder()
                .unwrap()
                .users(&target)
                .any(|path| path == "Pack.md")
        };
        assert!(uses_wolf(), "both campaigns have a file in Admin");
        fs::rename(inside, own).unwrap();
        assert!(!uses_wolf(), "only the other campaign now owns Admin");
    }

    #[test]
    fn the_repair_words_do_not_depend_on_the_line_ends() {
        let text = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        let expected = repair_problem("Rook.md", text);
        assert_eq!(expected.1, Some(3));
        for (editor, other) in [
            ("line ends of Windows", text.replace('\n', "\r\n")),
            ("a byte order mark", format!("\u{feff}{text}")),
        ] {
            assert_eq!(
                repair_problem("Rook.md", &other),
                expected,
                "{editor}: the DM reads which line to correct, and how"
            );
        }
        for (field, repair) in [
            ("splat_schema: [2 # version", "Use splat_schema: 2."),
            ("splat_schema: {2", "Use splat_schema: 2."),
            ("splat_id: [", "Use the original ID"),
            ("splat_name: [Winter", "Use one text value"),
            ("splat_namespace: {winter", "Use one text value"),
            ("splat_key: [winter:rule", "Use one text value"),
            ("splat_requires: [", "Add ] at its end."),
        ] {
            let text = format!("---\n{field}\n---\n");
            let (why, line) = repair_problem("Campaign.md", &text);
            assert_eq!(line, Some(2), "{field}");
            let why = why.unwrap();
            assert!(why.contains(repair), "{field}: {why}");
        }
        for (path, kind) in [("Package.md", "package"), ("Campaign.md", "campaign")] {
            let manifest = note_text("Harbour", kind, Some("harbour"));
            let field = format!("splat_kind: {kind}");
            for start in ["[", "{"] {
                let broken = manifest.replace(&field, &format!("splat_kind: {start}"));
                for file in [path, "Harbour.md"] {
                    let (why, line) = repair_problem(file, &broken);
                    let why = why.expect("the kind has no closing bracket");
                    assert!(why.contains(&field), "{file}: {why}");
                    assert!(!why.contains("splat_kind: rule"), "{file}: {why}");
                    assert_eq!(line, Some(4));
                }
            }
        }
    }

    #[test]
    fn a_copy_says_that_its_own_source_changed() {
        let temp = tempfile::tempdir().unwrap();
        let source_root = temp.path().join("campaign");
        let destination = temp.path().join("package");
        fs::create_dir_all(&source_root).unwrap();
        fs::create_dir_all(&destination).unwrap();
        let text = note_text("Watch Captain", "creature", None);
        let entry = Entry::parse("Watch Captain.md", &text).unwrap();
        let path = source_root.join(&entry.path);
        fs::write(&path, &text).unwrap();
        let mut catalogue = Catalogue::default();
        catalogue
            .files
            .insert(entry.id, (path.clone(), text.as_str().into()));
        catalogue
            .insert(entry.clone(), Uuid::new_v4(), false)
            .unwrap();
        let source = CopySource {
            entry,
            text: text.clone(),
            root: Some(source_root),
            campaign: None,
        };
        let plan =
            CopyPlan::prepare(&source, &destination, None, "Watch Captain", &catalogue).unwrap();
        fs::write(&path, format!("{text}\nA new line.\n")).unwrap();
        let why = plan.save_act().err().unwrap();
        assert!(
            why.starts_with("The source changed on disk."),
            "the DM learns that the copied note changed, and not another entry: {why}"
        );
    }
}
