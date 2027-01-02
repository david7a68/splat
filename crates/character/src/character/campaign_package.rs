use super::campaign::Note;
pub use super::disk::{NotKnown, Undone, Writes};
pub(super) use super::disk::{Saving, saving};
use super::{
    EntitySnapshot,
    content::{ContentNote, item_identity, spell_identity},
    rules, stable_id,
};
use crate::content::{Entry, Reference};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use splat_campaign::file_batch::Change;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

pub const FOLDER: &str = "Campaign Package";
pub(super) const MANIFEST: &str = "Campaign Package/Package.md";
const ROUTES: &str = "splat_import_routes";
const UNROUTED: &str = "unrouted:";
const FORM: &str = "splat_import_form";
const FORM_NOW: u64 = 3;
pub const DNDBEYOND_IDS: &str = "splat_dndbeyond_ids";
const MIN_WORDS: usize = 20;
const MIN_TRAIT_WORDS: usize = 5;
const RULE_FIELDS: [&str; 3] = ["splat_rule", "splat_requires_mechanics", "splat_contracts"];
const FACT_FIELDS: [&str; 2] = ["splat_item", "splat_spell"];

pub fn is_manifest(entry: &Entry) -> bool {
    entry.kind == "package" && entry.path == MANIFEST
}
pub fn in_folder(path: &str) -> bool {
    Path::new(path).starts_with(FOLDER)
}

pub struct EnabledPackage {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    pub only: Option<Vec<Reference>>,
}

struct SharedEntry {
    entry: Entry,
    owner: Arc<PackageOwner>,
    package: String,
    words: String,
    path: PathBuf,
    listed: Vec<String>,
    selected: bool,
}
struct SharedFile<'a> {
    source: &'a SharedEntry,
    current: Cow<'a, str>,
    previous: Option<&'a str>,
    target: Entry,
    listed: Vec<String>,
}
type Assignments = BTreeMap<String, BTreeSet<String>>;
type GroupsByKey<'a> = BTreeMap<&'a String, (Vec<&'a String>, Vec<String>)>;
type Keys = BTreeMap<String, BTreeMap<Uuid, String>>;
#[derive(Default)]
pub struct Destinations {
    campaign: Option<Uuid>,
    entries: Vec<SharedEntry>,
    keys: Keys,
    /// The chosen packages that Splat could not read whole. An entry that is not found can be there.
    unread: BTreeSet<Uuid>,
    uncertain: ReturnHolds,
}
#[derive(Default)]
struct ReturnHolds {
    /// Why a package without a known choice may still be selected.
    other: Option<String>,
    /// An explicit answer overrides the fallback. None means the choice is clear.
    packages: BTreeMap<Uuid, Option<String>>,
}
enum Return<'a> {
    Keep,
    Hold(&'a str),
    Move,
}
impl SharedEntry {
    fn label(&self) -> String {
        format!("{} ({})", self.entry.name, self.package)
    }

    fn checked<'a>(&'a self, pending: Option<&'a Note>) -> Result<SharedFile<'a>, String> {
        self.owner.check(&self.path)?;
        self.read(pending)
    }

    fn read<'a>(&'a self, pending: Option<&'a Note>) -> Result<SharedFile<'a>, String> {
        let current = match pending {
            Some(write) => Cow::Borrowed(write.text.as_str()),
            None => Cow::Owned(
                fs::read_to_string(&self.path)
                    .map_err(splat_content::file_fault::on_read(&self.path))?,
            ),
        };
        let target = Entry::parse(&self.path.to_string_lossy(), &current)
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        if self.entry.id != target.id {
            return Err(format!("Another note is at {}.", self.path.display()));
        }
        let listed = listed_ids(&target);
        Ok(SharedFile {
            source: self,
            current,
            previous: pending.and_then(|write| write.previous.as_deref()),
            target,
            listed,
        })
    }
}
impl SharedFile<'_> {
    fn check_ids(&self) -> Result<(), String> {
        if self.target.fields.get(DNDBEYOND_IDS).is_some_and(|field| {
            !field.is_null()
                && field
                    .as_sequence()
                    .is_none_or(|ids| ids.len() != self.listed.len())
        }) {
            return Err(format!(
                "Use a list of text values for {DNDBEYOND_IDS} in {}. Put quotes around a number.",
                self.source.path.display()
            ));
        }
        Ok(())
    }

    // A partial list can identify a rule. Only a write needs the whole list.
    fn into_write(self, text: String) -> Result<Note, String> {
        self.check_ids()?;
        let original = self
            .previous
            .map_or_else(|| self.current.into_owned(), str::to_owned);
        Ok(Note {
            path: self.source.path.clone(),
            mode: super::campaign::Mode::Package(self.source.owner.clone()),
            previous: Some(original),
            text,
        })
    }
}
impl Destinations {
    pub fn new(campaign: Uuid, packages: Vec<EnabledPackage>) -> Self {
        let mut d = Self {
            campaign: Some(campaign),
            ..Self::default()
        };
        for p in packages {
            let Ok(folder) = crate::content::read_folder(&p.path) else {
                d.unread.insert(p.id);
                continue;
            };
            if !folder.errors.is_empty() {
                d.unread.insert(p.id);
            }
            let mut owners = folder
                .entries
                .iter()
                .filter(|e| matches!(e.kind.as_str(), "campaign" | "package"));
            let own = |owner: &&Entry| owner.kind == "package" && owner.id == p.id;
            let (Some(owner), None) = (owners.next().filter(own), owners.next()) else {
                d.unread.insert(p.id);
                continue;
            };
            let owner = Arc::new(PackageOwner {
                root: p.path.clone(),
                manifest: owner.path.clone(),
                id: p.id,
            });
            let selected = p.only.map(|only| {
                let (mut ids, mut keys) = (BTreeSet::new(), BTreeSet::new());
                for r in only {
                    match r {
                        Reference::Id(id) => {
                            ids.insert(id);
                        }
                        Reference::Key(key) => {
                            keys.insert(key);
                        }
                    }
                }
                (ids, keys)
            });
            for e in &folder.entries {
                if let Some(k) = &e.key {
                    d.keys
                        .entry(k.clone())
                        .or_default()
                        .entry(e.id)
                        .or_insert_with(|| format!("{} ({})", e.path, p.name));
                }
                if !matches!(e.kind.as_str(), "item" | "spell" | "rule" | "reference") {
                    continue;
                }
                let selected = selected.as_ref().is_none_or(|(ids, keys)| {
                    ids.contains(&e.id) || e.key.as_ref().is_some_and(|k| keys.contains(k))
                });
                let words = normalized(
                    e.spell()
                        .map_or_else(|| source_section(&e.body), |s| s.description),
                );
                d.entries.push(SharedEntry {
                    entry: e.clone(),
                    owner: owner.clone(),
                    package: p.name.clone(),
                    words,
                    path: p.path.join(&e.path),
                    listed: listed_ids(e),
                    selected,
                });
            }
        }
        d
    }
    /// The campaign chooses these packages too, and they are not on this computer.
    pub fn and_away(mut self, packages: impl IntoIterator<Item = Uuid>) -> Self {
        self.unread.extend(packages);
        self
    }
    pub fn hold_returns(
        mut self,
        other: Option<String>,
        packages: BTreeMap<Uuid, Option<String>>,
    ) -> Self {
        self.uncertain = ReturnHolds { other, packages };
        self
    }
    pub(super) fn campaign_folder(
        &self,
        campaign: &Path,
    ) -> Result<Arc<crate::content::Folder>, String> {
        let folder = crate::content::read_campaign(campaign, self.campaign)?;
        folder.other_campaigns.check_destination(MANIFEST)?;
        Ok(folder)
    }
    fn owner(&self, campaign: &Path) -> Result<Uuid, String> {
        if let Some(id) = self.campaign {
            return Ok(id);
        }
        let (entries, _) = crate::content::read_directory(campaign)?;
        Ok(entries
            .iter()
            .find(|entry| entry.kind == "campaign")
            .map_or_else(
                || stable_id(&format!("splat:campaign_folder:{}", campaign.display())),
                |entry| entry.id,
            ))
    }
    pub fn lists(&self, identity: &str) -> bool {
        self.listed(&[identity.to_owned()]).len() == 1
    }

    fn holds(&self, r: &Route) -> bool {
        self.entries
            .iter()
            .any(|e| e.selected && Some(e.owner.id) == r.package() && e.entry.id == r.id)
    }
    /// Bring a definition back only when we know its package or entry is no longer chosen.
    fn returning(&self, r: &Route) -> Return<'_> {
        let Some(id) = r.package() else {
            return Return::Keep;
        };
        if self.holds(r) {
            return Return::Keep;
        }
        let reason = self
            .uncertain
            .packages
            .get(&id)
            .unwrap_or(&self.uncertain.other);
        if let Some(why) = reason {
            return Return::Hold(why);
        }
        if self.unread.contains(&id) {
            return Return::Keep;
        }
        Return::Move
    }
    fn target(&self, package: Uuid, id: Uuid) -> Result<SharedFile<'_>, String> {
        self.selected(package, id)?.checked(None)
    }
    fn selected(&self, package: Uuid, id: Uuid) -> Result<&SharedEntry, String> {
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.owner.id == package && e.entry.id == id)
            .collect();
        let e = entries
            .first()
            .ok_or("The package or its note is no longer available.")?;
        if entries.len() > 1 {
            let paths = entries
                .iter()
                .map(|f| f.entry.path.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "{} notes in {} have this identity: {paths}. Keep one.",
                entries.len(),
                e.package
            ));
        }
        if !e.selected {
            return Err(format!("The campaign does not select {}.", e.entry.name));
        }
        Ok(e)
    }
    fn listed(&self, sources: &[String]) -> Vec<&SharedEntry> {
        self.entries
            .iter()
            .filter(|e| e.selected && e.listed.iter().any(|id| sources.contains(id)))
            .collect()
    }
    fn suggested(&self, kind: &str, source: &SourceWords) -> Vec<&SharedEntry> {
        let mut matches = vec![];
        let mut species = vec![];
        for e in self.entries.iter().filter(|e| e.selected) {
            if kind != "rule" {
                if e.entry.kind == kind && same_words(&e.words, &source.words) {
                    matches.push(e)
                }
            } else if matches!(e.entry.kind.as_str(), "rule" | "reference")
                && holds_words(&e.words, &source.words)
            {
                if e.entry.name == source.species {
                    species.push(e)
                } else if source.words.len() >= MIN_WORDS {
                    matches.push(e)
                }
            }
        }
        if species.is_empty() { matches } else { species }
    }
}
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PackageOwner {
    root: PathBuf,
    manifest: String,
    id: Uuid,
}

impl PackageOwner {
    fn relative<'a>(&self, path: &'a Path) -> Result<&'a Path, String> {
        path.strip_prefix(&self.root)
            .map_err(|_| format!("{} is outside this package.", path.display()))
    }

    pub(super) fn check(&self, path: &Path) -> Result<(), String> {
        crate::content::check_package_note(&self.root, &self.relative(path)?.to_string_lossy())?;
        crate::content::check_package_note(&self.root, &self.manifest)?;
        self.check_manifest()
    }

    // Check each directory once before the first write, including on Undo.
    pub(super) fn check_files<'a>(
        files: impl Iterator<Item = (&'a Self, &'a Path)>,
    ) -> Result<(), String> {
        let mut packages = BTreeMap::<_, Vec<_>>::new();
        for (owner, path) in files {
            packages
                .entry(owner)
                .or_default()
                .push(owner.relative(path)?);
        }
        for (owner, mut paths) in packages {
            paths.push(Path::new(&owner.manifest));
            crate::content::check_file_owners(&owner.root, None, paths.into_iter())?;
            owner.check_manifest()?;
        }
        Ok(())
    }

    fn check_manifest(&self) -> Result<(), String> {
        let path = &self.root.join(&self.manifest);
        let text = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
        let entry = Entry::parse(&path.to_string_lossy(), &text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if entry.kind != "package" || entry.id != self.id {
            return Err(format!("{} no longer names this package.", path.display()));
        }
        Ok(())
    }
}

fn json_field(entry: &Entry, field: &str) -> Option<Value> {
    entry
        .fields
        .get(field)
        .and_then(|value| serde_json::to_value(value).ok())
}
fn source_section(body: &str) -> &str {
    let Some((_, source)) = body.split_once("## Source text") else {
        return body;
    };
    source.split("\n## ").next().unwrap_or(source)
}
fn listed_ids(entry: &Entry) -> Vec<String> {
    entry
        .fields
        .get(DNDBEYOND_IDS)
        .and_then(serde_yaml_ng::Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(serde_yaml_ng::Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn same_words(package: &str, definition: &str) -> bool {
    definition.len() >= MIN_WORDS
        && package
            .strip_suffix(definition)
            .is_some_and(|before| before.is_empty() || before.ends_with(' '))
}
fn holds_words(package: &str, definition: &str) -> bool {
    definition.len() >= MIN_TRAIT_WORDS
        && format!(" {package} ").contains(&format!(" {definition} "))
}
fn normalized(text: &str) -> String {
    let out = splat_content::content::written::shown(text)
        .replace('\u{2019}', "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .replace("\\\n", " ")
        .replace(['*', '_', '#', '`', '|'], "");
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Route {
    name: String,
    kind: String,
    id: Uuid,
    #[serde(flatten)]
    place: Place,
    sources: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Place {
    Package {
        package: Uuid,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    Campaign {
        path: String,
    },
}
impl Route {
    fn assign(&self, key: &str, assignments: &mut Assignments) {
        if self.sources.iter().any(|s| s == key) {
            for source in &self.sources {
                assignments
                    .entry(source.clone())
                    .or_default()
                    .insert(key.into());
            }
        }
    }
    fn shared(
        name: &str,
        kind: &str,
        found: &SharedEntry,
        root: &Path,
        sources: Vec<String>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: kind.into(),
            id: found.entry.id,
            place: Place::Package {
                package: found.owner.id,
                link: Some(link_to(root, &found.path)),
            },
            sources,
        }
    }

    fn shares_target(&self, other: &Route) -> bool {
        self.package().is_some() && self.package() == other.package() && self.id == other.id
    }
    fn package(&self) -> Option<Uuid> {
        match &self.place {
            Place::Package { package, .. } => Some(*package),
            Place::Campaign { .. } => None,
        }
    }
    fn path(&self) -> Option<&str> {
        match &self.place {
            Place::Campaign { path } => Some(path),
            Place::Package { .. } => None,
        }
    }
}
#[derive(Clone)]
pub(super) struct Manifest {
    previous: Option<String>,
    routes: BTreeMap<String, Route>,
}
impl Manifest {
    pub(super) fn read(_saving: &Saving, campaign: &Path) -> Result<Self, String> {
        let path = campaign.join(MANIFEST);
        let previous = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    previous: None,
                    routes: BTreeMap::new(),
                });
            }
            Err(e) => return Err(splat_content::file_fault::on_read(&path)(e)),
        };
        let entry = Entry::parse(MANIFEST, &previous)?;
        if entry
            .fields
            .get(FORM)
            .and_then(serde_yaml_ng::Value::as_u64)
            != Some(FORM_NOW)
        {
            return Err(format!(
                "{MANIFEST} needs {FORM}: {FORM_NOW}. Check the file."
            ));
        }
        let routes = match entry.fields.get(ROUTES) {
            Some(value) => serde_yaml_ng::from_value(value.clone())
                .map_err(|e| format!("Invalid campaign package routes: {e}"))?,
            None => BTreeMap::new(),
        };
        Ok(Self {
            previous: Some(previous),
            routes,
        })
    }
    fn assignments(&self) -> Assignments {
        let mut assignments = Assignments::new();
        for (key, route) in &self.routes {
            route.assign(key, &mut assignments);
        }
        assignments
    }
    fn write(&self, saving: &mut Saving, campaign: &Path, owner: Uuid) -> Result<(), String> {
        let text = self.text(owner)?;
        let path = campaign.join(MANIFEST);
        replace(saving, &path, self.previous.as_deref(), &text)
    }
    fn text(&self, campaign: Uuid) -> Result<String, String> {
        let base = self.previous.clone().unwrap_or_else(|| {
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: campaign_package_{}\n---\n\n# Campaign Package\n\nDefinitions from D&D Beyond that no enabled package note lists by ID. Splat writes this folder. Campaign > Packages lists the entries that can move to or from a package.\n",
                package_id(campaign),
                campaign.simple(),
            )
        });
        let routes = serde_yaml_ng::to_value(&self.routes).map_err(|e| e.to_string())?;
        let changes = [
            (FORM, Some(serde_yaml_ng::Value::from(FORM_NOW))),
            (ROUTES, Some(routes)),
        ];
        crate::content::formats::patch_model(&base, &changes)
            .map_err(|why| format!("{MANIFEST}: {why}"))
    }
}
pub fn package_id(campaign: Uuid) -> Uuid {
    stable_id(&format!("splat:campaign_package:{campaign}"))
}
fn campaign_entry_id(campaign: Uuid, key: &str) -> Uuid {
    stable_id(&format!("splat:campaign_package:{campaign}:{key}"))
}
fn source_key(entry: &Entry, local: &[String]) -> Result<String, String> {
    let mut fields = serde_json::to_value(&entry.fields).map_err(|e| e.to_string())?;
    fields["splat_id"] = Value::Null;
    let prose = if matches!(entry.kind.as_str(), "item" | "spell") {
        fields
            .as_object_mut()
            .ok_or("Invalid definition fields")?
            .remove("splat_import");
        rules::source_body(entry)
    } else {
        entry.body.to_string()
    };
    let mut text = format!(
        "{}\n{}",
        serde_json::to_string(&super::sorted(fields)).map_err(|e| e.to_string())?,
        prose
    );
    for id in local {
        text = text.replace(id.as_str(), "");
    }
    let hash = crate::content::contracts::fingerprint(&Value::String(text))?;
    Ok(hash[..32].to_owned())
}
fn folder_for(kind: &str) -> &'static str {
    match kind {
        "item" => "Items",
        "spell" => "Spells",
        _ => "Rules",
    }
}
fn note_path_for(kind: &str, name: &str, id: Uuid) -> String {
    let safe: String = name
        .chars()
        .filter(|c| !"/\\:*?\"<>|#^[]".contains(*c))
        .collect();
    let short = id.simple().to_string();
    format!(
        "{FOLDER}/{}/{} {}.md",
        folder_for(kind),
        safe.trim(),
        &short[..8]
    )
}
fn link_to(sheet_folder: &Path, target: &Path) -> String {
    let from: Vec<_> = sheet_folder.components().collect();
    let to: Vec<_> = target.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts = vec!["..".to_owned(); from.len() - shared];
    parts.extend(to[shared..].iter().map(|part| {
        part.as_os_str()
            .to_string_lossy()
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
    }));
    parts.join("/")
}

fn rewritten(
    relative_path: &str,
    entry: &Entry,
    ids: &BTreeMap<String, String>,
    links: &BTreeMap<String, String>,
) -> Result<String, String> {
    let replace = |mut text: String| {
        for (from, to) in links.iter().chain(ids) {
            text = text.replace(from.as_str(), to);
        }
        text
    };
    let fields = serde_json::to_value(&entry.fields)
        .map_err(|e| e.to_string())?
        .to_string();
    let mut fields: Value = serde_json::from_str(&replace(fields)).map_err(|e| e.to_string())?;
    let report =
        serde_json::from_value(fields["splat_import"].take()).map_err(|e| e.to_string())?;
    rules::put_coverage(&mut fields, report)?;
    let body = replace(rules::source_body(entry));
    rules::written(relative_path, &fields, body.trim_matches('\n'))
}

pub(super) struct Routed {
    pub notes: Vec<(PathBuf, String)>,
    pub updates: Vec<Note>,
}

pub(super) fn route(
    mut manifest: Manifest,
    campaign: &Path,
    destinations: &Destinations,
    mut notes: Vec<ContentNote>,
    allowed: Option<&BTreeSet<PathBuf>>,
) -> Result<Routed, String> {
    let creature = notes.pop().ok_or("Missing creature")?;
    let root = campaign.join("Characters").join("D&D Beyond");
    let owner = destinations.owner(campaign)?;
    let before = manifest.routes.clone();
    let local: Vec<_> = notes.iter().map(|n| n.entry.id.to_string()).collect();
    let (mut ids, mut links) = (BTreeMap::new(), BTreeMap::new());
    let mut placed = Vec::new();
    let mut shared = BTreeMap::new();
    let mut assignments = manifest.assignments();
    for note in notes {
        let entry = &note.entry;
        let hash = source_key(entry, &local)?;
        let mut sources = note.sources;
        sources.sort();
        sources.dedup();
        let mut assigned: BTreeSet<_> = sources
            .iter()
            .filter_map(|source| assignments.get(source))
            .flatten()
            .cloned()
            .collect();
        let first = assigned.pop_first();
        if let Some(key) = &first {
            let route = &manifest.routes[key];
            for other in assigned {
                let other = &manifest.routes[&other];
                if !route.shares_target(other) {
                    return Err(format!(
                        "{MANIFEST} lists separate routes for {}. Keep one route for {}.",
                        entry.name,
                        sources.join(", ")
                    ));
                }
                sources.extend_from_slice(&other.sources);
            }
        }
        let mut key = first.unwrap_or(hash);
        if !manifest.routes.contains_key(&key) {
            let name = &entry.name;
            let kind = &entry.kind;
            let new = match destinations.listed(&sources).as_slice() {
                [f] if destinations.selected(f.owner.id, f.entry.id).is_ok() => {
                    // A new link needs a safe target even if the rule is complete.
                    f.owner.check(&f.path)?;
                    key = sources[0].clone();
                    Route::shared(name, kind, f, &root, vec![])
                }
                _ => {
                    let id = campaign_entry_id(owner, &key);
                    let path = note_path_for(kind, name, id);
                    Route {
                        name: name.clone(),
                        kind: kind.clone(),
                        id,
                        place: Place::Campaign { path },
                        sources: vec![],
                    }
                }
            };
            manifest.routes.insert(key.clone(), new);
        }
        let route = manifest.routes.get_mut(&key).unwrap();
        route.sources.extend(sources);
        route.sources.sort();
        route.sources.dedup();
        route.assign(&key, &mut assignments);

        ids.insert(entry.id.to_string(), route.id.to_string());
        match &mut route.place {
            Place::Campaign { path: relative } => {
                let path = package_path(campaign,relative)
                    .map_err(|_| {
                        format!(
                            "{MANIFEST} gives {} ({key}) the path {relative}, which is not a note in the campaign package. Correct the path.",
                            route.name
                        )
                    })?;
                links.insert(note.relative_path, link_to(&root, &path));
                placed.push((note.entry, path, relative.clone()));
            }
            Place::Package { package, link } => {
                let found = match destinations.selected(*package, route.id) {
                    // Apply can change only the reviewed targets. A different
                    // item on the same sheet keeps its link and its own IDs.
                    Ok(live) if allowed.is_some_and(|paths| !paths.contains(&live.path)) => {
                        Some(&live.path)
                    }
                    Ok(live) => {
                        // Check owners together once we know which files need a write.
                        let file = live.read(shared.get(&live.path))?;
                        for source in route.sources.iter().filter(|id| !live.listed.contains(id)) {
                            if !destinations.listed(std::slice::from_ref(source)).is_empty() {
                                return Err(format!(
                                    "Another package note lists {source}. List {} together on the note for {}.",
                                    route.sources.join(", "),
                                    entry.name
                                ));
                            }
                        }
                        if let Ok(Some(text)) = package_patch(&file, Some(entry), &route.sources) {
                            let write = file.into_write(text)?;
                            shared.insert(write.path.clone(), write);
                        }
                        Some(&live.path)
                    }
                    Err(_) => destinations
                        .entries
                        .iter()
                        .find(|e| e.owner.id == *package && e.entry.id == route.id && !e.selected)
                        .map(|e| &e.path),
                };
                if let Some(found) = found {
                    *link = Some(link_to(&root, found));
                }
                if let Some(link) = link {
                    links.insert(note.relative_path, link.clone());
                }
            }
        }
    }
    let mut output = Vec::new();
    for (note, path, relative) in placed {
        output.push((path, rewritten(&relative, &note, &ids, &links)?));
    }
    let sheet = rewritten(&creature.relative_path, &creature.entry, &ids, &links)?;
    output.push((root.join(&creature.relative_path), sheet));
    let mut updates: Vec<_> = shared.into_values().collect();
    if manifest.routes != before || manifest.previous.is_none() {
        updates.push(Note {
            path: campaign.join(MANIFEST),
            text: manifest.text(owner)?,
            previous: manifest.previous,
            mode: super::campaign::Mode::Manifest,
        })
    }
    Ok(Routed {
        notes: output,
        updates,
    })
}
fn package_patch(
    file: &SharedFile<'_>,
    note: Option<&Entry>,
    sources: &[String],
) -> Result<Option<String>, String> {
    let path = &file.source.path;
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err("This package file is read only.".into());
    }
    let target = &file.target;
    let mut merged = serde_json::to_value(&target.fields).map_err(|e| e.to_string())?;
    let mut changed = Vec::new();
    if sources.iter().any(|source| !file.listed.contains(source)) {
        let mut listed = file.listed.clone();
        listed.extend_from_slice(sources);
        listed.sort();
        listed.dedup();
        merged[DNDBEYOND_IDS] = json!(listed);
        changed.push(DNDBEYOND_IDS);
    }
    if let Some(note) = note.filter(|note| note.kind == target.kind) {
        let before = changed.len();
        for field in RULE_FIELDS {
            match (json_field(note, field), json_field(target, field)) {
                (Some(value), None) => {
                    merged[field] = value;
                    changed.push(field);
                }
                (Some(value), Some(existing)) if value != existing => {
                    return Err(format!("{} already has different rule data.", target.name));
                }
                _ => {}
            }
        }
        for field in FACT_FIELDS {
            if let Some(value) = json_field(note, field)
                && fill(&mut merged[field], &value)
            {
                changed.push(field);
            }
        }
        if changed.len() != before
            && let Some(report) = json_field(note, "splat_import")
        {
            let report = serde_json::from_value(report).map_err(|e| e.to_string())?;
            rules::put_coverage(&mut merged, report)?;
            changed.push("splat_import");
        }
    }
    if changed.is_empty() {
        return Ok(None);
    }
    let changes = changed
        .iter()
        .map(|field| {
            serde_yaml_ng::to_value(super::sorted(merged[*field].clone()))
                .map(|value| (*field, Some(value)))
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let text = crate::content::formats::patch_model(&file.current, &changes)
        .map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(Some(text))
}
fn fill(target: &mut Value, source: &Value) -> bool {
    match (&mut *target, source) {
        (Value::Null, _) => {
            *target = source.clone();
            !source.is_null()
        }
        (Value::Object(have), Value::Object(new)) => {
            let mut added = false;
            for (key, value) in new {
                added |= fill(have.entry(key.clone()).or_insert(Value::Null), value);
            }
            added
        }
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    ToPackage(String),
    ToCampaign,
    Forget,
    UpdateSheet,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub change: Move,
    pub blocked: Option<String>,
    pub review_file: Option<(Uuid, String)>,
    from: Vec<(String, Route)>,
    to: Option<Route>,
    target: Option<PathBuf>,
    note: Option<(Uuid, String)>,
    expected: BTreeSet<Uuid>,
    sheets: BTreeSet<Uuid>,
}

impl Proposal {
    pub fn removal_path(&self) -> Option<&str> {
        self.note.as_ref().map(|(_, p)| p.as_str())
    }

    /// The campaign file that identifies this proposal, even after a new check
    /// has changed the list. A route can name a file that no longer exists.
    pub fn path(&self) -> Option<&str> {
        self.removal_path()
            .or_else(|| self.review_file.as_ref().map(|(_, path)| path.as_str()))
            .or_else(|| self.from.iter().find_map(|(_, route)| route.path()))
            .or_else(|| self.to.as_ref()?.path())
    }

    /// A package link identifies the destination in the review, never a file to change.
    pub fn review_location(&self) -> Option<String> {
        if let Some(path) = self.path() {
            return Some(path.to_owned());
        }
        let (_, route) = self.from.first()?;
        let Place::Package { package, link } = &route.place else {
            return None;
        };
        let destination = link.as_deref().filter(|text| !text.is_empty());
        Some(match destination {
            Some(link) => {
                crate::content::links::percent_decoded(link).unwrap_or_else(|| link.to_owned())
            }
            None => format!("Package {package} · entry {}", route.id),
        })
    }

    fn new(key: &str, name: &str, kind: &str, change: Move, blocked: Option<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            kind: kind.into(),
            change,
            blocked,
            review_file: None,
            from: vec![],
            to: None,
            target: None,
            note: None,
            expected: BTreeSet::new(),
            sheets: BTreeSet::new(),
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(
        key: &str,
        name: &str,
        kind: &str,
        change: Move,
        blocked: Option<&str>,
    ) -> Self {
        Self::new(key, name, kind, change, blocked.map(str::to_owned))
    }
    // A fresh catalogue can exclude a mixed package altogether. Name the
    // reviewed note even when its entry is no longer available.
    fn target_problem(&self, d: &Destinations) -> Option<String> {
        let to = self.to.as_ref()?;
        match d.selected(to.package()?, to.id) {
            Ok(live) => live.checked(None).and_then(|file| file.check_ids()).err(),
            Err(why) => Some(format!("{}: {why}", self.target.as_ref()?.display())),
        }
    }
    fn shared(
        &self,
        campaign: &Path,
        d: &Destinations,
        writes: &mut BTreeMap<PathBuf, Note>,
    ) -> Result<bool, String> {
        let Some(to) = &self.to else { return Ok(true) };
        let Some(package) = to.package() else {
            return Ok(true);
        };
        let live = d.selected(package, to.id)?;
        let mut changed = false;
        for (_, route) in &self.from {
            let relative = route.path().ok_or("Missing campaign path")?;
            let generated = fs::read_to_string(package_path(campaign, relative)?)
                .ok()
                .and_then(|s| Entry::parse(relative, super::campaign::parts(&s).generated()).ok());
            let file = live.checked(writes.get(&live.path))?;
            if let Some(text) = package_patch(&file, generated.as_ref(), &to.sources)? {
                let write = file.into_write(text)?;
                changed = true;
                writes.insert(write.path.clone(), write);
            }
        }
        Ok(changed)
    }
}
struct SourceWords {
    words: String,
    species: String,
}
fn source_words(records: &[EntitySnapshot]) -> BTreeMap<String, SourceWords> {
    let mut found = BTreeMap::new();
    for record in records {
        let mut add = |identity: String, definition: &Value| {
            let text = definition["description"]
                .as_str()
                .filter(|text| !text.is_empty())
                .or(definition["snippet"].as_str())
                .unwrap_or_default();
            found.entry(identity).or_insert_with(|| SourceWords {
                words: normalized(&super::description_text(text)),
                species: record.character.species.clone(),
            });
        };
        for feature in &record.character.features {
            let definition = super::feature_definition(feature);
            let id = rules::source_id(&definition["id"]);
            if !id.is_empty() {
                add(format!("feature:{id}"), definition);
            }
        }
        for (_, action) in super::source_actions(&record.source.raw) {
            let id = rules::source_id(&action["id"]);
            if !id.is_empty() {
                add(format!("action:{id}"), action);
            }
        }
        for item in &record.inventory {
            if let Some(identity) = item_identity(&item.definition) {
                add(identity, &item.definition);
            }
        }
        for spell in &record.character.spells {
            let definition = &spell["definition"];
            add(spell_identity(definition), definition);
        }
    }
    found
}
fn destination<'a>(
    destinations: &'a Destinations,
    sources: &[String],
    kind: &str,
    words: &BTreeMap<String, SourceWords>,
) -> Vec<&'a SharedEntry> {
    let listed = destinations.listed(sources);
    if !listed.is_empty() {
        return listed;
    }
    let mut candidates = BTreeMap::new();
    for source in sources.iter().filter_map(|id| words.get(id)) {
        let matches = destinations.suggested(kind, source);
        if matches.len() > 1 {
            return matches;
        }
        for entry in matches {
            candidates.insert(&entry.path, entry);
        }
    }
    candidates.into_values().collect()
}

#[derive(Default)]
struct Groups<'a>(BTreeMap<&'a String, Vec<&'a String>>);
impl<'a> Groups<'a> {
    fn join(&mut self, mut ids: impl Iterator<Item = &'a String>) {
        let Some(first) = ids.next() else { return };
        self.0.entry(first).or_default();
        for id in ids {
            self.0.entry(first).or_default().push(id);
            self.0.entry(id).or_default().push(first);
        }
    }
    fn sets(mut self) -> Vec<BTreeSet<&'a String>> {
        let mut sets = Vec::new();
        while let Some((&first, _)) = self.0.first_key_value() {
            let mut todo = vec![first];
            let mut group = BTreeSet::new();
            while let Some(id) = todo.pop() {
                if let Some(more) = self.0.remove(id) {
                    group.insert(id);
                    todo.extend(more);
                }
            }
            sets.push(group);
        }
        sets
    }
}

fn local_groups<'a>(manifest: &'a Manifest, assigned: &Assignments) -> GroupsByKey<'a> {
    let mut groups = Groups::default();
    let mut holders = BTreeMap::new();
    for (key, r) in &manifest.routes {
        if r.path().is_some()
            && !r
                .sources
                .iter()
                .any(|id| assigned.get(id).is_some_and(|keys| !keys.contains(key)))
            && let Some(first) = r.sources.first()
        {
            groups.join(r.sources.iter());
            holders.entry(first).or_insert_with(Vec::new).push(key);
        }
    }
    let mut result = BTreeMap::new();
    for group in groups.sets() {
        let mut keys = Vec::new();
        for id in &group {
            keys.extend(holders.remove(*id).unwrap_or_default());
        }
        keys.sort();
        result.insert(keys[0], (keys, group.into_iter().cloned().collect()));
    }
    result
}
fn return_groups<'a>(
    manifest: &'a Manifest,
    destinations: &Destinations,
    aliases: &[Vec<String>],
) -> BTreeMap<&'a String, Vec<String>> {
    let mut returning = BTreeMap::new();
    for (key, route) in &manifest.routes {
        if route.kind == "rule" && matches!(destinations.returning(route), Return::Move) {
            returning.insert(key, route);
        }
    }
    let mut groups = Groups::default();
    let mut join = |sources: &[String]| {
        let mut keys = sources
            .iter()
            .filter_map(|id| Some(*returning.get_key_value(id)?.0))
            .peekable();
        if let Some(&first) = keys.peek() {
            groups.join(keys.filter(|key| returning[first].shares_target(returning[key])));
        }
    };
    for route in returning.values() {
        join(&route.sources);
    }
    for sources in aliases {
        join(sources);
    }
    groups
        .sets()
        .into_iter()
        .filter(|group| group.len() > 1)
        .map(|mut group| {
            (
                group.pop_first().unwrap(),
                group.into_iter().cloned().collect(),
            )
        })
        .collect()
}

pub fn check(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
) -> Result<Vec<Proposal>, String> {
    let manifest = Manifest::read(&saving(), campaign)?;
    check_with(campaign, destinations, records, &manifest)
}

#[derive(Default)]
struct Notes<'a> {
    by_id: BTreeMap<Uuid, Vec<&'a Entry>>,
    by_path: BTreeMap<&'a str, &'a Entry>,
    users: BTreeMap<Uuid, Vec<&'a Entry>>,
    required: BTreeMap<&'a str, BTreeMap<Uuid, usize>>,
    broken: BTreeMap<Uuid, &'a str>,
    broken_users: BTreeMap<Uuid, &'a str>,
    broken_paths: BTreeSet<&'a str>,
    unknown: Option<String>,
}
fn refs(entry: &Entry) -> Result<Vec<Reference>, String> {
    crate::content::required_references(entry).or_stop()
}
impl<'a> Notes<'a> {
    fn read(folder: &'a crate::content::Folder, d: Option<&Destinations>) -> Result<Self, String> {
        let mut n = Notes {
            unknown: folder.unknown().next().map(|e| unreadable_words(&e.path)),
            ..Default::default()
        };
        let mut keys = d.map(|d| d.keys.clone()).unwrap_or_default();
        for e in folder.entries.iter().chain(folder.broken()) {
            if let Some(key) = &e.key {
                keys.entry(key.clone())
                    .or_default()
                    .insert(e.id, e.path.clone());
            }
        }
        for (e, broken) in folder
            .entries
            .iter()
            .map(|e| (e, false))
            .chain(folder.broken().map(|e| (e, true)))
        {
            let path = e.path.as_str();
            if broken {
                n.broken.entry(e.id).or_insert(path);
                n.broken_paths.insert(path);
            } else {
                n.by_id.entry(e.id).or_default().push(e);
                n.by_path.insert(path, e);
            }
            for reference in refs(e)? {
                let id = match reference {
                    Reference::Id(id) => id,
                    Reference::Key(k) => match keys.get(&k) {
                        Some(group) if group.len() == 1 => *group.first_key_value().unwrap().0,
                        Some(group) => {
                            let paths = group.values().cloned().collect::<Vec<_>>().join(" and ");
                            return Err(format!("{path}: the key {k} names {paths}, so Splat cannot tell which one it needs."));
                        }
                        None if d.is_none() => continue,
                        None => builtin_keys()?.get(k.as_str()).copied().ok_or_else(|| {
                            format!("{path}: no note of the campaign or of its packages has the key {k}, so Splat cannot tell what it needs.")
                        })?,
                    },
                };
                if broken {
                    n.broken_users.entry(id).or_insert(path);
                } else {
                    let count = n.required.entry(path).or_default().entry(id).or_default();
                    if *count == 0 {
                        n.users.entry(id).or_default().push(e);
                    }
                    *count += 1;
                }
            }
        }
        Ok(n)
    }
    fn here(&self, id: Uuid) -> Option<&'a Entry> {
        self.by_id.get(&id)?.first().copied()
    }
    fn several(&self, id: Uuid) -> Option<String> {
        let paths: Vec<_> = self
            .by_id
            .get(&id)
            .into_iter()
            .flatten()
            .map(|e| e.path.as_str())
            .chain(self.broken.get(&id).copied())
            .collect();
        several_notes(&paths)
    }
    fn problem(&self, id: Uuid) -> Option<String> {
        self.unknown.clone().or_else(|| {
            self.broken_users
                .get(&id)
                .or_else(|| self.broken.get(&id))
                .map(|p| unreadable_words(p))
        })
    }
    fn unused(&self, id: Uuid) -> bool {
        !self.users.contains_key(&id)
            && (self.unknown.is_some() || !self.broken_users.contains_key(&id))
    }
    fn misplaced(&self, id: Uuid, path: &str) -> Option<String> {
        match self.by_path.get(path) {
            Some(e) if e.id == id => None,
            Some(e) => Some(format!("Another note, {}, is at {path}.", e.name)),
            None if self.broken_paths.contains(path) => Some(unreadable_words(path)),
            None => self
                .here(id)
                .map(|e| format!("Its note is at {}, not at {path}.", e.path)),
        }
    }
}
fn builtin_keys() -> Result<&'static BTreeMap<&'static str, Uuid>, String> {
    static KEYS: OnceLock<Result<BTreeMap<&'static str, Uuid>, String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        Ok(crate::content::builtin::catalogue_entries()?
            .filter_map(|entry| Some((entry.key.as_deref()?, entry.id)))
            .collect())
    })
    .as_ref()
    .map_err(Clone::clone)
}

const OUTSIDE: &str = "It is outside the campaign package.";
fn package_path(campaign: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    if !in_folder(relative)
        || !crate::content::is_note_file(path)
        || !path
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
        || path
            .ancestors()
            .skip(1)
            .any(|p| !p.as_os_str().is_empty() && campaign.join(p).is_symlink())
    {
        return Err(OUTSIDE.into());
    }
    Ok(campaign.join(path))
}
fn check_with(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    manifest: &Manifest,
) -> Result<Vec<Proposal>, String> {
    if manifest.previous.is_none() {
        return Ok(Vec::new());
    }
    let folder = destinations.campaign_folder(campaign)?;
    let notes = Notes::read(&folder, Some(destinations))?;
    let cached = records.iter().map(|r| r.definition.splat_id).collect();
    let unreadable = notes.unknown.clone();
    let words = source_words(records);
    let mut proposals = Vec::new();
    let assigned = manifest.assignments();
    let mut pending = BTreeSet::new();
    let mut aliases = Vec::new();
    let mut carried = BTreeMap::<String, BTreeSet<Uuid>>::new();
    for record in records {
        let id = record.definition.splat_id;
        let sheet = notes.here(id);
        let mut definitions = match record.content_notes() {
            Err(_) if sheet.is_none() => continue,
            result => result?,
        };
        let creature = definitions.pop().ok_or("Missing creature")?;
        let mut targets = BTreeMap::new();
        for note in definitions {
            if let Some(key) = note.sources.iter().find_map(|s| assigned.get(s)?.first()) {
                targets.insert(note.entry.id, &manifest.routes[key]);
            }
            for source in &note.sources {
                carried.entry(source.clone()).or_default().insert(id);
            }
            if note.sources.len() > 1 {
                aliases.push(note.sources);
            }
        }
        let Some(sheet) = sheet else { continue };
        if targets.is_empty() {
            continue;
        }
        let mut actual = notes
            .required
            .get(sheet.path.as_str())
            .cloned()
            .unwrap_or_default();
        let mut expected = BTreeSet::new();
        let mut away = None;
        for reference in refs(&creature.entry)? {
            let Reference::Id(source) = reference else {
                continue;
            };
            let Some(route) = targets.get(&source) else {
                continue;
            };
            let count = actual.entry(route.id).or_default();
            if *count > 0 {
                *count -= 1;
                continue;
            }
            expected.insert(route.id);
            if let Some(package) = route.package()
                && let Err(error) = destinations.target(package, route.id)
            {
                away = Some(error);
            }
        }
        if !expected.is_empty() {
            pending.extend(expected.iter().copied());
            let blocked = unreadable
                .clone()
                .or_else(|| notes.several(sheet.id))
                .or_else(|| blocker(sheet, &cached))
                .or(away);
            proposals.push(Proposal {
                key: format!("sheet:{}", sheet.id),
                name: sheet.name.clone(),
                kind: "character sheet".into(),
                change: Move::UpdateSheet,
                review_file: Some((sheet.id, sheet.path.clone())),
                blocked,
                expected,
                sheets: BTreeSet::from([sheet.id]),
                ..Proposal::new("", "", "", Move::UpdateSheet, None)
            });
        }
    }
    let owner = destinations.owner(campaign)?;
    let mut taken = BTreeSet::new();
    let file = |e: &Entry| (e.id, e.path.clone());
    let user_block = |id| {
        notes
            .users
            .get(&id)
            .into_iter()
            .flatten()
            .find_map(|e| blocker(e, &cached).map(|why| (file(e), why)))
    };
    let local = |r: &Route| {
        notes
            .by_path
            .get(r.path()?)
            .copied()
            .filter(|e| e.id == r.id)
    };
    for (keys, sources) in local_groups(manifest, &assigned).into_values() {
        let key = sources
            .iter()
            .find(|k| manifest.routes.contains_key(*k))
            .unwrap_or(&sources[0]);
        let first = &manifest.routes[keys[0]];
        if unreadable.is_none() && keys.iter().all(|k| notes.unused(manifest.routes[*k].id)) {
            continue;
        }
        let dest = destination(destinations, &sources, &first.kind, &words);
        if dest.is_empty() {
            continue;
        }
        let mut p = Proposal::new(key, &first.name, &first.kind, Move::Unknown, None);
        for k in keys {
            let r = &manifest.routes[k];
            taken.insert(k.clone());
            // Check even a hidden source. shared() reads its original path.
            let path = r.path().unwrap();
            let problem = folder
                .other_campaigns
                .check_destination(path)
                .err()
                .or_else(|| notes.problem(r.id))
                .or_else(|| notes.several(r.id))
                .or_else(|| notes.misplaced(r.id, path))
                .or_else(|| local(r).and_then(|e| kept_note(campaign, e)))
                .or_else(|| user_block(r.id).map(|(_, why)| why));
            if problem.is_some() && p.review_file.is_none() {
                p.review_file = local(r).map(file);
            }
            p.blocked = p.blocked.or(problem);
            p.from.push((k.clone(), r.clone()));
        }
        p.change = Move::ToPackage(
            dest.iter()
                .map(|e| e.label())
                .collect::<Vec<_>>()
                .join(", "),
        );
        if let [found] = dest.as_slice() {
            p.target = Some(found.path.clone());
            p.to = Some(Route::shared(
                &first.name,
                &first.kind,
                found,
                &campaign.join("Characters/D&D Beyond"),
                sources,
            ));
            p.blocked = p
                .blocked
                .take()
                .or_else(|| p.shared(campaign, destinations, &mut BTreeMap::new()).err());
        } else {
            let ids = sources.join(", ");
            p.blocked.get_or_insert_with(|| {
                format!(
                    "More than one note fits. List {ids} in {DNDBEYOND_IDS} on the right note only."
                )
            });
        }
        if p.blocked.is_some() {
            p.review_file = p.review_file.or_else(|| local(first).map(file));
        }
        proposals.push(p);
    }
    let mut returns = return_groups(manifest, destinations, &aliases);
    taken.extend(returns.values().flatten().cloned());
    let mut routed = BTreeSet::new();
    for (key, r) in &manifest.routes {
        routed.insert(r.id);
        if taken.contains(key) {
            continue;
        }
        let mut p = Proposal::new(key, &r.name, &r.kind, Move::Unknown, notes.problem(r.id));
        p.from.push((key.clone(), r.clone()));
        let back = destinations.returning(r);
        if notes.unused(r.id) && !pending.contains(&r.id) {
            p.change = Move::Forget;
            if r.path().is_some() {
                p.blocked = p.blocked.or_else(|| notes.several(r.id));
                p.note = local(r).map(file);
            }
        } else if r.path().is_some() && local(r).is_none() && p.blocked.is_some() {
        } else if let Return::Hold(why) = back {
            p.blocked.get_or_insert_with(|| why.to_owned());
        } else if matches!(back, Return::Move) {
            p.change = Move::ToCampaign;
            let id = campaign_entry_id(owner, key);
            let path = note_path_for(&r.kind, &r.name, id);
            p.blocked = p
                .blocked
                .or_else(|| notes.several(id))
                .or_else(|| notes.broken.get(&id).map(|p| unreadable_words(p)))
                .or_else(|| notes.here(id).and_then(|_| notes.misplaced(id, &path)));
            let mut sources = r.sources.clone();
            for alias in returns.remove(key).unwrap_or_default() {
                let other = &manifest.routes[&alias];
                sources.extend_from_slice(&other.sources);
                p.from.push((alias, other.clone()));
            }
            sources.sort();
            sources.dedup();
            p.target = Some(campaign.join(&path));
            p.to = Some(Route {
                id,
                place: Place::Campaign { path },
                sources,
                ..r.clone()
            });
        } else {
            continue;
        }
        if p.blocked.is_none()
            && let Some((file, why)) = user_block(r.id)
        {
            p.review_file = Some(file);
            p.blocked = Some(why);
        }
        proposals.push(p);
    }
    for e in &folder.entries {
        if in_folder(&e.path) && !is_manifest(e) && notes.unused(e.id) && routed.insert(e.id) {
            let mut p = Proposal::new(
                &format!("{UNROUTED}{}", e.id),
                &e.name,
                &e.kind,
                Move::Forget,
                notes.several(e.id).or_else(|| unreadable.clone()),
            );
            p.note = Some(file(e));
            proposals.push(p)
        }
    }
    for p in &mut proposals {
        if let Some(to) = &p.to {
            for source in &to.sources {
                for &id in carried.get(source).into_iter().flatten() {
                    if notes.here(id).is_some() {
                        p.sheets.insert(id);
                    } else if let Some(path) = notes.broken.get(&id) {
                        p.blocked.get_or_insert_with(|| unreadable_words(path));
                    }
                }
            }
            for (_, route) in &p.from {
                for e in notes.users.get(&route.id).into_iter().flatten() {
                    if cached.contains(&e.id) {
                        p.sheets.insert(e.id);
                    }
                }
            }
        }
        if let Some((_, path)) = &p.note {
            p.blocked = p
                .blocked
                .take()
                .or_else(|| package_path(campaign, path).err())
                .or_else(|| kept_note(campaign, notes.by_path[path.as_str()]));
            if p.blocked.is_some() {
                p.review_file = p.note.clone()
            }
        }
    }
    Ok(proposals)
}
fn unreadable_words(path: &str) -> String {
    format!("{path} cannot be read, so Splat cannot tell whether it uses this.")
}
fn no_saved_data(name: &str) -> String {
    format!("{name} has no saved D&D Beyond data. Read the sheet first.")
}
fn several_notes(paths: &[&str]) -> Option<String> {
    (paths.len() > 1).then(|| {
        format!(
            "{} notes have this identity: {}. Keep one.",
            paths.len(),
            paths.join(", ")
        )
    })
}
fn blocker(entry: &Entry, cached: &BTreeSet<Uuid>) -> Option<String> {
    if entry.kind != "creature" || !entry.fields.contains_key("splat_external") {
        Some(format!(
            "{} refers to it, and Splat cannot change that note.",
            entry.name
        ))
    } else if !cached.contains(&entry.id) {
        Some(no_saved_data(&entry.name))
    } else {
        None
    }
}
fn kept_note(campaign: &Path, note: &Entry) -> Option<String> {
    let text = fs::read_to_string(campaign.join(&note.path)).ok()?;
    kept(&super::campaign::parts(&text))
}
fn kept(copy: &crate::content::generated::Parts) -> Option<String> {
    if !copy.intact {
        Some("It has local edits.".into())
    } else if copy.notes() != Some(super::campaign::PERSONAL_NOTES) {
        Some("It has personal notes.".into())
    } else {
        None
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "an Apply’s lines say what was done; a caller that drops them tells the DM nothing"]
pub struct Applied {
    lines: Vec<Line>,
    writes: Arc<Writes>,
    campaign: PathBuf,
    owner: Option<Uuid>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub proposal: Proposal,
    pub outcome: Outcome,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Moved,
    Removed {
        archived: Option<PathBuf>,
    },
    Stale,
    NotDone {
        reason: String,
        added: Option<PathBuf>,
        archived: Option<PathBuf>,
    },
}
impl Outcome {
    fn not_done(reason: impl Into<String>) -> Self {
        Self::NotDone {
            reason: reason.into(),
            added: None,
            archived: None,
        }
    }
}
impl Applied {
    #[cfg(any(test, feature = "test-support"))]
    pub fn of_lines(lines: Vec<Line>) -> Self {
        Self {
            lines,
            writes: Arc::default(),
            campaign: PathBuf::new(),
            owner: None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn not_known_for_tests(lines: Vec<Line>, path: &Path, why: NotKnown) -> Self {
        let mut writes = Writes::default();
        writes.mark_not_known(path, why);
        Self {
            lines,
            writes: Arc::new(writes),
            campaign: PathBuf::new(),
            owner: None,
        }
    }

    pub fn lines(&self) -> &[Line] {
        self.lines.as_slice()
    }

    pub fn wrote(&self) -> bool {
        !self.writes.is_empty()
    }

    pub fn undoable(&self) -> bool {
        self.wrote() && self.writes.not_known().is_none()
    }

    pub fn not_known(&self) -> Option<(&Path, NotKnown)> {
        self.writes.not_known()
    }

    pub fn changed(&self) -> impl Iterator<Item = &Path> {
        self.writes.paths()
    }

    pub fn undo(&self) -> Undone {
        let _saving = saving();
        let needed = |changes: &[_]| still_needed(&self.campaign, self.owner, changes);
        splat_campaign::history::or_stop(|| self.writes.undo(needed))
    }

    #[must_use = "the count of what was done is the only reason to ask for it"]
    pub fn done(&self) -> usize {
        self.lines()
            .iter()
            .filter(|line| matches!(line.outcome, Outcome::Moved | Outcome::Removed { .. }))
            .count()
    }
}

pub fn apply(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
) -> Applied {
    apply_with(saving(), campaign, destinations, records, reviewed)
}
fn apply_with(
    mut lock: Saving,
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
) -> Applied {
    let mut results = vec![None; reviewed.len()];
    let result = apply_lines(
        &mut lock,
        campaign,
        destinations,
        records,
        reviewed,
        &mut results,
    );
    let writes = lock.writes;
    let error = result.err().unwrap_or_else(|| "Apply stopped.".into());
    let lines = reviewed
        .iter()
        .cloned()
        .zip(results)
        .map(|(proposal, o)| Line {
            proposal,
            outcome: o.unwrap_or_else(|| Outcome::not_done(&error)),
        })
        .collect();
    Applied {
        lines,
        writes: Arc::new(writes),
        campaign: campaign.to_owned(),
        owner: destinations.campaign,
    }
}
fn still_needed(campaign: &Path, owner: Option<Uuid>, changes: &[Change]) -> Option<Undone> {
    let relative = |path: &Path| {
        path.strip_prefix(campaign)
            .ok()
            .map(|relative| relative.to_string_lossy().into_owned())
            .filter(|relative| crate::content::is_note_file(Path::new(relative)))
    };
    let parsed = |path: &Path, bytes: Option<&[u8]>| {
        let text = std::str::from_utf8(bytes?).ok()?;
        Entry::parse(&relative(path)?, text).ok()
    };
    let removed: Vec<(&Change, Uuid)> = changes
        .iter()
        .filter(|change| change.after.is_none())
        .filter_map(|change| Some((change, parsed(&change.path, change.before.as_deref())?.id)))
        .collect();
    let touched: BTreeSet<String> = changes
        .iter()
        .filter_map(|change| relative(&change.path))
        .collect();
    if touched.is_empty() {
        return None;
    }
    let folder = match crate::content::read_campaign(campaign, owner) {
        Ok(f) => f,
        Err(e) => return Some(Undone::Refused(e)),
    };
    for path in &touched {
        if let Err(e) = folder.other_campaigns.check_destination(path) {
            return Some(Undone::Refused(e));
        }
    }
    if removed.is_empty() {
        return None;
    }
    let notes = match Notes::read(&folder, None) {
        Ok(n) => n,
        Err(e) => return Some(Undone::Refused(e)),
    };
    let restored: Vec<Entry> = changes
        .iter()
        .filter_map(|change| parsed(&change.path, change.after.as_deref()))
        .collect();
    for (change, id) in removed {
        let kept = notes
            .by_id
            .get(&id)
            .into_iter()
            .flatten()
            .any(|entry| !touched.contains(&entry.path))
            || restored.iter().any(|entry| entry.id == id);
        if kept {
            continue;
        }

        if let Some(e) = notes.problem(id) {
            return Some(Undone::Refused(e));
        }
        let mut users = notes.users.get(&id).into_iter().flatten();
        if let Some(user) = users.find(|entry| !touched.contains(&entry.path)) {
            return Some(Undone::Needed {
                note: change.path.clone(),
                user: user.name.clone(),
            });
        }
    }
    None
}

fn apply_lines(
    lock: &mut Saving,
    campaign: &Path,
    d: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
    results: &mut [Option<Outcome>],
) -> Result<(), String> {
    let manifest = Manifest::read(lock, campaign)?;
    let fresh = check_with(campaign, d, records, &manifest)?;
    let mut moves = BTreeMap::new();
    let mut removals = vec![];
    let mut seen = BTreeSet::new();
    for (i, p) in reviewed.iter().enumerate() {
        if !seen.insert(&p.key) || p.blocked.is_some() || !fresh.contains(p) {
            results[i] = Some(
                p.target_problem(d)
                    .map_or(Outcome::Stale, Outcome::not_done),
            );
        } else if p.change == Move::Forget {
            removals.push(i);
        } else {
            moves.insert(i, &p.sheets);
        }
    }
    let mut shared = BTreeSet::new();
    // Retry the remaining moves without any that would affect an unsavable sheet.
    while !moves.is_empty() {
        let mut planned = manifest.clone();
        let mut writes = BTreeMap::new();
        let mut targets = BTreeSet::new();
        let mut adding = BTreeSet::new();
        for &i in moves.keys() {
            let p = &reviewed[i];
            if let Some(to) = &p.to {
                match p.shared(campaign, d, &mut writes) {
                    Ok(true) => {
                        adding.insert(i);
                    }
                    Ok(false) => (),
                    Err(e) => {
                        results[i] = Some(Outcome::not_done(e));
                        continue;
                    }
                }
                for (key, _) in &p.from {
                    planned.routes.remove(key);
                }
                planned.routes.insert(p.key.clone(), to.clone());
                targets.extend(p.target.iter().cloned());
            }
        }
        let count = moves.len();
        moves.retain(|i, _| results[*i].is_none());
        if moves.len() < count {
            continue;
        }
        let mut local = BTreeMap::new();
        for r in records {
            let id = r.definition.splat_id;
            if !moves.values().any(|ids| ids.contains(&id)) {
                continue;
            }
            match r.plan(campaign, d, &[], planned.clone(), Some(&targets)) {
                Ok(files) => {
                    for note in files {
                        if matches!(note.mode, super::campaign::Mode::Generated(_))
                            && targets.contains(&note.path)
                        {
                            local.entry(note.path.clone()).or_insert(note);
                        }
                    }
                }
                Err(error) => {
                    let name = &r.definition.splat_name;
                    for (&i, ids) in &moves {
                        if ids.contains(&id) && results[i].is_none() {
                            results[i] = Some(Outcome::not_done(format!("{name}: {error}")))
                        }
                    }
                }
            }
        }
        moves.retain(|i, _| results[*i].is_none());
        if moves.len() < count {
            continue;
        }
        for &i in moves.keys() {
            let p = &reviewed[i];
            if p.change == Move::ToCampaign && !local.contains_key(p.target.as_ref().unwrap()) {
                planned.routes.extend(p.from.clone());
            }
        }
        let mut written = BTreeSet::new();
        let commit = || {
            let routes = planned.routes != manifest.routes;
            // The routes can have a comment with no place. Then no file changes.
            if routes {
                planned.text(d.owner(campaign)?)?;
            }
            Note::check_packages(writes.values())?;
            for (path, n) in writes.into_iter().chain(local) {
                replaced(&path, n.publish(lock)?)?;
                written.insert(path);
            }
            if routes {
                planned.write(lock, campaign, d.owner(campaign)?)?;
            }
            Ok::<_, String>(())
        };
        if let Err(reason) = commit() {
            for &i in moves.keys() {
                let added = reviewed[i]
                    .target
                    .clone()
                    .filter(|p| adding.contains(&i) && written.contains(p));
                results[i] = Some(Outcome::NotDone {
                    reason: reason.clone(),
                    added,
                    archived: None,
                });
            }
            return Err(reason);
        }
        shared.extend(
            moves
                .keys()
                .filter(|i| matches!(reviewed[**i].change, Move::ToPackage(_)))
                .filter_map(|i| reviewed[*i].target.clone()),
        );
        break;
    }

    let mut failed = BTreeMap::new();
    for record in records {
        let id = record.definition.splat_id;
        if moves.values().any(|ids| ids.contains(&id))
            && let Err(error) = record.publish(lock, campaign, d, &[], Some(&shared))
        {
            failed.insert(id,format!("The routes are in place. Splat could not finish saving {}. {error} Review the package again.",record.definition.splat_name));
        }
    }
    for (i, ids) in moves {
        results[i] = Some(
            ids.iter()
                .find_map(|id| failed.get(id))
                .map_or(Outcome::Moved, Outcome::not_done),
        );
    }
    if removals.is_empty() {
        return Ok(());
    }

    let mut manifest = Manifest::read(lock, campaign)?;
    let fresh = check_with(campaign, d, records, &manifest)?;
    let mut archives = BTreeMap::new();
    let mut changed = vec![];
    for i in removals {
        let p = &reviewed[i];
        let mut remove = || {
            if !fresh.contains(p) {
                return Err(Outcome::Stale);
            }
            if !p.from.is_empty() {
                let mut next = manifest.clone();
                next.routes.remove(&p.key);
                next.text(Uuid::nil()).map_err(Outcome::not_done)?;
            }
            let Some((id, path)) = &p.note else {
                return Ok(None);
            };
            if !archives.contains_key(path) {
                let target = package_path(campaign, path).map_err(Outcome::not_done)?;
                let text = fs::read_to_string(&target)
                    .map_err(splat_content::file_fault::on_read(&target))
                    .map_err(Outcome::not_done)?;
                let copy = super::campaign::parts(&text);
                if let Some(e) = kept(&copy) {
                    return Err(Outcome::not_done(e));
                }
                if Entry::parse(path, copy.generated()).map(|e| e.id) != Ok(*id) {
                    return Err(Outcome::not_done("Another note is at its path."));
                }
                let archive = super::campaign::archive_copy(lock, &target, &text)
                    .map_err(|e| Outcome::not_done(e.to_string()))?;
                let result = replaced(&target, lock.remove(&target, text.as_bytes(), &archive));

                if let Err(reason) = result {
                    return Err(Outcome::NotDone {
                        reason,
                        added: None,
                        archived: Some(archive),
                    });
                }
                archives.insert(path.clone(), archive);
            }
            Ok(archives.get(path).cloned())
        };
        results[i] = Some(match remove() {
            Err(o) => o,
            Ok(archived) => {
                if !p.from.is_empty() {
                    manifest.routes.remove(&p.key);
                    changed.push(i);
                }
                Outcome::Removed { archived }
            }
        });
    }
    if !changed.is_empty()
        && let Err(reason) = manifest.write(lock, campaign, Uuid::nil())
    {
        for i in changed {
            if let Some(Outcome::Removed { archived }) = results[i].take() {
                results[i] = Some(Outcome::NotDone {
                    reason: reason.clone(),
                    added: None,
                    archived,
                })
            }
        }
    }
    Ok(())
}
pub(super) fn replace(
    saving: &mut Saving,
    path: &Path,
    previous: Option<&str>,
    text: &str,
) -> Result<(), String> {
    replaced(
        path,
        saving.write(path, previous.map(str::as_bytes), text.as_bytes()),
    )
}
fn replaced(path: &Path, outcome: splat_campaign::file_batch::Written) -> Result<(), String> {
    outcome.map_err(|why| why.words(path))
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::super::tests::{campaign_file, sample};
    use super::*;
    const WORDS: &str = "A slim wand of dark wood that hums when held.";
    const CAMPAIGN: Uuid = Uuid::from_u128(1);
    const PACKAGE: Uuid = Uuid::from_u128(2);
    const WAND: Uuid = Uuid::from_u128(3);
    const IDENTITY: &str = "item:1:8";
    const LISTED: &str = "splat_dndbeyond_ids:\n- item:1:8\n";
    const BROKEN_GAME: &str = "---\nsplat_schema: 2\nsplat_id: wrong\nsplat_kind: campaign\nsplat_name: Other\nsplat_namespace: other\n---\n";
    fn save_sheet(campaign: &Path, destinations: &Destinations, record: &EntitySnapshot) {
        record
            .save_campaign_copy_to(campaign, destinations)
            .unwrap();
    }
    fn read_manifest(campaign: &Path) -> Manifest {
        Manifest::read(&saving(), campaign).unwrap()
    }
    fn review(
        campaign: &Path,
        destinations: &Destinations,
        records: &[EntitySnapshot],
    ) -> Vec<Proposal> {
        check(campaign, destinations, records).unwrap()
    }
    fn remove_unused(campaign: &Path, destinations: &Destinations, records: &[EntitySnapshot]) {
        let rows: Vec<_> = review(campaign, destinations, records)
            .into_iter()
            .filter(|p| p.change == Move::Forget)
            .collect();
        assert!(!rows.is_empty());
        let result = apply(campaign, destinations, records, &rows);
        assert_eq!(result.done(), rows.len(), "{result:?}");
    }
    fn with_words() -> EntitySnapshot {
        let mut record = sample();
        for item in &mut record.inventory {
            item.definition["description"] = json!(format!("<p>{WORDS}</p>"));
            item.definition["definitionKey"] = json!("1:8");
        }
        record
    }
    fn package_note(extra: &str, words: &str) -> String {
        crate::content::formats::fixture(
            "Fixture.md",
            &format!("splat_id: {WAND}\nsplat_kind: item\nsplat_key: test:items/wand\nsplat_name: Rod\nsplat_item:\n  category: gear\n{extra}"),
            &format!("\n# Rod\n\n## Source text\n\n*Gear*\n\n{words}\n"),
        ).expect("schema-2 fixture")
    }
    fn package_with(root: &Path, extra: &str, words: &str) -> PathBuf {
        let folder = root.join("package");
        fs::create_dir_all(folder.join("Items")).unwrap();
        fs::write(
            folder.join("Package.md"),
            crate::content::formats::fixture("Fixture.md", &format!("splat_id: {PACKAGE}\nsplat_kind: package\nsplat_name: Test\nsplat_namespace: test\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        fs::write(folder.join("Items/Rod.md"), package_note(extra, words)).unwrap();
        folder
    }
    fn package(root: &Path) -> PathBuf {
        package_with(root, LISTED, "Other words entirely, about a different rod.")
    }
    fn campaign_with_listed_rod() -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let campaign = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let folder = package(shared.path());
        (campaign, shared, folder)
    }
    fn enabled(folder: &Path) -> Destinations {
        Destinations::new(CAMPAIGN, vec![choice(folder, PACKAGE)])
    }
    fn choice(folder: &Path, id: Uuid) -> EnabledPackage {
        EnabledPackage {
            id,
            name: "Test".into(),
            path: folder.to_owned(),
            only: None,
        }
    }
    fn none() -> Destinations {
        Destinations::new(CAMPAIGN, Vec::new())
    }
    fn sheet_uses(record: &EntitySnapshot, campaign: &Path, id: Uuid) -> bool {
        let text = fs::read_to_string(record.campaign_path(campaign)).unwrap();
        text.contains(&id.to_string())
    }
    fn campaign_notes(campaign: &Path, kind: &str) -> Vec<PathBuf> {
        let (entries, _) = crate::content::read_directory(campaign).unwrap();
        entries
            .iter()
            .filter(|entry| entry.kind == kind && in_folder(&entry.path))
            .map(|entry| campaign.join(&entry.path))
            .collect()
    }
    fn outcomes(applied: &Applied, reviewed: &[Proposal]) -> Vec<Outcome> {
        assert_eq!(
            applied
                .lines()
                .iter()
                .map(|line| &line.proposal)
                .collect::<Vec<_>>(),
            reviewed.iter().collect::<Vec<_>>(),
            "one line per reviewed proposal"
        );
        applied
            .lines()
            .iter()
            .map(|line| line.outcome.clone())
            .collect()
    }
    fn to_rod() -> Move {
        Move::ToPackage("Rod (Test)".into())
    }
    #[test]
    fn package_review_resolves_builtin_creature_keys() {
        let (campaign, shared) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let destinations = enabled(&package_with(shared.path(), "", WORDS));
        let records = [with_words()];
        let root = campaign.path();
        save_sheet(root, &destinations, &records[0]);
        let npc = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_type: npc\nsplat_name: Advocate\nsplat_stat_block: dnd2024:creatures/noble\n---\n",
            Uuid::from_u128(4)
        );
        fs::write(root.join("Advocate.md"), npc).unwrap();

        let rows = check(root, &destinations, &records);
        assert!(
            matches!(&rows, Ok(rows) if rows.len() == 1 && rows[0].change == to_rod() && rows[0].blocked.is_none()),
            "A built-in creature reference must allow the package review: {rows:?}"
        );
    }
    #[test]
    fn matching_words_alone_only_suggest_a_move_and_applying_it_writes_the_id() {
        let (campaign, shared) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = package_with(shared.path(), "", WORDS);
        let _registered = crate::content::keep_campaign_reader(&folder, None);
        let destinations = enabled(&folder);
        let records = [with_words()];
        save_sheet(campaign.path(), &destinations, &records[0]);
        assert!(!sheet_uses(&records[0], campaign.path(), WAND));
        assert_eq!(
            fs::read_to_string(folder.join("Items/Rod.md")).unwrap(),
            package_note("", WORDS)
        );
        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].key, IDENTITY);
        assert_eq!(proposals[0].change, to_rod());
        let keys = proposals.clone();
        let old = campaign_notes(campaign.path(), "item").remove(0);
        let manifest = folder.join("Package.md");
        let owner = fs::read_to_string(&manifest).unwrap();
        fs::write(
            &manifest,
            owner.replace(&PACKAGE.to_string(), &Uuid::from_u128(99).to_string()),
        )
        .unwrap();
        let before = (tree(campaign.path()), tree(&folder));
        let refused = apply(campaign.path(), &destinations, &records, &keys);
        assert!(
            refused.done() == 0 && (tree(campaign.path()), tree(&folder)) == before,
            "Apply leaves both folders alone when the package owner changed"
        );
        fs::write(&manifest, &owner).unwrap();
        let folders = || (tree(campaign.path()), tree(&folder));
        let hold = |d: &Destinations| {
            let before = folders();
            let rows = review(campaign.path(), d, &records);
            assert!(
                rows.iter().any(|row| row.change == to_rod()
                    && row
                        .blocked
                        .as_deref()
                        .is_some_and(|why| why.contains("Items/Rod.md"))),
                "Review must name the shared item in the other campaign: {rows:?}"
            );
            let result = apply(campaign.path(), d, &records, &keys);
            assert!(
                matches!(&result.lines()[0].outcome, Outcome::NotDone { reason, .. } if reason.contains("Items/Rod.md"))
                    && !result.wrote()
                    && folders() == before,
                "Apply must name the shared item and leave both folders alone: {result:?}"
            );
        };
        let items = folder.join("Items");
        let game = campaign_file(&items, Uuid::new_v4());
        hold(&destinations);
        // Discovery excludes the whole folder when the catalogue sees two owners.
        let mixed = enabled(&folder);
        assert!(review(campaign.path(), &mixed, &records).is_empty());
        let before = folders();
        let skipped = apply(campaign.path(), &mixed, &records, &keys);
        assert!(
            matches!(&skipped.lines()[0].outcome, Outcome::NotDone { reason, .. } if reason.contains("Items/Rod.md"))
                && !skipped.wrote()
                && folders() == before,
            "a stale Apply must name the note removed from the catalogue"
        );
        fs::write(&game, "").unwrap();
        hold(&enabled(&folder));
        fs::remove_file(&game).unwrap();
        let other = items.join("Other.md");
        fs::write(&other, BROKEN_GAME).unwrap();
        hold(&enabled(&folder));
        fs::remove_file(&other).unwrap();
        // An unrelated branch does not claim the destination of a prepared move.
        let sibling = folder.join("Other");
        fs::create_dir(&sibling).unwrap();
        campaign_file(&sibling, Uuid::new_v4());
        fs::write(
            sibling.join("Package.md"),
            owner.replace(&PACKAGE.to_string(), &Uuid::new_v4().to_string()),
        )
        .unwrap();
        let start = folders();
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert_eq!(outcomes(&applied, &keys), [Outcome::Moved]);
        assert!(old.exists());
        assert!(sheet_uses(&records[0], campaign.path(), WAND));
        let text = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let entry = Entry::parse("Rod.md", &text).unwrap();
        assert_eq!(listed_ids(&entry), [IDENTITY]);
        let refuse = |file: &str| {
            let before = folders();
            let result = applied.undo();
            assert!(
                matches!(&result, Undone::Refused(why) if why.contains(file))
                    && folders() == before,
                "Undo must name {file} and keep both folders: {result:?}"
            );
        };
        fs::write(
            &manifest,
            owner.replace(&PACKAGE.to_string(), &Uuid::new_v4().to_string()),
        )
        .unwrap();
        refuse("Package.md");
        fs::remove_file(&manifest).unwrap();
        refuse("Package.md");
        fs::write(&manifest, owner).unwrap();
        let game = campaign_file(&items, Uuid::new_v4());
        refuse("Items/Rod.md");
        fs::write(&game, "").unwrap();
        refuse("Items/Rod.md");
        fs::remove_file(game).unwrap();
        let unrelated = sibling.join("DM.md");
        fs::write(&unrelated, "Keep these words.\n").unwrap();
        assert!(matches!(applied.undo(), Undone::Done { .. }));
        assert_eq!(
            fs::read_to_string(&unrelated).unwrap(),
            "Keep these words.\n"
        );
        fs::remove_file(unrelated).unwrap();
        assert_eq!(folders(), start);
    }
    fn sheet_requires(record: &EntitySnapshot, campaign: &Path, id: Uuid) -> bool {
        let text = fs::read_to_string(record.campaign_path(campaign)).unwrap();
        let entry = Entry::parse("sheet.md", &text).unwrap();
        crate::content::required_references(&entry)
            .or_stop()
            .unwrap()
            .contains(&Reference::Id(id))
    }
    pub(in crate::character) fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
            for item in fs::read_dir(folder).unwrap().flatten() {
                let path = item.path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    let relative = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    found.insert(relative, fs::read(&path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(root, root, &mut found);
        found
    }
    pub(super) fn character(id: u64, name: &str, items: &[(u64, &str, &str)]) -> EntitySnapshot {
        let mut source = sample().source;
        source.raw["id"] = json!(id);
        source.raw["name"] = json!(name);
        source.computed["characterId"] = json!(id);
        source.computed["name"] = json!(name);
        source.raw["inventory"]=json!(items.iter().enumerate().map(|(at,(item,n,_))|json!({"id":100+at,"quantity":1,"definition":{"id":item,"entityTypeId":9,"name":n}})).collect::<Vec<_>>());
        let mut record = EntitySnapshot::from_beyond(
            source.raw,
            source.computed,
            "456",
            &id.to_string(),
            10,
            11,
        )
        .unwrap();
        for item in &mut record.inventory {
            let (id, _, words) = items
                .iter()
                .find(|(id, ..)| item.definition["id"] == json!(id))
                .unwrap();
            item.definition["description"] = json!(format!("<p>{words}</p>"));
            item.definition["definitionKey"] = json!(format!("1:{id}"));
        }
        record
    }
    #[test]
    fn a_review_finds_the_sheet_that_still_uses_the_old_definition() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let records = [with_words()];
        let root = campaign.path();
        save_sheet(root, &enabled(&folder), &records[0]);
        let proposals = review(root, &none(), &records);
        let before = tree(root);
        let mut lock = saving();
        lock.fail_at = Some(records[0].campaign_path(root));
        let stopped = apply_with(lock, root, &none(), &records, &proposals);
        assert!(
            matches!(&stopped.lines()[0].outcome, Outcome::NotDone {reason, ..} if reason.contains("Example")),
            "{stopped:?}"
        );
        let manifest = read_manifest(root);
        let route = &manifest.routes[IDENTITY];
        assert!(root.join(route.path().unwrap()).exists());
        assert!(sheet_requires(&records[0], root, WAND));
        let rows = review(root, &none(), &records);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].change, Move::UpdateSheet);
        let updated = apply(root, &none(), &records, &rows);
        assert_eq!(updated.done(), 1, "{updated:?}");
        assert!(sheet_requires(&records[0], root, route.id));
        assert!(review(root, &none(), &records).is_empty());
        assert!(matches!(updated.undo(), Undone::Done { .. }));
        assert!(matches!(stopped.undo(), Undone::Done { .. }));
        assert_eq!(tree(root), before);
    }
    #[test]
    fn both_sheets_follow_one_move_for_two_local_versions_of_the_same_item() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let root = campaign.path();
        let records = [
            with_words(),
            character(301, "Cedar", &[(8, "Wand", "A different description.")]),
        ];
        for record in &records {
            save_sheet(root, &none(), record);
        }
        let d = enabled(&folder);
        assert_eq!(campaign_notes(root, "item").len(), 2);
        let proposals = review(root, &d, &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].key, IDENTITY);
        let before = tree(root);
        let applied = apply(root, &d, &records, &proposals);
        assert_eq!(applied.done(), 1);
        for record in &records {
            assert!(sheet_requires(record, root, WAND));
        }
        assert!(matches!(applied.undo(), Undone::Done { .. }));
        assert_eq!(tree(root), before);
    }
    #[test]
    fn two_moves_to_one_note_record_what_each_added() {
        let (campaign, shared) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = package_with(
            shared.path(),
            "splat_dndbeyond_ids:\n- item:1:8\n- item:1:9\n",
            "Other words entirely, about a different rod.",
        );
        let records = [character(
            201,
            "Ash",
            &[
                (8, "Wand", WORDS),
                (
                    9,
                    "Staff",
                    "A tall staff of pale ash, carved with runes along its length.",
                ),
            ],
        )];
        save_sheet(campaign.path(), &none(), &records[0]);
        let proposals = review(campaign.path(), &enabled(&folder), &records);
        let keys: Vec<&str> = proposals.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["item:1:8", "item:1:9"], "{proposals:?}");
        let rod = folder.join("Items/Rod.md");
        let rod_before = fs::read_to_string(&rod).unwrap();
        let mut lock = saving();
        lock.fail_at = Some(campaign.path().join(MANIFEST));
        let applied = apply_with(
            lock,
            campaign.path(),
            &enabled(&folder),
            &records,
            &proposals,
        );
        let added: Vec<Option<PathBuf>> = outcomes(&applied, &proposals)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::NotDone { added, .. } => added,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_ne!(
            fs::read_to_string(&rod).unwrap(),
            rod_before,
            "the note took the wand"
        );
        assert_eq!(
            added,
            [Some(rod.clone()), None],
            "the staff added nothing of its own"
        );
        let game = campaign_file(rod.parent().unwrap(), Uuid::new_v4());
        let before = (tree(campaign.path()), tree(&folder));
        let undo = applied.undo();
        assert!(
            matches!(&undo, Undone::Refused(why) if why.contains("Items/Rod.md"))
                && (tree(campaign.path()), tree(&folder)) == before,
            "a partial Apply must check its only write before Undo: {undo:?}"
        );
        fs::remove_file(game).unwrap();
        assert!(matches!(applied.undo(), Undone::Done { .. }));
        assert_eq!(fs::read_to_string(rod).unwrap(), rod_before);
    }
    #[test]
    fn a_comment_on_a_route_stays_and_stops_only_the_removal_of_that_route() {
        let campaign = tempfile::tempdir().unwrap();
        let (root, destinations) = (campaign.path(), none());
        let items = [(1, "Rope", "Fifty feet."), (2, "Torch", "One hour.")];
        save_sheet(root, &destinations, &character(1, "Ana", &items));
        let manifest = root.join(MANIFEST);
        let text = fs::read_to_string(&manifest).unwrap();
        let commented = text.replacen("name: Rope\n", "name: Rope # mine\n", 1);
        assert_ne!(commented, text);
        fs::write(&manifest, &commented).unwrap();
        // A sync adds a route and saves each sheet.
        save_sheet(
            root,
            &destinations,
            &character(2, "Bo", &[(3, "Lamp", "Six hours.")]),
        );
        let synced = fs::read_to_string(&manifest).unwrap();
        assert!(synced.contains("name: Rope # mine\n") && synced.contains("name: Lamp\n"));

        let bare = [character(1, "Ana", &[]), character(2, "Bo", &[])];
        bare.iter().for_each(|r| save_sheet(root, &destinations, r));
        let mut keys = review(root, &destinations, &bare);
        keys.retain(|p| p.change == Move::Forget && p.kind == "item");
        assert_eq!(keys.len(), 3);
        let applied = apply(root, &destinations, &bare, &keys);
        for (key, outcome) in keys.iter().zip(outcomes(&applied, &keys)) {
            let gone = !root.join(&key.note.as_ref().unwrap().1).exists();
            match outcome {
                Outcome::Removed { .. } => assert!(gone && key.name != "Rope"),
                Outcome::NotDone {
                    reason,
                    archived: None,
                    ..
                } => {
                    assert!(!gone && key.name == "Rope");
                    assert!(
                        reason.starts_with(MANIFEST) && reason.contains("“# mine”"),
                        "{reason}"
                    );
                }
                other => panic!("{}: {other:?}", key.name),
            }
        }
        let after = fs::read_to_string(&manifest).unwrap();
        assert!(after.contains("name: Rope # mine\n") && !after.contains("name: Lamp\n"));
    }
    fn staff_note(id: Uuid, words: &str) -> String {
        package_note("splat_dndbeyond_ids:\n- item:1:9\n", words)
            .replace(&WAND.to_string(), &id.to_string())
            .replace("test:items/wand", "test:items/staff")
            .replace("Rod", "Staff")
    }
    #[test]
    fn a_shared_item_in_another_campaign_stops_the_sheet_before_its_first_write() {
        for routed in [false, true] {
            let (campaign, shared, folder) = campaign_with_listed_rod();
            let book = shared.path().join("second-book");
            let package = Uuid::new_v4();
            let owner = fs::read_to_string(folder.join("Package.md")).unwrap();
            fs::create_dir(&book).unwrap();
            fs::write(
                book.join("Package.md"),
                owner.replace(&PACKAGE.to_string(), &package.to_string()),
            )
            .unwrap();
            let _registered = crate::content::keep_campaign_reader(&book, None);
            let enabled = || {
                Destinations::new(
                    CAMPAIGN,
                    vec![choice(&folder, PACKAGE), choice(&book, package)],
                )
            };
            let root = campaign.path();
            campaign_file(root, CAMPAIGN);
            let rules = book.join("Rules");
            fs::create_dir(&rules).unwrap();
            let staff = rules.join("Staff.md");
            let id = Uuid::new_v4();
            let words = staff_note(id, WORDS);
            fs::write(&staff, &words).unwrap();
            let rod = folder.join("Items/Rod.md");
            let original = fs::read(&rod).unwrap();
            let record = character(201, "Ash", &[(8, "Wand", WORDS), (9, "Staff", WORDS)]);
            let batch = enabled();
            if routed {
                let just_staff = Destinations::new(CAMPAIGN, vec![choice(&book, package)]);
                save_sheet(root, &just_staff, &record);
                assert!(sheet_requires(&record, root, id));
                assert!(!sheet_requires(&record, root, WAND));
                let game = rules.join("Game.md");
                fs::write(&game, BROKEN_GAME).unwrap();
                let both = enabled();
                let before = tree(shared.path());
                let mut ash = record.clone();
                let saved_hp = || {
                    let text = fs::read_to_string(record.campaign_path(root)).unwrap();
                    let sheet = Entry::parse("Ash.md", &text).unwrap();
                    sheet.fields["splat_initial"]["hp"].as_i64()
                };
                let saved = [false, true].map(|replace| {
                    ash.initial.hp -= 1;
                    let result = if replace {
                        ash.overwrite_campaign_copy_to(root, &both, &[]).map(drop)
                    } else {
                        ash.save_campaign_copy_to(root, &both).map(drop)
                    };
                    assert_eq!(tree(shared.path()), before);
                    (result, saved_hp())
                });
                let records = [ash];
                let mut moves = review(root, &both, &records);
                moves.retain(|p| p.change == to_rod());
                assert_eq!(moves.len(), 1);
                assert!(moves[0].blocked.is_none());
                let untouched = tree(&book);
                let applied = apply(root, &both, &records, &moves);
                let hp = record.initial.hp;
                assert_eq!(
                    (saved, outcomes(&applied, &moves)),
                    (
                        [(Ok(()), Some(hp - 1)), (Ok(()), Some(hp - 2))],
                        vec![Outcome::Moved]
                    ),
                    "An unchanged Staff must allow HP updates and a move of Ash’s Wand"
                );
                assert_eq!(saved_hp(), Some(hp - 2));
                assert!(sheet_requires(&record, root, WAND) && sheet_requires(&record, root, id));
                assert_ne!(fs::read(&rod).unwrap(), original);
                assert_eq!(tree(&book), untouched);
                fs::remove_file(game).unwrap();
                // A regenerated package needs the imported facts again.
                fs::write(&rod, &original).unwrap();
                fs::write(&staff, &words).unwrap();
            }
            let hold = |d: &Destinations| {
                let before = (tree(root), tree(shared.path()));
                for replace in [false, true] {
                    let result = if replace {
                        record.overwrite_campaign_copy_to(root, d, &[]).map(drop)
                    } else {
                        record.save_campaign_copy_to(root, d).map(drop)
                    };
                    assert!(
                        result
                            .as_ref()
                            .is_err_and(|error| error.to_string().contains("Rules/Staff.md"))
                            && (tree(root), tree(shared.path())) == before,
                        "Refresh and Replace must name the claimed item and leave the first item alone: {result:?}"
                    );
                }
            };
            let game = campaign_file(&rules, Uuid::new_v4());
            hold(&batch);
            let mixed = enabled();
            assert!(mixed.lists(IDENTITY) && !mixed.lists("item:1:9"));
            let independent = character(202, "Oak", &[(8, "Wand", WORDS)]);
            let before = tree(&book);
            save_sheet(root, &mixed, &independent);
            assert_eq!(tree(&book), before);
            assert!(sheet_requires(&independent, root, WAND));
            assert_ne!(fs::read(&rod).unwrap(), original);
            fs::write(&rod, &original).unwrap();
            fs::write(&game, "").unwrap();
            hold(&batch);
            hold(&enabled());
            fs::remove_file(game).unwrap();
            let damaged = rules.join("Game.md");
            fs::write(&damaged, BROKEN_GAME).unwrap();
            hold(&enabled());
            fs::write(&damaged, "A regular note.\n").unwrap();
            fs::write(
                rules.join("Aside.md"),
                "---\nsplat_id: [\n---\nsplat_kind: campaign\n",
            )
            .unwrap();
            fs::write(rules.join("Blank.md"), "").unwrap();
            save_sheet(root, &enabled(), &record);
            assert!(sheet_requires(&record, root, WAND) && sheet_requires(&record, root, id));
            assert_ne!(fs::read(&rod).unwrap(), original);
            assert_ne!(fs::read_to_string(staff).unwrap(), words);
        }
    }
    #[test]
    fn a_refresh_stops_if_another_campaign_takes_over_a_destination() {
        for (folder, file) in [
            ("Characters", "Example.md"),
            (FOLDER, "Package.md"),
            ("", "Campaign.md"),
        ] {
            let campaign = tempfile::tempdir().unwrap();
            let root = campaign.path();
            campaign_file(root, CAMPAIGN);
            let mut record = sample();
            let places = none();
            save_sheet(root, &places, &record);
            campaign_file(&root.join(folder), Uuid::new_v4());
            let before = tree(root);
            record.initial.hp += 1;
            for error in [
                record.save_campaign_copy_to(root, &places).unwrap_err(),
                record
                    .overwrite_campaign_copy_to(root, &places, &[])
                    .unwrap_err(),
            ] {
                let why = error.to_string();
                assert!(
                    why.contains(file) && why.contains("another campaign"),
                    "{why}"
                );
            }
            assert_eq!(tree(root), before);
        }
    }
    #[test]
    fn removals_recheck_the_sheet_and_note_and_undo_keeps_outside_edits() {
        let campaign = tempfile::tempdir().unwrap();
        let destinations = none();
        let first = with_words();
        save_sheet(campaign.path(), &destinations, &first);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        // Other line endings are no edit, and the archive and the Undo keep them.
        let saved = fs::read_to_string(&note).unwrap();
        fs::write(&note, saved.replace('\n', "\r\n")).unwrap();
        let mut record = first.clone();
        record.inventory.clear();
        save_sheet(campaign.path(), &destinations, &record);
        let records = [record];
        let sheet = records[0].campaign_path(campaign.path());
        let saved = fs::read_to_string(&sheet).unwrap();
        let keys: Vec<_> = review(campaign.path(), &destinations, &records)
            .into_iter()
            .filter(|p| p.change == Move::Forget && p.kind == "item")
            .collect();
        assert_eq!(keys.len(), 1);
        let apply_removal = || apply(campaign.path(), &destinations, &records, &keys);
        fs::write(&sheet, "---\nsplat_schema: [\n---\n").unwrap();
        let unreadable = apply_removal();
        assert!(note.exists());
        fs::write(&sheet, &saved).unwrap();
        let elsewhere = campaign.path().join("Elsewhere.md");
        fs::rename(&note, &elsewhere).unwrap();
        let moved = apply_removal();
        assert_eq!(
            [unreadable, moved].map(|a| outcomes(&a, &keys)),
            [vec![Outcome::Stale], vec![Outcome::Stale]]
        );
        fs::rename(&elsewhere, &note).unwrap();
        fs::write(&sheet, saved.replace("# Example", "# Edited")).unwrap();
        let (start, words) = (tree(campaign.path()), fs::read(&note).unwrap());
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert!(
            matches!(&applied.lines()[0].outcome, Outcome::Removed { archived: Some(archive) } if archive.exists()),
            "{applied:?}"
        );
        assert!(!note.exists());
        let archive = note.with_extension("md.splat-archive");
        assert_eq!(fs::read(&archive).unwrap(), words);
        let moved = campaign.path().with_extension("moved");
        fs::rename(campaign.path(), &moved).unwrap();
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Changed { path, .. } if path == &note),
            "the Undo refuses by the path whose folder is gone: {undone:?}"
        );
        assert!(!campaign.path().exists(), "the Undo made no folder");
        fs::rename(&moved, campaign.path()).unwrap();
        fs::write(&note, "A sync's words.\n").unwrap();
        let applied_tree = tree(campaign.path());
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Changed { path, refusal: splat_campaign::file_batch::Refusal::Exists } if path == &note),
            "the Undo refuses by the note's path: {undone:?}"
        );
        assert_eq!(
            tree(campaign.path()),
            applied_tree,
            "a refused Undo writes nothing"
        );
        fs::remove_file(&note).unwrap();
        let other = campaign_file(note.parent().unwrap(), Uuid::new_v4());
        let before = tree(campaign.path());
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Refused(why) if why.contains("another campaign")),
            "Undo must not put the note into another campaign: {undone:?}"
        );
        assert_eq!(tree(campaign.path()), before);
        fs::remove_file(other).unwrap();
        fs::write(&archive, "The DM's words.\n").unwrap();
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Done { kept, faults } if kept == std::slice::from_ref(&archive) && faults.is_empty()),
            "the changed archive stays, and the Undo says so: {undone:?}"
        );
        assert_eq!(fs::read(&note).unwrap(), words, "the note's exact bytes");
        assert_eq!(fs::read_to_string(&archive).unwrap(), "The DM's words.\n");
        fs::remove_file(&archive).unwrap();
        assert_eq!(tree(campaign.path()), start, "the campaign is as it was");
    }
    #[test]
    fn one_generated_rule_moves_as_one_in_both_directions() {
        const ACTION: &str = "action:900002";
        const FEATURE: &str = "feature:900001";
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let root = campaign.path();
        let mut raw = sample().source.raw;
        raw["inventory"] = json!([]);
        let feature = json!({"id":900001,"name":"Fury of the Small"});
        raw["race"]["racialTraits"] = json!([{"definition":feature}]);
        raw["actions"] = json!({"race":[{"id":900002,"name":"Fury of the Small"}]});
        let records =
            [
                EntitySnapshot::from_beyond(raw, sample().source.computed, "456", "123", 10, 11)
                    .unwrap(),
            ];
        let fields = |root: &Path| {
            let text = fs::read_to_string(records[0].campaign_path(root)).unwrap();
            let entry = Entry::parse("sheet.md", &text).unwrap();
            let sheet: crate::content::character::Sheet =
                serde_yaml_ng::from_value(entry.fields["splat_character"].clone()).unwrap();
            [
                sheet.rules[&rules::feature_key(&feature)].id,
                sheet.rules["action_race_900002"].id,
            ]
        };
        let target = Uuid::from_u128(11);
        let write = |name: &str, id: Uuid, ids: &str| {
            let fields = format!(
                "splat_id: {id}\nsplat_kind: reference\nsplat_name: {name}\n\
                 splat_reference:\n  source: Test\n  category: species\n  executable: false\n{ids}"
            );
            let note =
                crate::content::formats::fixture("Fixture.md", &fields, &format!("\n# {name}\n"))
                    .unwrap();
            fs::write(folder.join(format!("{name}.md")), note).unwrap();
        };
        write("A", target, &format!("{DNDBEYOND_IDS}:\n- {FEATURE}\n"));
        write(
            "B",
            Uuid::from_u128(12),
            &format!("{DNDBEYOND_IDS}:\n- {ACTION}\n"),
        );
        let split = enabled(&folder);
        save_sheet(root, &none(), &records[0]);
        let local = read_manifest(root).routes.into_values().next().unwrap();
        assert_eq!(local.sources, [ACTION, FEATURE]);
        assert_eq!(fields(root), [local.id; 2]);
        let rows = review(root, &split, &records);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(
            rows[0]
                .blocked
                .as_ref()
                .is_some_and(|why| why.contains(ACTION) && why.contains(FEATURE))
        );
        let before = tree(root);
        assert_eq!(
            outcomes(&apply(root, &split, &records, &rows), &rows),
            [Outcome::Stale]
        );
        assert_eq!(tree(root), before);
        fs::remove_file(folder.join("B.md")).unwrap();
        write("A", target, &format!("{DNDBEYOND_IDS}:\n- {FEATURE}\n"));
        let dest = enabled(&folder);
        let rows = review(root, &dest, &records);
        assert_eq!(rows.len(), 1);
        assert_eq!(apply(root, &dest, &records, &rows).done(), 1);
        let routed = read_manifest(root);
        assert_eq!(routed.routes.len(), 1);
        assert_eq!(
            routed.routes.values().next().unwrap().sources,
            [ACTION, FEATURE]
        );
        assert_eq!(fields(root), [target; 2]);
        remove_unused(root, &dest, &records);
        let listed = || {
            listed_ids(
                &Entry::parse("A.md", &fs::read_to_string(folder.join("A.md")).unwrap()).unwrap(),
            )
        };
        assert_eq!(listed(), [ACTION, FEATURE]);
        write("A", target, "");
        save_sheet(root, &enabled(&folder), &records[0]);
        assert_eq!(listed(), [ACTION, FEATURE], "refresh restores both IDs");
        let back = review(root, &none(), &records);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].change, Move::ToCampaign);
        // Two routes can point at the same rule. A hold must cover both routes.
        let mut separate = read_manifest(root);
        let one = separate.routes.pop_first().unwrap().1;
        for key in [ACTION, FEATURE] {
            let mut route = one.clone();
            route.sources = vec![key.into()];
            separate.routes.insert(key.into(), route);
        }
        let rows = |to: &Destinations| check_with(root, to, &records, &separate).unwrap();
        let together = rows(&none());
        assert_eq!(together.len(), 1);
        assert_eq!(together[0].from.len(), 2);
        let hold = none().hold_returns(Some("Campaign.md".into()), BTreeMap::new());
        let held = rows(&hold);
        assert_eq!(held.len(), 2);
        for row in held {
            assert_eq!(row.change, Move::Unknown);
            assert_eq!(row.blocked.as_deref(), Some("Campaign.md"));
        }
        let file = root.join(MANIFEST);
        let original = fs::read(&file).unwrap();
        fs::write(&file, separate.text(CAMPAIGN).unwrap()).unwrap();
        let before = tree(root);
        assert_eq!(review(root, &none(), &records), together);
        let stale = apply(root, &hold, &records, &together);
        assert_eq!(outcomes(&stale, &together), [Outcome::Stale]);
        assert_eq!(tree(root), before);
        fs::write(file, original).unwrap();
        assert_eq!(apply(root, &none(), &records, &back).done(), 1);
        let moved = read_manifest(root);
        assert_eq!(moved.routes.len(), 1);
        let route = moved.routes.values().next().unwrap();
        assert_eq!(route.sources, [ACTION, FEATURE]);
        assert_eq!(fields(root), [route.id; 2]);
        assert!(root.join(route.path().unwrap()).exists());
        assert_eq!(review(root, &enabled(&folder), &records).len(), 1);
    }
    #[test]
    fn a_sync_copy_blocks_a_removal() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let destinations = enabled(&folder);
        let records = [with_words()];
        save_sheet(campaign.path(), &none(), &records[0]);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        // The state after an Apply that failed: the route has moved, the old note is still there.
        let mut manifest = read_manifest(campaign.path());
        manifest.routes.retain(|_, route| route.kind != "item");
        let text = manifest.text(CAMPAIGN).unwrap();
        fs::write(campaign.path().join(MANIFEST), text).unwrap();
        save_sheet(campaign.path(), &destinations, &records[0]);
        let reviewed = review(campaign.path(), &destinations, &records);
        assert_eq!(reviewed[0].change, Move::Forget);
        let copy = note.with_file_name("Wand copy.md");
        fs::copy(&note, &copy).unwrap();
        let now = review(campaign.path(), &destinations, &records);
        let why = now[0].blocked.as_deref().unwrap();
        assert!(why.starts_with("2 notes have this identity") && why.contains("Wand copy.md"));
        let before = tree(campaign.path());
        let applied = apply(campaign.path(), &destinations, &records, &reviewed);
        assert_eq!(outcomes(&applied, &reviewed), [Outcome::Stale]);
        assert_eq!(tree(campaign.path()), before);
        fs::remove_file(copy).unwrap();
        let applied = apply(campaign.path(), &destinations, &records, &reviewed);
        assert_eq!(applied.done(), 1);
        assert!(!note.exists());
    }
    #[test]
    fn outside_changes_stop_a_reviewed_move() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let root = campaign.path();
        let records = [with_words()];
        save_sheet(root, &none(), &records[0]);
        let dest = enabled(&folder);
        let note = campaign_notes(root, "item").remove(0);
        let text = fs::read_to_string(&note).unwrap();
        let proposals = review(root, &dest, &records);
        assert!(proposals[0].blocked.is_none());
        assert!(review(root, &dest, &[])[0].blocked.is_some());
        for changed in [
            format!("{text}Mine.\n"),
            text.replace("splat_name: Wand", "splat_name: My wand"),
        ] {
            fs::write(&note, &changed).unwrap();
            let before = (tree(root), tree(&folder));
            assert!(review(root, &dest, &records)[0].blocked.is_some());
            assert_eq!(apply(root, &dest, &records, &proposals).done(), 0);
            assert_eq!((tree(root), tree(&folder)), before);
        }
        let other = campaign_file(note.parent().unwrap(), Uuid::new_v4());
        let foreign = package_note(
            "splat_rule:\n  mechanic: test:rules/other\n  implementation: test:rules/other\n",
            WORDS,
        )
        .replace(&WAND.to_string(), &Uuid::new_v4().to_string());
        fs::write(&note, foreign).unwrap();
        let before = (tree(root), tree(&folder));
        let applied = apply(root, &dest, &records, &proposals);
        let rod = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        assert!(
            !rod.contains("test:rules/other"),
            "A shared item took another campaign’s rule"
        );
        assert_eq!(outcomes(&applied, &proposals), [Outcome::Stale]);
        assert_eq!((tree(root), tree(&folder)), before);
        let rows = review(root, &dest, &records);
        let why = rows[0].blocked.as_deref().unwrap();
        assert!(
            why.contains("another campaign") && why.contains("Wand"),
            "{why}"
        );
        fs::remove_file(other).unwrap();
        let mut manifest = read_manifest(root);
        let path = "Moved.md".to_owned();
        let route = manifest
            .routes
            .values_mut()
            .find(|r| r.kind == "item")
            .unwrap();
        fs::write(&note, &text).unwrap();
        fs::rename(&note, root.join(&path)).unwrap();
        route.place = Place::Campaign { path };
        manifest.write(&mut saving(), root, CAMPAIGN).unwrap();
        let rows = review(root, &dest, &records);
        assert_eq!(rows[0].blocked.as_deref(), Some(OUTSIDE));
    }
    #[test]
    fn a_shared_item_keeps_mistyped_source_ids_on_refresh() {
        source_ids_on_a_shared_item(true);
    }
    #[test]
    fn a_shared_item_keeps_mistyped_source_ids_on_apply() {
        source_ids_on_a_shared_item(false);
    }
    fn source_ids_on_a_shared_item(routed: bool) {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let root = campaign.path();
        let rod = folder.join("Items/Rod.md");
        let records = [if routed {
            character(
                201,
                "Ash",
                &[(8, "Wand", WORDS), (9, "Staff", "A staff of ash.")],
            )
        } else {
            with_words()
        }];
        let batch = enabled(&folder);
        if routed {
            save_sheet(root, &batch, &records[0]);
            // Keep all the imported facts. A sheet-only change needs no write to Rod.
            let complete = fs::read_to_string(&rod).unwrap();
            let mixed = serde_yaml_ng::to_value(json!([IDENTITY, 1234567])).unwrap();
            let edited =
                crate::content::formats::patch_model(&complete, &[(DNDBEYOND_IDS, Some(mixed))])
                    .unwrap();
            fs::write(&rod, edited).unwrap();
            let before = tree(&folder);
            let mut ash = records[0].clone();
            for d in [&batch, &enabled(&folder)] {
                for replace in [false, true] {
                    ash.initial.hp -= 1;
                    let result = if replace {
                        ash.overwrite_campaign_copy_to(root, d, &[]).map(drop)
                    } else {
                        ash.save_campaign_copy_to(root, d).map(drop)
                    };
                    let text = fs::read_to_string(ash.campaign_path(root)).unwrap();
                    let saved = Entry::parse("Ash.md", &text).unwrap();
                    assert_eq!(tree(&folder), before);
                    assert_eq!(
                        (result, saved.fields["splat_initial"]["hp"].as_i64()),
                        (Ok(()), Some(ash.initial.hp)),
                        "An unchanged Rod with a mixed list must allow HP updates"
                    );
                    assert!(sheet_requires(&ash, root, WAND));
                }
            }
        } else {
            save_sheet(root, &none(), &records[0]);
        }
        let proposals = review(root, &batch, &records);
        if !routed {
            assert_eq!(proposals.len(), 1);
            assert_eq!(proposals[0].change, to_rod());
            assert!(proposals[0].blocked.is_none());
        }
        let names_field = |why: &str| why.contains("Items/Rod.md") && why.contains(DNDBEYOND_IDS);
        let files = || (tree(root), tree(&folder));
        for field in ["splat_dndbeyond_ids:\n", "splat_dndbeyond_ids: []\n"] {
            let empty = package_note("", WORDS).replacen("---\n", &format!("---\n{field}"), 1);
            fs::write(&rod, &empty).unwrap();
            let before = files();
            let fresh = enabled(&folder);
            let moved = if routed {
                save_sheet(root, &fresh, &records[0]);
                None
            } else {
                let rows = review(root, &fresh, &records);
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].change, to_rod());
                assert_eq!(
                    rows[0].blocked, None,
                    "An empty ID field can take the first ID"
                );
                let result = apply(root, &fresh, &records, &rows);
                assert_eq!(result.done(), 1, "{result:?}");
                Some(result)
            };
            let text = fs::read_to_string(&rod).unwrap();
            assert!(text.contains(WORDS));
            assert_eq!(
                listed_ids(&Entry::parse("Rod.md", &text).unwrap()),
                [IDENTITY]
            );
            assert!(sheet_requires(&records[0], root, WAND));
            if let Some(result) = moved {
                assert!(matches!(result.undo(), Undone::Done { .. }));
                assert_eq!(files(), before);
            }
        }
        for ids in [
            "splat_dndbeyond_ids: item:1:99\n",
            "splat_dndbeyond_ids:\n- 1234567\n",
            "splat_dndbeyond_ids:\n- item:1:8\n- 1234567\n",
        ] {
            fs::write(&rod, package_note(ids, WORDS)).unwrap();
            let before = files();
            for d in [&batch, &enabled(&folder)] {
                if routed {
                    for replace in [false, true] {
                        let result = if replace {
                            records[0]
                                .overwrite_campaign_copy_to(root, d, &[])
                                .map(drop)
                        } else {
                            records[0].save_campaign_copy_to(root, d).map(drop)
                        };
                        assert!(
                            files() == before
                                && result.as_ref().is_err_and(|e| names_field(&e.to_string())),
                            "Refresh and Replace must keep {ids:?} and name its field and file: {result:?}"
                        );
                    }
                } else {
                    let moved = apply(root, d, &records, &proposals);
                    assert!(
                        files() == before
                            && !moved.wrote()
                            && matches!(&moved.lines()[0].outcome, Outcome::NotDone {reason, ..} if names_field(reason)),
                        "Apply must keep {ids:?} and name its field and file: {moved:?}"
                    );
                    let rows = review(root, d, &records);
                    assert!(
                        rows.iter().any(|p| p.change == to_rod()
                            && p.blocked.as_deref().is_some_and(names_field)),
                        "Review must hold a move to the damaged entry: {rows:?}"
                    );
                }
            }
        }
        let id = Uuid::new_v4();
        fs::write(
            folder.join("Items/Staff.md"),
            staff_note(id, "A staff of ash."),
        )
        .unwrap();
        let before = fs::read(&rod).unwrap();
        if routed {
            // A move approves only its own shared note, even on the same sheet.
            let move_staff = || {
                let rod_before = fs::read(&rod).unwrap();
                let both = enabled(&folder);
                let mut moves = review(root, &both, &records);
                moves.retain(|p| p.key == "item:1:9");
                assert_eq!(moves.len(), 1);
                assert!(moves[0].blocked.is_none());
                assert!(!sheet_requires(&records[0], root, id));
                let applied = apply(root, &both, &records, &moves);
                assert_eq!(outcomes(&applied, &moves), [Outcome::Moved]);
                assert!(sheet_requires(&records[0], root, id));
                assert!(sheet_requires(&records[0], root, WAND));
                assert_eq!(fs::read(&rod).unwrap(), rod_before);
                applied
            };
            let initial = files();
            assert!(matches!(move_staff().undo(), Undone::Done { .. }));
            assert_eq!(files(), initial);
            // Moving the Wand ID elsewhere stops a full refresh but not the Staff move.
            let other = folder.join("Items/Other.md");
            let moved = package_note(LISTED, WORDS)
                .replace(&WAND.to_string(), &Uuid::new_v4().to_string())
                .replace("test:items/wand", "test:items/other");
            fs::write(&other, &moved).unwrap();
            fs::write(&rod, package_note("", WORDS)).unwrap();
            let unchanged = files();
            let why = records[0]
                .save_campaign_copy_to(root, &enabled(&folder))
                .unwrap_err();
            assert!(why.to_string().contains(IDENTITY));
            assert_eq!(files(), unchanged);
            let _ = move_staff();
            assert_eq!(fs::read_to_string(&other).unwrap(), moved);
            fs::remove_file(other).unwrap();
            fs::write(&rod, &before).unwrap();
        }
        let oak = character(202, "Oak", &[(9, "Staff", "A staff of ash.")]);
        save_sheet(root, &enabled(&folder), &oak);
        assert!(sheet_requires(&oak, root, id));
        assert_eq!(fs::read(&rod).unwrap(), before);
        fs::write(
            &rod,
            package_note("splat_dndbeyond_ids:\n- item:1:99\n- '1234567'\n", WORDS),
        )
        .unwrap();
        let repaired = enabled(&folder);
        if routed {
            save_sheet(root, &repaired, &records[0]);
        } else {
            assert_eq!(apply(root, &repaired, &records, &proposals).done(), 1);
        }
        let text = fs::read_to_string(&rod).unwrap();
        assert!(text.contains(WORDS));
        let note = Entry::parse("Rod.md", &text).unwrap();
        assert_eq!(listed_ids(&note), ["1234567", IDENTITY, "item:1:99"]);
        assert!(sheet_requires(&records[0], root, WAND));
    }
    #[test]
    fn an_id_listed_on_two_notes_is_blocked_until_one_note_has_it() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        fs::write(
            folder.join("Items/Copy.md"),
            package_note(LISTED, "Other words.")
                .replace(&WAND.to_string(), &Uuid::from_u128(4).to_string())
                .replace("test:items/wand", "test:items/copy"),
        )
        .unwrap();
        let destinations = enabled(&folder);
        let records = [with_words()];
        save_sheet(campaign.path(), &destinations, &records[0]);
        assert!(!sheet_uses(&records[0], campaign.path(), WAND));
        let proposals = review(campaign.path(), &destinations, &records);
        assert!(
            proposals[0]
                .blocked
                .as_deref()
                .unwrap()
                .contains("More than one")
        );
    }
    #[test]
    fn a_package_note_with_other_rule_data_cannot_take_a_definition() {
        let shared = tempfile::tempdir().unwrap();
        let extra = format!(
            "{LISTED}splat_rule:\n  mechanic: test:rules/other\n  implementation: test:rules/other\n"
        );
        let folder = package_with(shared.path(), &extra, "Other words entirely here.");
        let note = Entry::parse(
            "note.md",
            &crate::content::formats::fixture("Fixture.md", &format!("splat_id: {CAMPAIGN}\nsplat_kind: item\nsplat_name: Wand\nsplat_item:\n  category: gear\nsplat_rule:\n  mechanic: test:rules/mine\n  implementation: test:rules/mine\n"), "\n# Wand\n").expect("schema-2 fixture"),
        )
        .unwrap();
        assert!(
            package_patch(
                &enabled(&folder).target(PACKAGE, WAND).unwrap(),
                Some(&note),
                &[IDENTITY.to_owned()],
            )
            .is_err()
        );
    }

    #[test]
    fn a_package_that_cannot_be_read_keeps_its_definitions() {
        for case in [
            "two manifests",
            "a manifest that does not parse",
            "a note that does not parse",
            "no folder",
            "not on this computer",
        ] {
            let (campaign, _shared, folder) = campaign_with_listed_rod();
            let root = campaign.path();
            let records = [with_words()];
            save_sheet(root, &enabled(&folder), &records[0]);
            assert!(sheet_requires(&records[0], root, WAND), "{case}");
            let manifest = folder.join("Package.md");
            let broken = "---\nsplat_schema: [\n---\n";
            let mut chosen = None;
            match case {
                "two manifests" => {
                    fs::copy(&manifest, folder.join("Package (conflict).md")).unwrap();
                }
                "a manifest that does not parse" => fs::write(&manifest, broken).unwrap(),
                "a note that does not parse" => {
                    let note = Destinations::target(&enabled(&folder), PACKAGE, WAND)
                        .unwrap()
                        .source
                        .path
                        .clone();
                    fs::write(note, broken).unwrap();
                }
                "no folder" => fs::rename(&folder, folder.with_extension("away")).unwrap(),
                _ => chosen = Some(none().and_away([PACKAGE])),
            }
            // The campaign still chooses the package.
            let chosen = chosen.unwrap_or_else(|| enabled(&folder));
            let rows = review(root, &chosen, &records);
            assert!(
                rows.iter().all(|row| row.change != Move::ToCampaign),
                "{case}: {rows:?}"
            );
        }
    }
}
