//! Where imported definitions live. A definition goes to the one enabled package note that lists
//! any of its IDs. Otherwise it goes to the campaign package. Matching words only suggest an ID for
//! the DM to approve. A route stays until the DM approves a move, so a change of packages never
//! moves anything by itself. Rule data stays in the conversion list, keyed by the same ID.
//!
//! Apply checks the choices again and prepares every affected sheet. It publishes definitions
//! before their routes, then writes the sheets. A fresh review compares the actual references
//! with the assignments. Removing a generated note is a separate decision, allowed only after
//! a complete read shows it has no users. The Undo records only the writes that succeeded.
use super::disk;
pub use super::disk::{NotKnown, Undone, Writes};
use super::{
    EntitySnapshot,
    content::{ContentNote, item_identity, spell_identity},
    rules, stable_id,
};
use crate::content::{Entry, Reference};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use splat_campaign::file_batch::Change;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use uuid::Uuid;

pub const FOLDER: &str = "Campaign Package";
const MANIFEST: &str = "Campaign Package/Package.md";
const ROUTES: &str = "splat_import_routes";
/// Starts the key of a proposal to remove a campaign package note that no route knows.
const UNROUTED: &str = "unrouted:";
/// The only supported form of the campaign package manifest.
const FORM: &str = "splat_import_form";
const FORM_NOW: u64 = 3;
/// A package note's field that lists the D&D Beyond definitions it holds.
pub const DNDBEYOND_IDS: &str = "splat_dndbeyond_ids";
/// Shorter text is too common for matching words to mean the same definition.
const MIN_WORDS: usize = 20;
/// In the character's own species note, short text such as "You are Small." can still match.
const MIN_TRAIT_WORDS: usize = 5;
/// A package note's frontmatter fields that an imported definition can fill in.
const RULE_FIELDS: [&str; 3] = ["splat_rule", "splat_requires_mechanics", "splat_contracts"];
const FACT_FIELDS: [&str; 2] = ["splat_item", "splat_spell"];

pub fn is_manifest(entry: &Entry) -> bool {
    entry.kind == "package" && entry.path == MANIFEST
}
pub fn in_folder(path: &str) -> bool {
    Path::new(path).starts_with(FOLDER)
}

/// A package that the campaign enables, and any limit on the entries it selects.
pub struct EnabledPackage {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    pub only: Option<Vec<Reference>>,
}

#[derive(Clone)]
struct SharedEntry {
    id: Uuid,
    key: Option<String>,
    kind: String,
    name: String,
    path: PathBuf,
    words: String,
    dndbeyond_ids: Vec<String>,
}

struct Shared {
    package: EnabledPackage,
    index: Arc<PackageIndex>,
}

struct PackageIndex {
    owner: PackageOwner,
    entries: Vec<SharedEntry>,
    /// Every note of the package that has a key, of any kind, by that key: what a key
    /// requirement of a campaign note can name there.
    keys: Keys,
}

/// The notes with each key: their ids and their files.
type Keys = BTreeMap<String, Vec<(Uuid, String)>>;

/// What an import can route to: the campaign, and the packages it enables.
#[derive(Default)]
pub struct Destinations {
    /// None means that the campaign's own manifest says.
    campaign: Option<Uuid>,
    packages: Vec<Shared>,
}

enum Found<'a> {
    None,
    One(&'a Shared, &'a SharedEntry),
    Several(Vec<String>),
}
impl<'a> Found<'a> {
    fn of(matches: Vec<(&'a Shared, &'a SharedEntry)>) -> Self {
        match matches.as_slice() {
            [] => Self::None,
            [(shared, entry)] => Self::One(shared, entry),
            several => Self::Several(several.iter().map(|(s, e)| label(s, e)).collect()),
        }
    }
}
fn label(shared: &Shared, entry: &SharedEntry) -> String {
    format!("{} ({})", entry.name, shared.package.name)
}

impl Destinations {
    pub fn new(campaign: Uuid, packages: Vec<EnabledPackage>) -> Self {
        let packages = packages
            .into_iter()
            .filter_map(|package| {
                // A package that cannot be read, or is not the one registered, takes no routes
                // and no writes. The catalogue reports it.
                let index = indexed(&package.path)?;
                (index.owner.id == package.id).then_some(Shared { package, index })
            })
            .collect();
        Self {
            campaign: Some(campaign),
            packages,
        }
    }
    /// The campaign that owns the campaign package's identities.
    fn owner(&self, campaign: &Path) -> Result<Uuid, String> {
        if let Some(id) = self.campaign {
            return Ok(id);
        }
        // A read of its own fact: which note is the campaign's (not one of `Notes`' questions).
        let (entries, _) = crate::content::read_directory(campaign)?;
        Ok(entries
            .iter()
            .find(|entry| entry.kind == "campaign")
            .map_or_else(
                || stable_id(&format!("splat:campaign_folder:{}", campaign.display())),
                |entry| entry.id,
            ))
    }
    /// Whether exactly one note that the campaign enables lists this D&D Beyond ID.
    pub fn lists(&self, identity: &str) -> bool {
        matches!(self.mapped(identity), Found::One(..))
    }
    fn package(&self, id: Uuid) -> Option<&Shared> {
        self.packages.iter().find(|shared| shared.package.id == id)
    }
    /// The package note of `entry` in `package`, proved to be the one: the package is enabled,
    /// exactly one file there has the id, and the campaign selects it. Every write to a package
    /// note goes through the `Live` this gives.
    fn target(&self, package: Uuid, entry: Uuid) -> Result<Live<'_>, Away<'_>> {
        Live::of(self, package, entry)
    }
    fn holds(&self, route: &Route) -> bool {
        route
            .package()
            .and_then(|id| self.package(id))
            .is_some_and(|shared| {
                shared
                    .index
                    .entries
                    .iter()
                    .any(|entry| entry.id == route.id && selected(&shared.package, entry))
            })
    }
    fn entries(&self) -> impl Iterator<Item = (&Shared, &SharedEntry)> {
        self.packages.iter().flat_map(|shared| {
            shared
                .index
                .entries
                .iter()
                .filter(|entry| selected(&shared.package, entry))
                .map(move |entry| (shared, entry))
        })
    }
    /// The notes that list this D&D Beyond ID.
    fn mapped(&self, identity: &str) -> Found<'_> {
        self.listed(&[identity.to_owned()])
    }
    /// A match for any ID must agree with every other match for this generated note.
    fn listed(&self, sources: &[String]) -> Found<'_> {
        Found::of(
            self.entries()
                .filter(|(_, entry)| entry.dndbeyond_ids.iter().any(|id| sources.contains(id)))
                .collect(),
        )
    }
    /// Notes with the same words. This only suggests an ID: the DM approves it. A species trait
    /// looks first in the character's species note, because many species share a trait's words.
    fn suggested(&self, kind: &str, source: &SourceWords) -> Found<'_> {
        if kind != "rule" {
            return Found::of(
                self.entries()
                    .filter(|(_, e)| e.kind == kind && same_words(&e.words, &source.words))
                    .collect(),
            );
        }
        let traits = || {
            self.entries()
                .filter(|(_, e)| ["rule", "reference"].contains(&e.kind.as_str()))
        };
        let species: Vec<_> = traits()
            .filter(|(_, e)| e.name == source.species && holds_words(&e.words, &source.words))
            .collect();
        if !species.is_empty() {
            return Found::of(species);
        }
        Found::of(
            traits()
                .filter(|(_, e)| {
                    source.words.len() >= MIN_WORDS && holds_words(&e.words, &source.words)
                })
                .collect(),
        )
    }
}

fn selected(package: &EnabledPackage, entry: &SharedEntry) -> bool {
    package.only.as_ref().is_none_or(|only| {
        only.iter().any(|reference| match reference {
            Reference::Id(id) => *id == entry.id,
            Reference::Key(key) => entry.key.as_ref() == Some(key),
        })
    })
}

/// The manifest that identified the package when its entries were read. Its name and
/// location come from that reading: the file need not be called Package.md.
#[derive(Clone)]
struct PackageOwner {
    path: PathBuf,
    id: Uuid,
}

impl PackageOwner {
    fn check(&self) -> Result<(), String> {
        let path = &self.path;
        let text = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
        let entry = Entry::parse(&path.to_string_lossy(), &text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if entry.kind != "package" || entry.id != self.id {
            return Err(format!("{} no longer names this package.", path.display()));
        }
        Ok(())
    }
}

/// Overlapping reads share the match words only for the same folder reading. Its generation
/// follows every note's path and text, even if a rename keeps the file count and newest time.
fn indexed(root: &Path) -> Option<Arc<PackageIndex>> {
    type Memo = Mutex<HashMap<PathBuf, (u64, Weak<PackageIndex>)>>;
    static MEMO: OnceLock<Memo> = OnceLock::new();
    let folder = crate::content::read_folder(root).ok()?;
    let memo = MEMO.get_or_init(Default::default);
    if let Some((seen, indexed)) = memo.lock().ok()?.get(root)
        && *seen == folder.generation()
        && let Some(index) = indexed.upgrade()
    {
        return Some(index);
    }
    let entries = &folder.entries;
    let mut owners = entries.iter().filter(|e| e.kind == "package");
    let manifest = owners.next()?;
    if owners.next().is_some() || entries.iter().any(|e| e.kind == "campaign") {
        return None;
    }
    let owner = PackageOwner {
        path: root.join(&manifest.path),
        id: manifest.id,
    };
    let mut keys = Keys::new();
    for entry in entries {
        if let Some(key) = &entry.key {
            keys.entry(key.clone())
                .or_default()
                .push((entry.id, entry.path.clone()));
        }
    }
    let entries = entries
        .iter()
        .filter(|entry| ["item", "spell", "rule", "reference"].contains(&entry.kind.as_str()))
        .map(|entry| SharedEntry {
            id: entry.id,
            words: normalized(
                entry
                    .spell()
                    .map_or_else(|| source_section(&entry.body), |spell| spell.description),
            ),
            dndbeyond_ids: listed_ids(entry),
            key: entry.key.clone(),
            kind: entry.kind.clone(),
            name: entry.name.clone(),
            path: root.join(&entry.path),
        })
        .collect();
    let index = Arc::new(PackageIndex {
        owner,
        entries,
        keys,
    });
    let mut memo = memo.lock().ok()?;
    memo.retain(|_, (_, index)| index.strong_count() > 0);
    memo.insert(
        root.to_owned(),
        (folder.generation(), Arc::downgrade(&index)),
    );
    Some(index)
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
/// Package notes put a source line before the text that a provider definition holds.
fn same_words(package: &str, definition: &str) -> bool {
    definition.len() >= MIN_WORDS
        && package
            .strip_suffix(definition)
            .is_some_and(|before| before.is_empty() || before.ends_with(' '))
}
/// A package note can hold a definition among other text, such as a trait in a species note.
fn holds_words(package: &str, definition: &str) -> bool {
    definition.len() >= MIN_TRAIT_WORDS
        && format!(" {package} ").contains(&format!(" {definition} "))
}
fn normalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    let out = out
        .replace('\u{2019}', "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .replace("\\\n", " ")
        .replace(['*', '_', '#', '`', '|'], "");
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Where one source definition lives: a note of a package, or the campaign package's note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Route {
    name: String,
    kind: String,
    /// The note's id: the package's entry, or the campaign package's note.
    id: Uuid,
    #[serde(flatten)]
    place: Place,
    /// All IDs of the generated note, even when several rules share the package entry.
    sources: Vec<String>,
}
/// Where a route's note is. A campaign route always has its note's path: one id has one file,
/// whatever name a sheet gives the definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Place {
    /// A note of a package; `link` is the sheet's link to it, kept for when the package is
    /// not available.
    Package {
        package: Uuid,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    /// The campaign package's note, at this path inside the campaign. Set once: when the route
    /// is made, or when a move back to the campaign package is committed.
    Campaign { path: String },
}
impl Route {
    fn shares_target(&self, other: &Route) -> bool {
        self.package().is_some() && self.package() == other.package() && self.id == other.id
    }
    /// The package of a package route; None for the campaign package.
    fn package(&self) -> Option<Uuid> {
        match &self.place {
            Place::Package { package, .. } => Some(*package),
            Place::Campaign { .. } => None,
        }
    }
    /// The note's path inside the campaign, for a campaign route.
    fn path(&self) -> Option<&str> {
        match &self.place {
            Place::Campaign { path } => Some(path),
            Place::Package { .. } => None,
        }
    }
}
/// The campaign’s approved destinations.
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
        if entry.fields.contains_key("splat_import_moves") {
            return Err(format!(
                "{MANIFEST} has unfinished moves. Finish them in the version that started them before updating the package."
            ));
        }
        Ok(Self {
            previous: Some(previous),
            routes,
        })
    }
    /// Only a route keyed by a provider ID directs other sheets. Before a move,
    /// different local versions of one ID still have their own content hashes.
    fn assignments(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut by_source = BTreeMap::<String, BTreeSet<String>>::new();
        for (key, route) in &self.routes {
            if route.sources.contains(key) {
                for source in &route.sources {
                    by_source
                        .entry(source.clone())
                        .or_default()
                        .insert(key.clone());
                }
            }
        }
        by_source
    }
    fn write(&self, saving: &Saving, campaign: &Path, owner: Uuid) -> Result<(), String> {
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
    }
}
pub fn package_id(campaign: Uuid) -> Uuid {
    stable_id(&format!("splat:campaign_package:{campaign}"))
}
fn campaign_entry_id(campaign: Uuid, key: &str) -> Uuid {
    stable_id(&format!("splat:campaign_package:{campaign}:{key}"))
}
/// The same source gives the same key on every character, so characters share one definition.
fn source_key(entry: &Entry, local: &[String]) -> Result<String, String> {
    let mut fields = serde_json::to_value(&entry.fields).map_err(|e| e.to_string())?;
    fields["splat_id"] = Value::Null;
    // Report wording, fingerprints and table layout describe the export, not its source.
    // The model already contains the facts. Include only the provider's prose alongside it.
    let prose = if matches!(entry.kind.as_str(), "item" | "spell") {
        fields
            .as_object_mut()
            .ok_or("Invalid definition fields")?
            .remove("splat_import");
        rules::source_body(entry)
    } else {
        // A generated rule is the conversion itself. Its coverage is part of the definition.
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

/// A generated note with its identities replaced, and its coverage fingerprint brought up to date.
fn rewritten(
    relative_path: &str,
    markdown: &str,
    ids: &BTreeMap<String, String>,
    links: &BTreeMap<String, String>,
) -> Result<String, String> {
    // Each save of a character rewrites all its notes again, mostly with the same inputs.
    static REWRITTEN: crate::memo::Memo<Result<String, String>> = crate::memo::Memo::new(256);
    let maps = serde_json::to_vec(&(ids, links)).map_err(|e| e.to_string())?;
    REWRITTEN.get_or(
        &[relative_path.as_bytes(), markdown.as_bytes(), &maps],
        || rewrite(relative_path, markdown, ids, links),
    )
}

fn rewrite(
    relative_path: &str,
    markdown: &str,
    ids: &BTreeMap<String, String>,
    links: &BTreeMap<String, String>,
) -> Result<String, String> {
    let entry = Entry::parse_generated(relative_path, markdown)?;
    let replace = |mut text: String| {
        for (from, to) in links {
            text = text.replace(from.as_str(), to);
        }
        for (from, to) in ids {
            text = text.replace(from.as_str(), to);
        }
        text
    };
    let fields =
        serde_json::to_string(&serde_json::to_value(&entry.fields).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut fields: Value = serde_json::from_str(&replace(fields)).map_err(|e| e.to_string())?;
    let report = rules::coverage(&fields)?;
    rules::put_coverage(&mut fields, report)?;
    // Routing edits the model, then writes its one payload. Reusing the
    // previous fence here would create a second source for the same facts.
    let body = replace(rules::source_body(&entry));
    rules::written(relative_path, &fields, body.trim_matches('\n'))
}

/// A change to a shared note. The save checks `previous` again before it replaces the file.
pub(super) struct SharedWrite {
    pub path: PathBuf,
    owner: PackageOwner,
    previous: String,
    text: String,
}
impl SharedWrite {
    /// Refresh and Apply both recheck the owner at the write, after planning the changes.
    pub(super) fn publish(
        &self,
        _saving: &Saving,
    ) -> Result<splat_campaign::file_batch::Written, String> {
        self.owner.check()?;
        Ok(disk::write(
            &self.path,
            Some(self.previous.as_bytes()),
            self.text.as_bytes(),
        ))
    }
}
pub(super) struct Routed {
    /// Dependencies, then the creature.
    pub notes: Vec<(PathBuf, String)>,
    pub shared: Vec<SharedWrite>,
    pub manifest: Option<(Option<String>, String)>,
}

/// Decides each definition's place. An existing route stands until the DM approves a move.
pub(super) fn route(
    mut manifest: Manifest,
    campaign: &Path,
    destinations: &Destinations,
    mut notes: Vec<ContentNote>,
) -> Result<Routed, String> {
    let creature = notes.pop().ok_or("Missing creature")?;
    let root = campaign.join("Characters").join("D&D Beyond");
    let owner = destinations.owner(campaign)?;
    let before = manifest.routes.clone();
    let parsed = notes
        .iter()
        .map(|note| Entry::parse_generated(&note.relative_path, &note.markdown))
        .collect::<Result<Vec<_>, _>>()?;
    let local: Vec<String> = parsed.iter().map(|entry| entry.id.to_string()).collect();
    let (mut ids, mut links) = (BTreeMap::new(), BTreeMap::new());
    let mut placed = Vec::new();
    let mut shared = BTreeMap::new();
    let mut assignments = manifest.assignments();
    for (note, entry) in notes.iter().zip(&parsed) {
        let hash = source_key(entry, &local)?;
        let mut sources = note.sources.clone();
        sources.sort();
        sources.dedup();
        let assigned: BTreeSet<_> = sources
            .iter()
            .filter_map(|source| assignments.get(source))
            .flatten()
            .cloned()
            .collect();
        let mut assigned = assigned.into_iter();
        let first = assigned.next();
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
        let key = match first {
            Some(key) => key,
            None if manifest.routes.contains_key(&hash) => hash.clone(),
            None => {
                let (key, route) = match destinations.listed(&sources) {
                    Found::One(shared, found)
                        if destinations.target(shared.package.id, found.id).is_ok() =>
                    {
                        (
                            sources[0].clone(),
                            Route {
                                name: entry.name.clone(),
                                kind: entry.kind.clone(),
                                id: found.id,
                                place: Place::Package {
                                    package: shared.package.id,
                                    link: None,
                                },
                                sources: Vec::new(),
                            },
                        )
                    }
                    _ => {
                        // The path is set once, from the route's own name.
                        let id = campaign_entry_id(owner, &hash);
                        (
                            hash.clone(),
                            Route {
                                name: entry.name.clone(),
                                kind: entry.kind.clone(),
                                id,
                                place: Place::Campaign {
                                    path: note_path_for(&entry.kind, &entry.name, id),
                                },
                                sources: Vec::new(),
                            },
                        )
                    }
                };
                manifest.routes.insert(key.clone(), route);
                key
            }
        };
        let route = manifest.routes.get_mut(&key).ok_or("Missing route")?;
        route.sources.extend(sources);
        route.sources.sort();
        route.sources.dedup();
        if route.sources.contains(&key) {
            for source in &route.sources {
                assignments
                    .entry(source.clone())
                    .or_default()
                    .insert(key.clone());
            }
        }
        let route = route.clone();
        ids.insert(entry.id.to_string(), route.id.to_string());
        match &route.place {
            // One id has one file: the note is written at the route's path, whatever name this
            // sheet gives the definition.
            Place::Campaign { path: relative } => {
                // The path comes from a file the DM can edit: the save writes only inside the
                // campaign package.
                let path = PackagePath::new(campaign, relative)
                    .map_err(|_| {
                        format!(
                            "{MANIFEST} gives {} ({key}) the path {relative}, which is not a note in the campaign package. Correct the path.",
                            route.name
                        )
                    })?
                    .as_path()
                    .to_owned();
                links.insert(note.relative_path.clone(), link_to(&root, &path));
                placed.push((note, path, relative.clone()));
            }
            Place::Package { package, link } => {
                // A regenerated package loses what Splat added, so each save puts it back. A
                // note the campaign no longer selects keeps its route, and takes no writes. A
                // note that is not one file now (or is gone) is away: the stored link stands.
                let found = match destinations.target(*package, route.id) {
                    Ok(live) => {
                        // Regeneration may move even an old ID to a different
                        // note. Only restore IDs that nobody else has claimed.
                        for source in route.sources.iter().filter(|id| !live.lists(id)) {
                            if !matches!(destinations.mapped(source), Found::None) {
                                return Err(format!(
                                    "Another package note lists {source}. List {} together on the note for {}.",
                                    route.sources.join(", "),
                                    entry.name
                                ));
                            }
                        }
                        if let Ok(Some(write)) = package_write(
                            &live,
                            shared.get(live.path()),
                            Some(entry),
                            &route.sources,
                        ) {
                            shared.insert(write.path.clone(), write);
                        }
                        Some(live.path())
                    }
                    Err(Away::NotSelected(path)) => Some(path),
                    Err(_) => None,
                };
                let link = if let Some(found) = found {
                    let link = link_to(&root, found);
                    if let Some(Route {
                        place: Place::Package { link: stored, .. },
                        ..
                    }) = manifest.routes.get_mut(&key)
                    {
                        *stored = Some(link.clone());
                    }
                    Some(link)
                } else {
                    link.clone()
                };
                if let Some(link) = link {
                    links.insert(note.relative_path.clone(), link);
                }
            }
        }
    }
    let mut output = Vec::new();
    for (note, path, relative) in placed {
        output.push((path, rewritten(&relative, &note.markdown, &ids, &links)?));
    }
    let sheet = rewritten(&creature.relative_path, &creature.markdown, &ids, &links)?;
    output.push((root.join(&creature.relative_path), sheet));
    let manifest = (manifest.routes != before || manifest.previous.is_none()).then(|| {
        manifest
            .text(owner)
            .map(|text| (manifest.previous.clone(), text))
    });
    Ok(Routed {
        notes: output,
        shared: shared.into_values().collect(),
        manifest: manifest.transpose()?,
    })
}
/// Adds all source IDs to a shared note. A note that holds one item or spell also takes what it
/// lacks from the definition. A note with other kinds of content, such as a species note with
/// many traits, takes only the IDs: rule data stays in the conversion list. Its own values and
/// words stay. None means nothing to add. Another note at its path is refused, by the bytes read.
/// A pending change supplies the current text while keeping the original bytes for the write.
fn package_write(
    live: &Live,
    pending: Option<&SharedWrite>,
    note: Option<&Entry>,
    sources: &[String],
) -> Result<Option<SharedWrite>, String> {
    let path = live.path();
    let read;
    let (previous, current) = match pending {
        Some(write) => (write.previous.as_str(), write.text.as_str()),
        None => {
            if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
                return Err("This package file is read only.".into());
            }
            read = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
            (read.as_str(), read.as_str())
        }
    };
    let target = Entry::parse(&path.to_string_lossy(), current)?;
    if live.id() != target.id {
        return Err(format!("Another note is at {}.", path.display()));
    }
    let mut merged = serde_json::to_value(&target.fields).map_err(|e| e.to_string())?;
    let mut changed = Vec::new();
    let mut listed = listed_ids(&target);
    if sources.iter().any(|source| !listed.contains(source)) {
        listed.extend_from_slice(sources);
        listed.sort();
        listed.dedup();
        merged[DNDBEYOND_IDS] = json!(listed);
        changed.push(DNDBEYOND_IDS);
    }
    if let Some(note) = note.filter(|note| note.kind == target.kind) {
        let mut data = false;
        for field in RULE_FIELDS {
            match (json_field(note, field), json_field(&target, field)) {
                (Some(value), None) => {
                    merged[field] = value;
                    changed.push(field);
                    data = true;
                }
                (Some(value), Some(existing)) if value != existing => {
                    return Err(format!("{} already has different rule data.", target.name));
                }
                _ => {}
            }
        }
        for field in FACT_FIELDS {
            if let Some(value) = json_field(note, field) {
                let mut filled = merged[field].take();
                let added = fill(&mut filled, &value);
                merged[field] = filled;
                if added {
                    changed.push(field);
                    data = true;
                }
            }
        }
        if data && let Some(report) = json_field(note, "splat_import") {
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
    let text = crate::content::formats::patch_model(current, &changes)?;
    Entry::parse(&path.to_string_lossy(), &text).map_err(|e| format!("{}: {e}", target.name))?;
    Ok(Some(SharedWrite {
        path: path.to_owned(),
        owner: live.owner().clone(),
        previous: previous.to_owned(),
        text,
    }))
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
    /// The package note named here lists this D&D Beyond ID, or has the same words.
    ToPackage(String),
    /// The package that held it is no longer enabled.
    ToCampaign,
    /// No current entry refers to it.
    Forget,
    /// This sheet still refers to a definition other than the approved one.
    UpdateSheet,
    /// A route that notes use, whose own note was not found while a file cannot be read: it
    /// cannot be checked. Always blocked; Apply never runs it.
    Unknown,
}
/// One change that the check found. A blocked one explains what the DM must decide first.
/// Apply runs a reviewed proposal only when a fresh check gives an equal one, with the same
/// private identity (`op`) of the files and routes it acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub change: Move,
    pub blocked: Option<String>,
    /// The sheet to update or a local file to inspect for a blocked change.
    pub review_file: Option<(Uuid, String)>,
    op: Op,
}
impl Proposal {
    /// The file a removal would archive, even when nothing puts it on hold.
    pub fn removal_path(&self) -> Option<&str> {
        match &self.op {
            Op::Forget {
                note: Some(note), ..
            } => Some(&note.path),
            _ => None,
        }
    }

    /// A proposal for page tests, with no identity behind it: Apply never runs it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(
        key: &str,
        name: &str,
        kind: &str,
        change: Move,
        blocked: Option<&str>,
    ) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            kind: kind.into(),
            change,
            blocked: blocked.map(str::to_owned),
            review_file: None,
            op: Op::Forget {
                route: None,
                note: None,
            },
        }
    }
}
/// What a proposal acts on, as the check found it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    /// Every route that lists the key, in key order, and each one's note (the same order).
    ToPackage {
        sources: Vec<String>,
        from: Vec<Held>,
        to: Target,
        notes: Vec<NoteFile>,
    },
    /// Back to the campaign package: its new id, and its note's path, set once here.
    ToCampaign {
        aliases: Vec<String>,
        sources: Vec<String>,
        from: Held,
        to_id: Uuid,
        path: String,
    },
    /// Also the unrouted notes.
    Forget {
        route: Option<Held>,
        note: Option<NoteFile>,
    },
    UpdateSheet {
        sheet: NoteFile,
        expected: BTreeSet<Uuid>,
    },
    /// A route that cannot be checked now (`Move::Unknown`).
    Unknown,
}
/// A route as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    key: String,
    id: Uuid,
    package: Option<Uuid>,
}
/// A package note a move goes to: its owner, its entry and its file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    package: Uuid,
    entry: Uuid,
    path: PathBuf,
}
/// One file inside the campaign, and the id it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
struct NoteFile {
    path: String,
    id: Uuid,
}
impl NoteFile {
    fn of(entry: &Entry) -> Self {
        Self {
            path: entry.path.clone(),
            id: entry.id,
        }
    }
}
/// A D&D Beyond definition's words, and the species of a character who has it.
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
/// Prefer explicit IDs over words. Two different suggestions also need a decision.
fn destination<'a>(
    destinations: &'a Destinations,
    sources: &[String],
    kind: &str,
    words: &BTreeMap<String, SourceWords>,
) -> Found<'a> {
    let listed = destinations.listed(sources);
    if !matches!(listed, Found::None) {
        return listed;
    }
    let mut candidates = BTreeMap::new();
    for source in sources.iter().filter_map(|id| words.get(id)) {
        match destinations.suggested(kind, source) {
            Found::None => {}
            several @ Found::Several(_) => return several,
            Found::One(shared, entry) => {
                candidates.insert(&entry.path, (shared, entry));
            }
        }
    }
    Found::of(candidates.into_values().collect())
}

/// A generated note connects its source IDs. Other versions of that note
/// may carry only some of them. Walk each connection in both directions once.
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

fn local_groups(manifest: &Manifest) -> BTreeMap<&String, Arc<[String]>> {
    let assigned = manifest.assignments();
    let mut holders = BTreeMap::new();
    let mut groups = Groups::default();
    for (key, route) in &manifest.routes {
        if route.path().is_none()
            || route
                .sources
                .iter()
                .any(|id| assigned.get(id).is_some_and(|keys| !keys.contains(key)))
        {
            continue;
        }
        if let Some(first) = route.sources.first() {
            holders.entry(first).or_insert_with(Vec::new).push(key);
            groups.join(route.sources.iter());
        }
    }
    let mut result = BTreeMap::new();
    for group in groups.sets() {
        let sources: Arc<[_]> = group.iter().copied().cloned().collect();
        for id in group {
            for key in holders.remove(id).into_iter().flatten() {
                result.insert(key, sources.clone());
            }
        }
    }
    result
}

/// A generated rule can refer to two approved keys. Join keys only when
/// the stored IDs or a generated note show they belong together. A species
/// note can hold independent traits with the very same destination.
fn return_groups<'a>(
    manifest: &'a Manifest,
    destinations: &Destinations,
    records: &[EntitySnapshot],
) -> BTreeMap<&'a String, Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut returning = BTreeMap::new();
    let mut shared = false;
    for (key, route) in &manifest.routes {
        if route.kind == "rule" && route.package().is_some() && !destinations.holds(route) {
            shared |= !seen.insert((route.package(), route.id));
            returning.insert(key, route);
        }
    }
    if !shared {
        return BTreeMap::new();
    }
    let mut groups = Groups::default();
    let mut join = |sources: &[String]| {
        let mut keys = sources
            .iter()
            .filter_map(|id| returning.get_key_value(id).map(|(&key, _)| key))
            .peekable();
        if let Some(&first) = keys.peek() {
            groups.join(keys.filter(|key| returning[first].shares_target(returning[key])));
        }
    };
    for route in returning.values() {
        join(&route.sources);
    }
    for record in records {
        if let Ok(notes) = record.content_notes() {
            for note in notes {
                if note.sources.len() > 1 {
                    join(&note.sources);
                }
            }
        }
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

/// Compares the routes with the enabled packages. It changes nothing.
pub fn check(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
) -> Result<Vec<Proposal>, String> {
    // Only the manifest read needs the lock during review.
    // Apply checks again under the lock before it can commit a reviewed choice.
    let manifest = Manifest::read(&saving(), campaign)?;
    check_with(campaign, destinations, records, &manifest)
}

/// `check` on a manifest already read.
fn check_with(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    manifest: &Manifest,
) -> Result<Vec<Proposal>, String> {
    if manifest.previous.is_none() {
        return Ok(Vec::new());
    }
    let notes = Notes::read(campaign, KeyScope::All(destinations))?;
    // A note whose references cannot be read stops the check, as it always did.
    if let Some(error) = notes.reference_error() {
        return Err(error.to_owned());
    }
    let cached: BTreeSet<Uuid> = records
        .iter()
        .map(|record| record.definition.splat_id)
        .collect();
    // A note that cannot be read may use anything: no negative fact is known while one does.
    let unreadable = notes.complete().err().map(|unreadable| unreadable.words());
    let words = source_words(records);
    let mut proposals = Vec::new();
    // The assigned routes say what an existing sheet should use. A failed save can leave
    // the sheet pointing to the old note. Protect its destinations until it catches up.
    let assigned = manifest.assignments();
    let mut pending = BTreeSet::new();
    for record in records {
        let Some(sheet) = notes.here(record.definition.splat_id) else {
            continue;
        };
        let mut definitions = record.content_notes()?;
        let creature = definitions.pop().ok_or("Missing creature")?;
        let mut targets = BTreeMap::new();
        for note in definitions {
            let mut keys = note
                .sources
                .iter()
                .filter_map(|source| assigned.get(source))
                .flatten();
            if let Some(key) = keys.next() {
                let entry = Entry::parse_generated(&note.relative_path, &note.markdown)?;
                targets.insert(entry.id, &manifest.routes[key]);
            }
        }
        if targets.is_empty() {
            continue;
        }
        // Two definitions may point to one note. Each use on the generated sheet
        // needs its own reference, even if another item already uses the same ID.
        let generated = Entry::parse_generated(&creature.relative_path, &creature.markdown)?;
        let mut actual = notes.required(sheet);
        let mut expected = BTreeSet::new();
        let mut away = None;
        for reference in Notes::references(&generated)? {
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
                away = Some(error.words(&route.name));
            }
        }
        if !expected.is_empty() {
            pending.extend(expected.iter().copied());
            let blocked = unreadable
                .clone()
                .or_else(|| notes.seen_one(sheet.id).1)
                .or_else(|| blocker(sheet, &cached))
                .or(away);
            proposals.push(Proposal {
                key: format!("sheet:{}", sheet.id),
                name: sheet.name.clone(),
                kind: "character sheet".into(),
                change: Move::UpdateSheet,
                review_file: Some((sheet.id, sheet.path.clone())),
                blocked,
                op: Op::UpdateSheet {
                    sheet: NoteFile::of(sheet),
                    expected,
                },
            });
        }
    }
    let owner = destinations.owner(campaign)?;
    // The holders of each D&D Beyond ID a move can take, from the manifest, before any row is
    // decided: every route of the campaign package that lists the key, read or not, used or
    // not. A group that a package can take, and that a holder needs (one is used, or a note
    // cannot be read), is one shared row, and its holders have no rows of their own.
    struct Holder<'a> {
        held: Held,
        /// Its note, when it was read at the route's path.
        note: Option<&'a Entry>,
        file: NoteFile,
        /// Why it blocks the move, when it does.
        reason: Option<String>,
        route: &'a Route,
        /// Nothing uses it, as far as the read can tell.
        unused: bool,
    }
    let complete = notes.complete();
    // A broken note that has this id or requires it: the rows of that id wait for its file.
    let broken = |id: Uuid| -> Option<String> {
        let complete = complete.as_ref().ok()?;
        complete
            .users(id)
            .err()
            .or_else(|| complete.absent(id).err())
            .map(|unknown| unknown.words())
    };
    let definitions = local_groups(manifest);
    let mut groups: BTreeMap<&String, Vec<Holder>> = BTreeMap::new();
    for (key, route) in &manifest.routes {
        let Some(path) = route.path() else {
            continue;
        };
        let using = notes.users_seen(route.id);
        let (_, several) = notes.seen_one(route.id);
        let found = notes.route_note(route.id, path);
        let local = found.here();
        let unused = match &complete {
            Ok(complete) => matches!(complete.unused(route.id), Ok(true)),
            Err(_) => using.is_empty(),
        };
        let reason = broken(route.id)
            .or(several)
            .or_else(|| found.misplaced(path))
            .or_else(|| local.and_then(|note| kept_note(campaign, note)))
            .or_else(|| using.iter().find_map(|entry| blocker(entry, &cached)));
        let file = NoteFile {
            path: path.to_owned(),
            id: route.id,
        };
        if let Some(sources) = definitions.get(key) {
            groups.entry(&sources[0]).or_default().push(Holder {
                held: Held {
                    key: key.clone(),
                    id: route.id,
                    package: None,
                },
                note: local,
                file: file.clone(),
                reason: reason.clone(),
                route,
                unused,
            });
        }
    }
    // The routes that a shared row takes in: they have no row of their own (one fact, one row).
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for list in groups.into_values() {
        let sources = &definitions[&list[0].held.key];
        // Keep the key of a route that already made a round trip.
        let source = sources
            .iter()
            .find(|id| manifest.routes.contains_key(*id))
            .unwrap_or(&sources[0]);
        if list.iter().all(|holder| holder.unused) && complete.is_ok() {
            continue;
        }
        let first = list[0].route;
        let from: Vec<Held> = list.iter().map(|holder| holder.held.clone()).collect();
        let held_notes: Vec<NoteFile> = list.iter().map(|holder| holder.file.clone()).collect();
        // The unreadable file comes first: the DM always gets its name.
        let held_reason = unreadable
            .clone()
            .or_else(|| list.iter().find_map(|holder| holder.reason.clone()));
        let proposal = |change: Move, blocked: Option<String>, to: Target| Proposal {
            key: (*source).clone(),
            name: first.name.clone(),
            kind: first.kind.clone(),
            change,
            review_file: blocked.as_ref().and_then(|_| {
                list.iter()
                    .find_map(|holder| holder.note.filter(|_| holder.reason.is_some()))
                    .or(list[0].note)
                    .map(|entry| (entry.id, entry.path.clone()))
            }),
            blocked,
            op: Op::ToPackage {
                sources: sources.to_vec(),
                from: from.clone(),
                to,
                notes: held_notes.clone(),
            },
        };
        match destination(destinations, sources, &first.kind, &words) {
            Found::None => {}
            Found::One(shared, found) => {
                taken.extend(list.iter().map(|holder| holder.held.key.clone()));
                let live = destinations.target(shared.package.id, found.id);
                let reason = held_reason
                    .or_else(|| live.as_ref().err().map(|away| away.words(&found.name)))
                    .or_else(|| {
                        let live = live.as_ref().ok()?;
                        // Every holder's definition goes into the one note.
                        let mut write: Option<SharedWrite> = None;
                        for holder in &list {
                            let generated =
                                holder.note.and_then(|note| generated_entry(campaign, note));
                            match package_write(live, write.as_ref(), generated.as_ref(), sources) {
                                Err(reason) => return Some(reason),
                                Ok(Some(next)) => write = Some(next),
                                Ok(None) => {}
                            }
                        }
                        None
                    });
                proposals.push(proposal(
                    Move::ToPackage(label(shared, found)),
                    reason,
                    Target {
                        package: shared.package.id,
                        entry: found.id,
                        path: found.path.clone(),
                    },
                ));
            }
            Found::Several(names) => {
                taken.extend(list.iter().map(|holder| holder.held.key.clone()));
                proposals.push(proposal(
                    Move::ToPackage(names.join(", ")),
                    held_reason.or_else(|| {
                        Some(format!(
                            "More than one note fits. List {} in {DNDBEYOND_IDS} on the right note only.",
                            sources.join(", ")
                        ))
                    }),
                    Target {
                        package: Uuid::nil(),
                        entry: Uuid::nil(),
                        path: PathBuf::new(),
                    },
                ));
            }
        }
    }
    let mut returns = return_groups(manifest, destinations, records);
    taken.extend(returns.values().flatten().cloned());
    // Then each route's own row, unless a shared row took it in.
    for (key, route) in &manifest.routes {
        if taken.contains(key) {
            continue;
        }
        let using = notes.users_seen(route.id);
        let using = using.as_slice();
        let proposal = |key: &str, change: Move, reason: Option<String>, op: Op| {
            let mut review_file = None;
            let blocked = reason.or_else(|| {
                using.iter().find_map(|entry| {
                    let reason = blocker(entry, &cached)?;
                    review_file = Some((entry.id, entry.path.clone()));
                    Some(reason)
                })
            });
            if blocked.is_some()
                && let Op::Forget {
                    note: Some(note), ..
                } = &op
            {
                review_file = Some((note.id, note.path.clone()));
            }
            Proposal {
                key: key.to_owned(),
                name: route.name.clone(),
                kind: route.kind.clone(),
                change,
                blocked,
                review_file,
                op,
            }
        };
        let held = Held {
            key: key.clone(),
            id: route.id,
            package: route.package(),
        };
        // Two notes with this ID block removal.
        let (local, several) = match route.path() {
            Some(path) => (
                notes.route_note(route.id, path).here(),
                notes.seen_one(route.id).1,
            ),
            None => (None, None),
        };
        // Unused only by a complete read. While a file cannot be read, a route that no note read
        // uses is offered for removal, blocked with that file.
        let unused = match &complete {
            Ok(complete) => matches!(complete.unused(route.id), Ok(true)),
            Err(_) => using.is_empty(),
        };
        if unused && !pending.contains(&route.id) {
            // A removal acts on a note of the campaign package only (#968).
            let outside = local
                .and_then(|entry| PackagePath::new(campaign, &entry.path).err())
                .map(|outside| outside.words());
            let reason = unreadable
                .clone()
                .or_else(|| broken(route.id))
                .or_else(|| several.clone())
                .or(outside)
                .or_else(|| local.and_then(|entry| kept_note(campaign, entry)));
            proposals.push(proposal(
                key,
                Move::Forget,
                reason,
                Op::Forget {
                    route: Some(held),
                    note: local.map(NoteFile::of),
                },
            ));
        } else if let (Some(_), None, Some(partial)) = (
            route.path(),
            local,
            match &complete {
                Err(unknown) => Some(unknown.words()),
                Ok(_) => broken(route.id),
            },
        ) {
            // Its own note was not found while a file cannot be read: it may be that file.
            proposals.push(proposal(key, Move::Unknown, Some(partial), Op::Unknown));
        } else if route.package().is_some() && !destinations.holds(route) {
            // A note that cannot be read may be a sheet that uses it. The new note's path is set
            // once, here, from the route's name.
            let to_id = campaign_entry_id(owner, key);
            let path = note_path_for(&route.kind, &route.name, to_id);
            let reason = unreadable
                .clone()
                .or_else(|| broken(route.id))
                .or_else(|| notes.return_blocker(to_id, &path));
            let aliases = returns.remove(key).unwrap_or_default();
            let mut sources = route.sources.clone();
            for alias in &aliases {
                sources.extend_from_slice(&manifest.routes[alias].sources);
            }
            sources.sort();
            sources.dedup();
            proposals.push(proposal(
                key,
                Move::ToCampaign,
                reason,
                Op::ToCampaign {
                    aliases,
                    sources,
                    from: held,
                    to_id,
                    path,
                },
            ));
        }
    }
    // A failed apply or an outside change can leave a note that no route knows.
    let mut seen = BTreeSet::new();
    let routed: BTreeSet<Uuid> = manifest.routes.values().map(|route| route.id).collect();
    for note in notes.entries().iter().filter(|entry| {
        // The folder first: no question is asked of a note outside the campaign package.
        in_folder(&entry.path)
            && !is_manifest(entry)
            && !routed.contains(&entry.id)
            && match notes.complete() {
                Ok(complete) => matches!(complete.unused(entry.id), Ok(true)),
                Err(_) => notes.users_seen(entry.id).is_empty(),
            }
    }) {
        if !seen.insert(note.id) {
            continue;
        }
        let (_, several) = notes.seen_one(note.id);
        let blocked = several
            .or_else(|| {
                PackagePath::new(campaign, &note.path)
                    .err()
                    .map(|outside| outside.words())
            })
            .or_else(|| kept_note(campaign, note))
            .or_else(|| unreadable.clone());
        proposals.push(Proposal {
            key: format!("{UNROUTED}{}", note.id),
            name: note.name.clone(),
            kind: note.kind.clone(),
            change: Move::Forget,
            review_file: blocked.as_ref().map(|_| (note.id, note.path.clone())),
            blocked,
            op: Op::Forget {
                route: None,
                note: Some(NoteFile::of(note)),
            },
        });
    }
    Ok(proposals)
}
fn unreadable_words(path: &str) -> String {
    format!("{path} cannot be read, so Splat cannot tell whether it uses this.")
}
/// Why a package note is not one target: other files of its package hold its id.
fn several_in_package(shared: &Shared, found: &SharedEntry) -> Option<String> {
    let same: Vec<&SharedEntry> = shared
        .index
        .entries
        .iter()
        .filter(|entry| entry.id == found.id)
        .collect();
    (same.len() > 1).then(|| {
        format!(
            "{} notes in {} have this identity: {}. Keep one.",
            same.len(),
            shared.package.name,
            same.iter()
                .map(|entry| {
                    let path = entry
                        .path
                        .strip_prefix(&shared.package.path)
                        .unwrap_or(&entry.path);
                    path.to_string_lossy().into_owned()
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}
fn no_saved_data(name: &str) -> String {
    format!("{name} has no saved D&D Beyond data. Read the sheet first.")
}
/// Why the files read with one id are not one note, when there are several.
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
    let copy = super::campaign::parts(&text);
    if !copy.intact {
        Some("It has local edits.".into())
    } else if copy.notes != super::campaign::PERSONAL_NOTES {
        Some("It has personal notes.".into())
    } else {
        None
    }
}
fn generated_entry(campaign: &Path, note: &Entry) -> Option<Entry> {
    let text = fs::read_to_string(campaign.join(&note.path)).ok()?;
    Entry::parse(&note.path, super::campaign::parts(&text).generated).ok()
}

/// What Apply did: one line per reviewed choice, in the order they came, and the record of
/// every write it made (its Undo).
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "an Apply’s lines say what was done; a caller that drops them tells the DM nothing"]
pub struct Applied {
    /// Made only from the reviewed proposals (`Slots`): one line for each, in order.
    lines: Lines,
    /// Made by `apply` alone, as it wrote (`disk::recording`); shared by the copies of a report.
    writes: Arc<Writes>,
    /// The campaign it changed: its Undo asks its notes what still needs a note it removes.
    campaign: PathBuf,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub proposal: Proposal,
    pub outcome: Outcome,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The route and its sheets are up to date. Removal is reviewed separately.
    Moved,
    /// The note is archived (when there was one) and the route is gone (when there was one).
    Removed { archived: Option<PathBuf> },
    /// It changed after the review. Nothing was written for it.
    Stale,
    /// Not done, and why. `added`: a destination written before the stop.
    /// `archived`: a copy made before removal stopped, even if the original still exists.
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
    /// A report with these lines and no writes, so no Undo (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn of_lines(lines: Vec<Line>) -> Self {
        Self {
            lines: Lines::for_tests(lines),
            writes: Arc::default(),
            campaign: PathBuf::new(),
        }
    }

    /// A report with these lines whose record does not know what `path` held before it, so
    /// it wrote and has no Undo (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn not_known_for_tests(lines: Vec<Line>, path: &Path, why: NotKnown) -> Self {
        let mut writes = Writes::default();
        writes.mark_not_known(path, why);
        Self {
            lines: Lines::for_tests(lines),
            writes: Arc::new(writes),
            campaign: PathBuf::new(),
        }
    }

    /// What was done: one line per reviewed choice, in the order they came.
    pub fn lines(&self) -> &[Line] {
        self.lines.as_slice()
    }

    /// Whether this Apply wrote anything.
    pub fn wrote(&self) -> bool {
        !self.writes.is_empty()
    }

    /// Whether this Apply has an Undo: it wrote, and its record knows what every file held
    /// before it.
    pub fn undoable(&self) -> bool {
        self.wrote() && self.writes.not_known().is_none()
    }

    /// Why this Apply has no Undo: the first file whose state before it is not known.
    pub fn not_known(&self) -> Option<(&Path, NotKnown)> {
        self.writes.not_known()
    }

    /// The files this Apply changed (tests).
    pub fn changed(&self) -> impl Iterator<Item = &Path> {
        self.writes.paths()
    }

    /// Puts back every file this Apply changed, whole or not, under the save lock (a sheet save
    /// on another thread waits). Only while each file still holds what this Apply left; an
    /// archive it made goes only while it holds the bytes it got. See [`Undone`].
    pub fn undo(&self) -> Undone {
        let _saving = saving();
        self.writes
            .undo(|changes| still_needed(&self.campaign, changes))
    }

    /// How many choices are done: moved or removed.
    #[must_use = "the count of what was done is the only reason to ask for it"]
    pub fn done(&self) -> usize {
        self.lines()
            .iter()
            .filter(|line| matches!(line.outcome, Outcome::Moved | Outcome::Removed { .. }))
            .count()
    }
}

/// Recheck the choices and plan the sheet saves under the save lock. Publish definitions,
/// routes and then sheets. Only an explicitly reviewed removal can archive an unused note.
///
/// ```compile_fail
/// #![deny(unused_must_use)]
/// use splat_character::character::campaign_package::{apply, Destinations};
/// // A dropped result does not compile: the DM would be told nothing.
/// apply(std::path::Path::new("/c"), &Destinations::default(), &[], &[]);
/// ```
/// The same call that keeps its lines compiles:
/// ```no_run
/// #![deny(unused_must_use)]
/// use splat_character::character::campaign_package::{apply, Destinations};
/// let applied = apply(std::path::Path::new("/c"), &Destinations::default(), &[], &[]);
/// assert!(applied.lines().is_empty());
/// ```
///
/// Its lines are one per reviewed proposal, in order, made only from them (`Slots`): a caller
/// cannot add, drop or swap one.
///
/// ```compile_fail
/// use splat_character::character::campaign_package::{Applied, Line};
/// fn grow(applied: &mut Applied, line: Line) {
///     applied.lines.push(line); // <- a line no reviewed proposal gave
/// }
/// ```
///
/// Every write it makes goes into its record, as it writes (`disk::recording`): the report's
/// Undo puts back exactly what this Apply changed, whole or not.
#[must_use = "an Apply’s lines say what was done; a caller that drops them tells the DM nothing"]
pub fn apply(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
) -> Applied {
    let (lines, writes) =
        disk::recording(|| apply_lines(campaign, destinations, records, reviewed));
    Applied {
        lines,
        writes: Arc::new(writes),
        campaign: campaign.to_owned(),
    }
}

/// The question the forward removal asks (`Complete::users`), for the notes an Undo removes
/// (the notes its Apply made): does a note the Undo leaves as it is (one the DM wrote or edited
/// since) need one? A note the batch puts back keeps the id it held, so a removed note whose id
/// it holds stays found. `Some`: the Undo refuses, by the name of the note that needs it.
fn still_needed(campaign: &Path, changes: &[Change]) -> Option<Undone> {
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
    if removed.is_empty() {
        return None;
    }
    let notes = match Notes::read(campaign, KeyScope::Campaign) {
        Ok(notes) => notes,
        Err(error) => return Some(Undone::Refused(error)),
    };
    let complete = match notes.complete() {
        Ok(complete) => complete,
        Err(unreadable) => return Some(Undone::Refused(unreadable.words())),
    };
    let touched: BTreeSet<String> = changes
        .iter()
        .filter_map(|change| relative(&change.path))
        .collect();
    let restored: Vec<Entry> = changes
        .iter()
        .filter_map(|change| parsed(&change.path, change.after.as_deref()))
        .collect();
    for (change, id) in removed {
        let kept = notes
            .with_id(id)
            .any(|entry| !touched.contains(&entry.path))
            || restored.iter().any(|entry| entry.id == id);
        if kept {
            continue;
        }
        let users = match complete.users(id) {
            Ok(users) => users,
            Err(unreadable) => return Some(Undone::Refused(unreadable.words())),
        };
        // A note the batch puts back holds its words from before the Apply: what it needs, it
        // needed then. Only a note the Undo leaves as it is now can need a note made since.
        if let Some(user) = users
            .into_iter()
            .find(|entry| !touched.contains(&entry.path))
        {
            return Some(Undone::Needed {
                note: change.path.clone(),
                user: user.name.clone(),
            });
        }
    }
    None
}

/// One outcome slot for each reviewed proposal, and the lines made from them: the one way to
/// make [`Applied`]'s lines, so they are one per reviewed proposal, in order, however Apply ends.
mod slots {
    use super::{Line, Outcome, Proposal};

    /// A slot per reviewed proposal. It derefs to a slice: a slot can be set, never added or
    /// removed.
    pub(super) struct Slots<'a> {
        reviewed: &'a [Proposal],
        outcomes: Box<[Option<Outcome>]>,
    }

    impl<'a> Slots<'a> {
        pub(super) fn new(reviewed: &'a [Proposal]) -> Self {
            Self {
                reviewed,
                outcomes: vec![None; reviewed.len()].into_boxed_slice(),
            }
        }

        /// Every slot not yet set is not done, for `reason`.
        pub(super) fn stop(&mut self, reason: &str) {
            for outcome in self.outcomes.iter_mut().filter(|outcome| outcome.is_none()) {
                *outcome = Some(Outcome::not_done(reason));
            }
        }

        /// A line per reviewed proposal, in order; a slot never set says Apply stopped.
        pub(super) fn into_lines(self) -> Lines {
            Lines(
                self.reviewed
                    .iter()
                    .zip(self.outcomes)
                    .map(|(proposal, outcome)| Line {
                        proposal: proposal.clone(),
                        outcome: outcome.unwrap_or_else(|| Outcome::not_done("Apply stopped.")),
                    })
                    .collect(),
            )
        }
    }

    impl std::ops::Deref for Slots<'_> {
        type Target = [Option<Outcome>];
        fn deref(&self) -> &Self::Target {
            &self.outcomes
        }
    }

    impl std::ops::DerefMut for Slots<'_> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.outcomes
        }
    }

    /// An Apply's lines, made only by [`Slots::into_lines`].
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) struct Lines(Box<[Line]>);

    impl Lines {
        pub(super) fn as_slice(&self) -> &[Line] {
            &self.0
        }

        /// Lines made by hand, for a report in a test.
        #[cfg(any(test, feature = "test-support"))]
        pub(super) fn for_tests(lines: Vec<Line>) -> Self {
            Self(lines.into_boxed_slice())
        }
    }
}
use slots::{Lines, Slots};

fn apply_lines(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
) -> Lines {
    let mut outcomes = Slots::new(reviewed);
    let mut updates = BTreeMap::<usize, Vec<Uuid>>::new();
    let mut shared = BTreeSet::new();
    let mut removals: Vec<usize> = Vec::new();
    {
        // Check again under the lock, using the manifest that Apply will replace.
        let saving = saving();
        let manifest = match Manifest::read(&saving, campaign) {
            Ok(manifest) => manifest,
            Err(error) => {
                outcomes.stop(&error);
                return outcomes.into_lines();
            }
        };
        let fresh = match check_with(campaign, destinations, records, &manifest) {
            Ok(fresh) => fresh,
            Err(error) => {
                outcomes.stop(&error);
                return outcomes.into_lines();
            }
        };
        let mut moves = Vec::new();
        let mut seen = BTreeSet::new();
        for (at, proposal) in reviewed.iter().enumerate() {
            // Each key names one operation: a second proposal with a key already sent is stale.
            let runs = seen.insert(&proposal.key)
                && proposal.blocked.is_none()
                && fresh.contains(proposal);
            if !runs {
                outcomes[at] = Some(Outcome::Stale);
                continue;
            }
            match proposal.op {
                Op::ToPackage { .. } | Op::ToCampaign { .. } | Op::UpdateSheet { .. } => {
                    moves.push(at)
                }
                Op::Forget { .. } => removals.push(at),
                // Always blocked, so never fresh and unblocked: kept here for the match.
                Op::Unknown => outcomes[at] = Some(Outcome::Stale),
            }
        }
        if !moves.is_empty() {
            match plan_moves(
                &saving,
                campaign,
                destinations,
                records,
                reviewed,
                &manifest,
                moves,
            ) {
                Err(error) => {
                    outcomes.stop(&error);
                    return outcomes.into_lines();
                }
                Ok(planned) => {
                    for (at, reason) in planned.refused {
                        outcomes[at] = Some(Outcome::not_done(reason));
                    }
                    if !planned.moves.is_empty() {
                        let mut written = BTreeSet::new();
                        let committed = (|| {
                            for write in planned.writes.values() {
                                replaced(&write.path, write.publish(&saving)?)?;
                                written.insert(write.path.clone());
                            }
                            for (path, note) in &planned.local {
                                note.publish(&saving)?;
                                written.insert(path.clone());
                            }
                            if planned.manifest.routes != manifest.routes {
                                planned.manifest.write(
                                    &saving,
                                    campaign,
                                    destinations.owner(campaign)?,
                                )?;
                            }
                            Ok::<_, String>(())
                        })();
                        if let Err(reason) = committed {
                            for &at in &planned.moves {
                                let added = planned
                                    .targets
                                    .get(&at)
                                    .filter(|path| written.contains(path.as_path()))
                                    .cloned();
                                outcomes[at] = Some(Outcome::NotDone {
                                    reason: reason.clone(),
                                    added,
                                    archived: None,
                                });
                            }
                            outcomes.stop(&reason);
                            return outcomes.into_lines();
                        }
                        for at in planned.moves {
                            if let Op::ToPackage { to, .. } = &reviewed[at].op {
                                shared.insert(to.path.clone());
                            }
                        }
                        updates = planned.updates;
                    }
                }
            }
        }
    }
    // A sheet carrying several definitions is written once. Its normal save first
    // checks the approved routes and the words currently on disk.
    let mut failed = BTreeMap::new();
    let sheets: BTreeSet<_> = updates.values().flatten().copied().collect();
    for record in records
        .iter()
        .filter(|r| sheets.contains(&r.definition.splat_id))
    {
        if let Err(error) = record.save_for_apply(campaign, destinations, &shared) {
            failed.insert(
                record.definition.splat_id,
                format!(
                    "The routes are in place. Splat could not finish saving {}. {error} Review the package again.",
                    record.definition.splat_name
                ),
            );
        }
    }
    for (at, sheets) in updates {
        outcomes[at] = Some(match sheets.iter().find_map(|id| failed.get(id)) {
            Some(reason) => Outcome::not_done(reason),
            None => Outcome::Moved,
        });
    }
    if !removals.is_empty() {
        remove(
            &saving(),
            campaign,
            destinations,
            reviewed,
            &removals,
            &mut outcomes,
        );
    }
    outcomes.into_lines()
}

/// The moves that can go: the planned manifest, the package-note writes, and the refusals.
struct Planned {
    manifest: Manifest,
    moves: Vec<usize>,
    writes: BTreeMap<PathBuf, SharedWrite>,
    local: BTreeMap<PathBuf, super::campaign::Note>,
    updates: BTreeMap<usize, Vec<Uuid>>,
    targets: BTreeMap<usize, PathBuf>,
    refused: Vec<(usize, String)>,
}

/// The new routes in a copy of the manifest, the destination writes,
/// and a dry run of every sheet save against the copy. A move that fails is refused and taken
/// out, and the rest is planned again, until none fails. Nothing is written.
fn plan_moves(
    _saving: &Saving,
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
    manifest: &Manifest,
    mut moves: Vec<usize>,
) -> Result<Planned, String> {
    let notes = Notes::read(campaign, KeyScope::All(destinations))?;
    // The fresh check blocks a move while a note cannot be read; this read must agree.
    let complete = notes.complete().map_err(|unreadable| unreadable.words())?;
    let entries = notes.entries();
    // The sheets that must follow a key: cached ones that carry it and have a file now. A
    // sheet with no file is not saved, which would make one.
    // A sheet whose file uses an old place owes a save too, also when its newer cached record
    // no longer carries the key: its save drops the reference or follows the route.
    // A sheet whose file fails a check stops the move: it can neither follow nor be left out.
    let follow = |proposal: &Proposal| -> Result<Vec<&EntitySnapshot>, String> {
        let olds: Vec<Uuid> = match &proposal.op {
            Op::ToPackage { from, .. } => from.iter().map(|held| held.id).collect(),
            Op::ToCampaign { from, .. } => vec![from.id],
            Op::UpdateSheet { sheet, .. } => {
                return records
                    .iter()
                    .find(|record| record.definition.splat_id == sheet.id)
                    .map(|record| vec![record])
                    .ok_or_else(|| no_saved_data(&proposal.name));
            }
            Op::Forget { .. } | Op::Unknown => Vec::new(),
        };
        let sources = match &proposal.op {
            Op::ToPackage { sources, .. } | Op::ToCampaign { sources, .. } => sources,
            _ => unreachable!("only a move asks sheets to follow"),
        };
        let mut owed = Vec::new();
        for record in records {
            let carries = record.content_notes().map_or(true, |notes| {
                notes
                    .iter()
                    .any(|note| note.sources.iter().any(|source| sources.contains(source)))
            });
            let id = record.definition.splat_id;
            // The read is complete: a sheet with no file read has none.
            let Some(file) = notes.here(id) else {
                if carries {
                    complete.absent(id).map_err(|unknown| unknown.words())?;
                }
                continue;
            };
            if carries || notes.requires_any(file, &olds) {
                owed.push(record);
            }
        }
        Ok(owed)
    };
    let all: BTreeMap<usize, Result<Vec<&EntitySnapshot>, String>> = moves
        .iter()
        .map(|&at| (at, follow(&reviewed[at])))
        .collect();
    let none = Vec::new();
    let owing = |at: &usize| all[at].as_ref().unwrap_or(&none);
    let mut refused: BTreeMap<usize, String> = BTreeMap::new();
    loop {
        let mut planned = manifest.clone();
        let mut writes: BTreeMap<PathBuf, SharedWrite> = BTreeMap::new();
        let mut targets = BTreeMap::new();
        let mut local = BTreeMap::new();
        let mut failed: BTreeMap<usize, String> = BTreeMap::new();
        for &at in &moves {
            let proposal = &reviewed[at];
            let key = &proposal.key;
            if let Err(reason) = &all[&at] {
                failed.insert(at, reason.clone());
                continue;
            }
            match &proposal.op {
                Op::ToPackage {
                    sources,
                    from,
                    to,
                    notes: held,
                } => {
                    let Some(holder) = from.first().and_then(|held| manifest.routes.get(&held.key))
                    else {
                        failed.insert(at, format!("Could not find {}.", proposal.name));
                        continue;
                    };
                    // Each holder's definition goes into the note, on what the writes before
                    // it made of the file. Only a change of this move's own counts as added.
                    let live = match destinations.target(to.package, to.entry) {
                        Ok(live) => live,
                        Err(away) => {
                            failed.insert(at, away.words(&proposal.name));
                            continue;
                        }
                    };
                    let mut refusal = None;
                    for note in held {
                        // The note at the route's path with its id, as the check found it.
                        let found = notes.route_note(note.id, &note.path);
                        if let Some(reason) = found.misplaced(&note.path) {
                            refusal = Some(reason);
                            break;
                        }
                        let generated = found
                            .here()
                            .and_then(|entry| generated_entry(campaign, entry));
                        match package_write(
                            &live,
                            writes.get(&to.path),
                            generated.as_ref(),
                            sources,
                        ) {
                            Err(reason) => {
                                refusal = Some(reason);
                                break;
                            }
                            Ok(Some(write)) => {
                                writes.insert(to.path.clone(), write);
                                targets.insert(at, to.path.clone());
                            }
                            Ok(None) => {}
                        }
                    }
                    if let Some(reason) = refusal {
                        failed.insert(at, reason);
                        continue;
                    }
                    planned.routes.insert(
                        key.clone(),
                        Route {
                            name: holder.name.clone(),
                            kind: holder.kind.clone(),
                            id: to.entry,
                            place: Place::Package {
                                package: to.package,
                                // A sheet saved while the target is away keeps a link to it.
                                link: Some(link_to(
                                    &campaign.join("Characters").join("D&D Beyond"),
                                    &to.path,
                                )),
                            },
                            sources: sources.clone(),
                        },
                    );
                    for held in from {
                        if held.key != *key {
                            planned.routes.remove(&held.key);
                        }
                    }
                }
                // The route says so, so that a save cannot send it to another package instead.
                Op::ToCampaign {
                    to_id,
                    path,
                    aliases,
                    sources,
                    ..
                } => {
                    if let Some(reason) = notes.return_blocker(*to_id, path) {
                        failed.insert(at, reason);
                        continue;
                    }
                    for alias in aliases {
                        planned.routes.remove(alias);
                    }
                    let Some(route) = planned.routes.get_mut(key) else {
                        failed.insert(at, format!("Could not find {}.", proposal.name));
                        continue;
                    };
                    route.sources.clone_from(sources);
                    route.id = *to_id;
                    route.place = Place::Campaign { path: path.clone() };
                    targets.insert(at, campaign.join(path));
                }
                Op::Forget { .. } | Op::UpdateSheet { .. } | Op::Unknown => {}
            }
        }
        if failed.is_empty() {
            // Prepare new campaign definitions first. No route names a new destination
            // until its note has been published.
            let paths: BTreeSet<_> = targets.values().collect();
            let sheets: BTreeMap<Uuid, &EntitySnapshot> = moves
                .iter()
                .flat_map(&owing)
                .map(|record| (record.definition.splat_id, *record))
                .collect();
            for (id, record) in sheets {
                match record.destinations(campaign, destinations, &planned) {
                    Ok(notes) => {
                        for note in notes {
                            if paths.contains(&note.path) {
                                local.entry(note.path.clone()).or_insert(note);
                            }
                        }
                    }
                    Err(error) => {
                        let name = sheet_name(entries, records, id);
                        for &at in &moves {
                            if owing(&at).iter().any(|r| r.definition.splat_id == id) {
                                failed
                                    .entry(at)
                                    .or_insert_with(|| format!("{name}: {error}"));
                            }
                        }
                    }
                }
            }
        }
        if failed.is_empty() {
            // If the cache dropped the last copy, there is no local definition to publish.
            // Keep the old route until a review sees that the sheets dropped their references.
            for &at in &moves {
                if let Op::ToCampaign { aliases, .. } = &reviewed[at].op
                    && !local.contains_key(&targets[&at])
                {
                    for key in std::iter::once(&reviewed[at].key).chain(aliases) {
                        planned
                            .routes
                            .insert(key.clone(), manifest.routes[key].clone());
                    }
                }
            }
            let updates = moves
                .iter()
                .map(|&at| {
                    (
                        at,
                        owing(&at)
                            .iter()
                            .map(|record| record.definition.splat_id)
                            .collect(),
                    )
                })
                .collect();
            return Ok(Planned {
                updates,
                local,
                manifest: planned,
                moves,
                writes,
                targets,
                refused: refused.into_iter().collect(),
            });
        }
        moves.retain(|at| !failed.contains_key(at));
        refused.extend(failed);
    }
}

fn sheet_name(entries: &[Entry], records: &[EntitySnapshot], id: Uuid) -> String {
    entries
        .iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.name.clone())
        .or_else(|| {
            records
                .iter()
                .find(|record| record.definition.splat_id == id)
                .map(|record| record.definition.splat_name.clone())
        })
        .unwrap_or_else(|| id.to_string())
}

/// Archive only explicit removals that still have no references.
fn remove(
    saving: &Saving,
    campaign: &Path,
    destinations: &Destinations,
    reviewed: &[Proposal],
    rows: &[usize],
    outcomes: &mut [Option<Outcome>],
) {
    let read = Manifest::read(saving, campaign).and_then(|manifest| {
        Notes::read(campaign, KeyScope::All(destinations)).map(|notes| (manifest, notes))
    });
    let (mut manifest, notes) = match read {
        Ok(read) => read,
        Err(error) => {
            for &at in rows {
                outcomes[at] = Some(Outcome::not_done(error.clone()));
            }
            return;
        }
    };
    // Nothing goes while the references cannot all be read: a note may still need it.
    if let Some(error) = notes.reference_error() {
        for &at in rows {
            outcomes[at] = Some(Outcome::not_done(error.to_owned()));
        }
        return;
    }
    let routed: BTreeSet<_> = manifest.routes.values().map(|route| route.id).collect();
    let mut archives: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut routes_gone = Vec::new();
    for &at in rows {
        let proposal = &reviewed[at];
        let Op::Forget { route, note } = &proposal.op else {
            continue;
        };
        // Nothing goes while a note cannot be read: it may use anything.
        let ids: Vec<Uuid> = route
            .iter()
            .map(|held| held.id)
            .chain(note.iter().map(|note| note.id))
            .collect();
        let unused: Result<Vec<bool>, Unreadable> = notes
            .complete()
            .and_then(|complete| ids.iter().map(|id| complete.unused(*id)).collect());
        let unused = match unused {
            Ok(unused) => unused,
            Err(unreadable) => {
                outcomes[at] = Some(Outcome::not_done(unreadable.words()));
                continue;
            }
        };
        if unused.contains(&false) {
            outcomes[at] = Some(Outcome::not_done(format!(
                "{} is used again.",
                proposal.name
            )));
            continue;
        }
        // Another choice can put a previously unrouted note back in use even
        // before a sheet succeeds in saving its new reference.
        let changed = match route {
            Some(held) => !manifest
                .routes
                .get(&held.key)
                .is_some_and(|now| now.id == held.id && now.package() == held.package),
            None => note.as_ref().is_some_and(|note| routed.contains(&note.id)),
        };
        if changed {
            outcomes[at] = Some(Outcome::not_done("Its route changed."));
            continue;
        }
        let mut archived = None;
        if let Some(note) = note {
            if let Some(archive) = archives.get(&note.path) {
                archived = Some(archive.clone());
            } else {
                let path = match PackagePath::new(campaign, &note.path) {
                    Ok(path) => path,
                    Err(outside) => {
                        outcomes[at] = Some(Outcome::not_done(outside.words()));
                        continue;
                    }
                };
                match retire(&path, note.id) {
                    Ok(Retired::Archived(archive)) => {
                        archives.insert(note.path.clone(), archive.clone());
                        archived = Some(archive);
                    }
                    Ok(Retired::Kept(reason)) => {
                        outcomes[at] = Some(Outcome::not_done(reason));
                        continue;
                    }
                    Ok(Retired::Gone) => {
                        outcomes[at] = Some(Outcome::not_done(format!(
                            "{} is no longer there.",
                            path.relative()
                        )));
                        continue;
                    }
                    Err(error) => {
                        outcomes[at] = Some(error.outcome());
                        continue;
                    }
                }
            }
        }
        match route {
            Some(held) => {
                manifest.routes.remove(&held.key);
                routes_gone.push((at, archived));
            }
            None => outcomes[at] = Some(Outcome::Removed { archived }),
        }
    }
    if routes_gone.is_empty() {
        return;
    }
    let saved = manifest.write(saving, campaign, Uuid::nil());
    for (at, archived) in routes_gone {
        outcomes[at] = Some(match &saved {
            Ok(()) => Outcome::Removed { archived },
            Err(reason) => Outcome::NotDone {
                reason: reason.clone(),
                added: None,
                archived,
            },
        });
    }
}

/// Once an archive exists, every later refusal must account for that copy.
#[derive(Debug)]
struct RemovalError {
    reason: String,
    archived: Option<PathBuf>,
}
impl From<String> for RemovalError {
    fn from(reason: String) -> Self {
        Self {
            reason,
            archived: None,
        }
    }
}
impl RemovalError {
    fn outcome(self) -> Outcome {
        Outcome::NotDone {
            reason: self.reason,
            added: None,
            archived: self.archived,
        }
    }
}

fn after_archive(
    archive: super::campaign::Archive,
    remove: impl FnOnce(&super::campaign::Archive) -> Result<(), String>,
) -> Result<PathBuf, RemovalError> {
    let result = remove(&archive);
    let path = archive.into_path();
    match result {
        Ok(()) => Ok(path),
        Err(reason) => Err(RemovalError {
            reason,
            archived: Some(path),
        }),
    }
}

/// What a removal did with a note.
#[derive(Debug, PartialEq, Eq)]
enum Retired {
    Archived(PathBuf),
    Kept(String),
    /// No note is at the path.
    Gone,
}

/// Moves a generated note with no edits or personal notes, which holds `id`, to its archive.
/// The guarded removal verifies the archived bytes against the current note.
fn retire(note: &PackagePath, id: Uuid) -> Result<Retired, RemovalError> {
    let path = note.as_path();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Retired::Gone),
        Err(e) => return Err(splat_content::file_fault::on_read(path)(e).into()),
    };
    let copy = super::campaign::parts(&text);
    if !copy.intact {
        return Ok(Retired::Kept("It has local edits.".into()));
    }
    if copy.notes != super::campaign::PERSONAL_NOTES {
        return Ok(Retired::Kept("It has personal notes.".into()));
    }
    if Entry::parse(&path.to_string_lossy(), copy.generated).map(|entry| entry.id) != Ok(id) {
        return Ok(Retired::Kept("Another note is at its path.".into()));
    }
    let archive = super::campaign::archive_copy(path, &text).map_err(|e| e.to_string())?;
    let path = after_archive(archive, |archive| {
        replaced(path, disk::remove(path, text.as_bytes(), archive))
    })?;
    Ok(Retired::Archived(path))
}

/// Replaces a file only if it still holds `previous`.
pub(super) fn replace(
    _saving: &Saving,
    path: &Path,
    previous: Option<&str>,
    text: &str,
) -> Result<(), String> {
    replaced(
        path,
        disk::write(path, previous.map(str::as_bytes), text.as_bytes()),
    )
}
fn replaced(path: &Path, outcome: splat_campaign::file_batch::Written) -> Result<(), String> {
    use splat_campaign::file_batch::{Refusal, Written};
    match outcome {
        Written::Done(()) => Ok(()),
        Written::Refused(Refusal::Changed | Refusal::Exists) => {
            Err(format!("{} changed during the save.", path.display()))
        }
        Written::Refused(refusal @ (Refusal::Unreadable(_) | Refusal::Io(_))) => {
            Err(refusal.words(path))
        }
        outcome @ Written::NotRestored { .. } => Err(outcome.words(path).unwrap_or_default()),
    }
}

/// The proof types of the writer: a value of one of them can be made only by the check it
/// stands for (the save lock taken, a package note proved to be the one, a note path inside
/// the campaign package, a read of the campaign's notes). Their fields are private to this
/// module, so no code outside it, the writer's tests included, can write a literal.
mod proof {
    use super::*;

    // Production and any operation involving shared packages are
    // exclusive. Test campaigns with no shared destinations can save
    // concurrently, but saves inside one campaign still take turns.
    static SAVING: std::sync::RwLock<()> = std::sync::RwLock::new(());
    pub(crate) fn saving() -> Saving {
        Saving {
            _guard: Guard::Exclusive {
                _all: SAVING.write().unwrap_or_else(PoisonError::into_inner),
            },
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn saving_to(campaign: &Path, destinations: &Destinations) -> Saving {
        use std::hash::{DefaultHasher, Hash, Hasher};
        if !destinations.packages.is_empty() {
            return saving();
        }
        let Ok(path) = campaign.canonicalize() else {
            return saving();
        };
        static ROOTS: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
        let mut hash = DefaultHasher::new();
        path.hash(&mut hash);
        let root = &ROOTS[hash.finish() as usize % ROOTS.len()];
        Saving {
            _guard: Guard::Campaign {
                _all: SAVING.read().unwrap_or_else(PoisonError::into_inner),
                _root: root.lock().unwrap_or_else(PoisonError::into_inner),
            },
        }
    }

    /// Proof of the non-reentrant lock for manifest and note updates.
    pub(crate) struct Saving {
        _guard: Guard,
    }

    enum Guard {
        Exclusive {
            _all: std::sync::RwLockWriteGuard<'static, ()>,
        },
        #[cfg(feature = "test-support")]
        Campaign {
            _all: std::sync::RwLockReadGuard<'static, ()>,
            _root: std::sync::MutexGuard<'static, ()>,
        },
    }

    /// A package note proved to be the one (`Destinations::target`).
    pub(super) struct Live<'a> {
        owner: &'a PackageOwner,
        path: &'a Path,
        id: Uuid,
        listed: &'a [String],
    }
    impl<'a> Live<'a> {
        /// The only way to a `Live`: `Destinations::target` asks for it.
        pub(super) fn of(
            destinations: &'a Destinations,
            package: Uuid,
            entry: Uuid,
        ) -> Result<Self, Away<'a>> {
            let shared = destinations.package(package).ok_or(Away::NotEnabled)?;
            shared.index.owner.check().map_err(Away::Owner)?;
            let found = shared.index.entries.iter().find(|found| found.id == entry);
            let found = found.ok_or(Away::Missing)?;
            if let Some(words) = several_in_package(shared, found) {
                return Err(Away::Several(words));
            }
            if !selected(&shared.package, found) {
                return Err(Away::NotSelected(&found.path));
            }
            Ok(Live {
                owner: &shared.index.owner,
                path: &found.path,
                id: found.id,
                listed: &found.dndbeyond_ids,
            })
        }
        pub(super) fn lists(&self, source: &str) -> bool {
            self.listed.iter().any(|id| id == source)
        }
        pub(super) fn owner(&self) -> &'a PackageOwner {
            self.owner
        }
        pub(super) fn path(&self) -> &'a Path {
            self.path
        }
        pub(super) fn id(&self) -> Uuid {
            self.id
        }
    }
    /// Why a route's package note is not the one now.
    #[derive(Debug)]
    pub(super) enum Away<'a> {
        /// The package is not enabled.
        NotEnabled,
        /// The package manifest changed hands or can no longer be read.
        Owner(String),
        /// No file of the package has the id.
        Missing,
        /// More than one file has it: the words name them.
        Several(String),
        /// The campaign does not select it: its one file.
        NotSelected(&'a Path),
    }
    impl Away<'_> {
        /// Why `name`'s package note cannot take a move now.
        pub(super) fn words(&self, name: &str) -> String {
            match self {
                Self::NotEnabled => format!("The package of {name} is not enabled."),
                Self::Owner(words) => words.clone(),
                Self::Missing => format!("{name} is no longer in its package."),
                Self::Several(words) => words.clone(),
                Self::NotSelected(_) => format!("The campaign does not select {name}."),
            }
        }
    }

    /// One read of the campaign's notes, and of what each one requires. It is the only reader of
    /// either in this file's Apply (`Destinations` reads other facts of its own folders).
    ///
    /// A positive fact holds for any read: this note is here, this note requires that id. A
    /// negative fact (no note has this id, this sheet has no file, nothing requires this id)
    /// holds only for a complete read, and only [`Notes::complete`] gives it: while a file of
    /// the campaign of which nothing is known cannot be parsed, it refuses and names the first
    /// one. A note that fails a check after its fields were read (`Folder::broken`) is known:
    /// it refuses only the answers about its own id, its own path and what it requires (#973).
    /// A parsed note whose references cannot be read stops every "nothing requires it" (R3).
    pub(super) struct Notes {
        entries: Vec<Entry>,
        /// What each entry requires, by its place in `entries`, as far as it could be read.
        required: Vec<Vec<Uuid>>,
        /// The places of the entries with each id, made once by the read.
        by_id: BTreeMap<Uuid, Vec<usize>>,
        /// The place of the entry at each path, made once by the read.
        by_path: BTreeMap<String, usize>,
        /// The places of the entries that require each id (the reverse of `required`), made once
        /// by the read, so that no question walks every note.
        users: BTreeMap<Uuid, Vec<usize>>,
        /// The first file that could not be parsed, of which nothing is known.
        unreadable: Option<String>,
        /// The notes that failed a check, as far as they were read: never an answer's note, only
        /// what stops one. Their paths, by id, by path and by each id they require.
        broken: Broken,
        /// The first note whose references could not all be read.
        references: Option<String>,
    }
    /// Why a negative fact is not known.
    #[derive(Clone, Debug)]
    pub(super) enum Unreadable {
        /// A file that cannot be parsed: it may be any note, and use anything.
        File(String),
        /// A note whose references cannot all be read.
        References(String),
    }
    impl Unreadable {
        /// Why nothing can count as unused.
        pub(super) fn words(&self) -> String {
            match self {
                Self::File(path) => unreadable_words(path),
                Self::References(error) => error.clone(),
            }
        }
    }
    #[cfg(test)]
    thread_local! {
        /// How many entry places the reads and the questions of `Notes` walked (tests).
        pub(super) static WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    fn walked(places: usize) {
        #[cfg(test)]
        WALKED.with(|count| count.set(count.get() + places));
        let _ = places;
    }
    /// Where a key that a note requires may lead (`Notes::read`).
    #[derive(Clone, Copy)]
    pub(super) enum KeyScope<'a> {
        /// Every question is about the campaign's own notes (an Undo): a
        /// key that no note of the campaign has names something else, which answers nothing.
        Campaign,
        /// The campaign's notes, the notes of each enabled package, and the SRD. A key that
        /// names none of them, or several, is not known, and the read names the note.
        All(&'a Destinations),
    }
    /// What a key leads to (`keyed`).
    enum Keyed {
        One(Uuid),
        /// Several notes, by their files.
        Several(Vec<String>),
        /// Nothing in a scope where that answers nothing (`KeyScope::Campaign`).
        Outside,
        /// Nothing at all.
        None,
    }
    /// The one rule for a key: the campaign's notes and the enabled packages' notes together,
    /// then the SRD when neither has it.
    fn keyed(
        campaign: &BTreeMap<&str, Vec<(Uuid, String)>>,
        scope: KeyScope<'_>,
        key: &str,
    ) -> Keyed {
        let mut found: Vec<(Uuid, String)> = campaign.get(key).cloned().unwrap_or_default();
        let KeyScope::All(destinations) = scope else {
            return match found.as_slice() {
                [] => Keyed::Outside,
                [(id, _)] => Keyed::One(*id),
                several => Keyed::Several(several.iter().map(|(_, path)| path.clone()).collect()),
            };
        };
        for shared in &destinations.packages {
            for (id, path) in shared.index.keys.get(key).into_iter().flatten() {
                if !found.iter().any(|(seen, _)| seen == id) {
                    found.push((*id, format!("{path} ({})", shared.package.name)));
                }
            }
        }
        if found.is_empty() {
            found.extend(
                builtin_keys()
                    .get(key)
                    .map(|(id, path)| (*id, format!("{path} (SRD)"))),
            );
        }
        match found.as_slice() {
            [] => Keyed::None,
            [(id, _)] => Keyed::One(*id),
            several => Keyed::Several(several.iter().map(|(_, path)| path.clone()).collect()),
        }
    }
    /// The SRD's notes by key, made once.
    fn builtin_keys() -> &'static BTreeMap<&'static str, (Uuid, &'static str)> {
        static KEYS: OnceLock<BTreeMap<&'static str, (Uuid, &'static str)>> = OnceLock::new();
        KEYS.get_or_init(|| {
            crate::content::builtin::entries()
                .iter()
                .filter_map(|entry| Some((entry.key.as_deref()?, (entry.id, entry.path.as_str()))))
                .collect()
        })
    }
    impl Notes {
        pub(super) fn read(campaign: &Path, scope: KeyScope<'_>) -> Result<Self, String> {
            let folder = crate::content::read_folder(campaign)?;
            let entries = folder.entries.clone();
            let mut references = None;
            // The campaign's notes with each key, with their files.
            let mut by_key: BTreeMap<&str, Vec<(Uuid, String)>> = BTreeMap::new();
            for entry in entries.iter().chain(folder.broken()) {
                if let Some(key) = entry.key.as_deref() {
                    let found = by_key.entry(key).or_default();
                    if !found.iter().any(|(id, _)| *id == entry.id) {
                        found.push((entry.id, entry.path.clone()));
                    }
                }
            }
            // One question for a valid note and a broken one alike.
            let mut required_ids = |entry: &Entry| {
                let found = match Self::references(entry) {
                    Ok(found) => found,
                    Err(error) => {
                        references.get_or_insert(error);
                        return Vec::new();
                    }
                };
                let mut ids = Vec::new();
                for reference in found {
                    match reference {
                        Reference::Id(id) => ids.push(id),
                        Reference::Key(key) => match keyed(&by_key, scope, &key) {
                            Keyed::One(id) => ids.push(id),
                            Keyed::Outside => {}
                            Keyed::Several(files) => {
                                references.get_or_insert(format!(
                                    "{}: the key {key} names {}, so Splat cannot tell which one it needs.",
                                    entry.path,
                                    files.join(" and ")
                                ));
                            }
                            Keyed::None => {
                                references.get_or_insert(format!(
                                    "{}: no note of the campaign or of its packages has the key {key}, so Splat cannot tell what it needs.",
                                    entry.path
                                ));
                            }
                        },
                    }
                }
                ids
            };
            let required: Vec<Vec<Uuid>> = entries.iter().map(&mut required_ids).collect();
            let mut broken = Broken::default();
            for entry in folder.broken() {
                broken
                    .by_id
                    .entry(entry.id)
                    .or_insert_with(|| entry.path.clone());
                broken.by_path.insert(entry.path.clone());
                for id in required_ids(entry) {
                    broken.users.entry(id).or_insert_with(|| entry.path.clone());
                }
            }
            let unreadable = folder.unknown().next().map(|error| error.path.clone());
            let mut by_id: BTreeMap<Uuid, Vec<usize>> = BTreeMap::new();
            let mut by_path: BTreeMap<String, usize> = BTreeMap::new();
            let mut users: BTreeMap<Uuid, Vec<usize>> = BTreeMap::new();
            walked(entries.len());
            for (at, (entry, required)) in entries.iter().zip(&required).enumerate() {
                by_id.entry(entry.id).or_default().push(at);
                by_path.insert(entry.path.clone(), at);
                for id in required {
                    let list = users.entry(*id).or_default();
                    if list.last() != Some(&at) {
                        list.push(at);
                    }
                }
            }
            Ok(Self {
                entries,
                required,
                by_id,
                by_path,
                users,
                unreadable,
                broken,
                references,
            })
        }
        /// Every note that was read.
        pub(super) fn entries(&self) -> &[Entry] {
            walked(self.entries.len());
            &self.entries
        }
        /// A note with this id that was read. None says nothing on its own: ask `complete()`.
        pub(super) fn here(&self, id: Uuid) -> Option<&Entry> {
            self.with_id(id).next()
        }
        /// The notes read with this id, from the index.
        pub(super) fn with_id(&self, id: Uuid) -> impl Iterator<Item = &Entry> {
            let places = self.by_id.get(&id).map_or(&[][..], Vec::as_slice);
            walked(places.len());
            places.iter().map(|at| &self.entries[*at])
        }
        /// A campaign route's note: the note at the route's path with the route's id, or why
        /// there is none. The only way to a route's note: nothing finds one by path alone or
        /// by id alone.
        pub(super) fn route_note(&self, id: Uuid, path: &str) -> RouteNote<'_> {
            let at_path = self.by_path.get(path).map(|at| &self.entries[*at]);
            match at_path {
                Some(entry) if entry.id == id => RouteNote::Here(entry),
                Some(entry) => RouteNote::Occupied(entry),
                // A readable copy elsewhere never stands for a broken note at the path.
                None if self.broken.by_path.contains(path) => RouteNote::Broken,
                None => self
                    .here(id)
                    .map_or(RouteNote::Missing, RouteNote::Elsewhere),
            }
        }
        /// A previous move can leave the campaign definition in place. If the DM
        /// moved it, writing the default path again would duplicate its ID.
        pub(super) fn return_blocker(&self, id: Uuid, path: &str) -> Option<String> {
            let (found, several) = self.seen_one(id);
            several
                .or_else(|| {
                    self.broken
                        .by_id
                        .get(&id)
                        .map(|path| unreadable_words(path))
                })
                .or_else(|| found.and_then(|_| self.route_note(id, path).misplaced(path)))
        }
        /// The first note read with this id, and why it is not one note when more were read.
        /// A broken note with this id counts as one of them.
        pub(super) fn seen_one(&self, id: Uuid) -> (Option<&Entry>, Option<String>) {
            let found: Vec<&Entry> = self.with_id(id).collect();
            let paths: Vec<&str> = found
                .iter()
                .map(|entry| entry.path.as_str())
                .chain(self.broken.by_id.get(&id).map(String::as_str))
                .collect();
            (found.first().copied(), several_notes(&paths))
        }
        /// The notes read that require this id. An empty list says nothing on its own.
        pub(super) fn users_seen(&self, id: Uuid) -> Vec<&Entry> {
            let places = self.users.get(&id).map_or(&[][..], Vec::as_slice);
            walked(places.len());
            places.iter().map(|at| &self.entries[*at]).collect()
        }
        pub(super) fn references(entry: &Entry) -> Result<Vec<Reference>, String> {
            crate::content::required_references(entry).or_stop()
        }
        pub(super) fn required(&self, entry: &Entry) -> BTreeMap<Uuid, usize> {
            let mut counts = BTreeMap::new();
            for id in &self.required[self.by_path[&entry.path]] {
                *counts.entry(*id).or_default() += 1;
            }
            counts
        }
        /// Whether this note, as read, requires one of these ids.
        pub(super) fn requires_any(&self, entry: &Entry, ids: &[Uuid]) -> bool {
            self.by_id.get(&entry.id).into_iter().flatten().any(|at| {
                std::ptr::eq(&self.entries[*at], entry)
                    && self.required[*at].iter().any(|id| ids.contains(id))
            })
        }
        /// A note's references could not all be read (the check stops on it, as it always did).
        pub(super) fn reference_error(&self) -> Option<&str> {
            self.references.as_deref()
        }
        /// The negative facts, when every file was read. A failed reference scan of a parsed
        /// note stops only "nothing requires it" (`Complete::users`).
        pub(super) fn complete(&self) -> Result<Complete<'_>, Unreadable> {
            match &self.unreadable {
                Some(path) => Err(Unreadable::File(path.clone())),
                None => Ok(Complete { notes: self }),
            }
        }
    }
    /// The broken notes whose facts are known (`Notes::broken`): only where they are, which ids
    /// they have and which they require. Each map names the first such file.
    #[derive(Default)]
    struct Broken {
        by_id: BTreeMap<Uuid, String>,
        by_path: BTreeSet<String>,
        users: BTreeMap<Uuid, String>,
    }
    /// Where a campaign route's note is, as read (`Notes::route_note`).
    #[derive(Clone, Copy, Debug)]
    pub(super) enum RouteNote<'a> {
        /// At the route's path, with its id.
        Here(&'a Entry),
        /// Another note is at the route's path.
        Occupied(&'a Entry),
        /// Nothing is at the route's path, and a note with its id is at another path.
        Elsewhere(&'a Entry),
        /// A note that fails a check is at the route's path: nothing may act on it.
        Broken,
        /// No note read is at the path or has the id. While a file cannot be read, that says
        /// nothing on its own: ask `Notes::complete`.
        Missing,
    }
    impl<'a> RouteNote<'a> {
        pub(super) fn here(self) -> Option<&'a Entry> {
            match self {
                Self::Here(entry) => Some(entry),
                _ => None,
            }
        }
        /// Why a move cannot take the note from `path`: it is not there.
        pub(super) fn misplaced(self, path: &str) -> Option<String> {
            match self {
                Self::Occupied(entry) => {
                    Some(format!("Another note, {}, is at {path}.", entry.name))
                }
                Self::Elsewhere(entry) => {
                    Some(format!("Its note is at {}, not at {path}.", entry.path))
                }
                Self::Broken => Some(unreadable_words(path)),
                Self::Here(_) | Self::Missing => None,
            }
        }
    }
    /// A read of every file of the campaign: only it says what is not there.
    #[derive(Clone, Copy)]
    pub(super) struct Complete<'a> {
        notes: &'a Notes,
    }
    impl<'a> Complete<'a> {
        /// No note has this id: a sheet with it has no file. A broken note with it says neither.
        pub(super) fn absent(&self, id: Uuid) -> Result<bool, Unreadable> {
            match self.notes.broken.by_id.get(&id) {
                Some(path) => Err(Unreadable::File(path.clone())),
                None => Ok(self.notes.here(id).is_none()),
            }
        }
        /// Every note that requires this id, when every note's references were read and no
        /// broken note requires it.
        pub(super) fn users(&self, id: Uuid) -> Result<Vec<&'a Entry>, Unreadable> {
            match (&self.notes.references, self.notes.broken.users.get(&id)) {
                (Some(error), _) => Err(Unreadable::References(error.clone())),
                (None, Some(path)) => Err(Unreadable::File(path.clone())),
                (None, None) => Ok(self.notes.users_seen(id)),
            }
        }
        /// Nothing requires this id.
        pub(super) fn unused(&self, id: Uuid) -> Result<bool, Unreadable> {
            self.users(id).map(|users| users.is_empty())
        }
    }
    /// A note of the campaign package that recovery and removal may touch: a relative path of
    /// normal parts inside the campaign package, of a Markdown note, with no link on the way to it
    /// (the campaign package itself and every folder under it). The content reader does not follow
    /// a link, and recovery does not. Only `PackagePath::new` makes one, and every function that
    /// renames, removes or archives a note of the campaign package takes one.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) struct PackagePath {
        relative: String,
        absolute: PathBuf,
    }
    /// A path that is not a `PackagePath`.
    #[derive(Debug)]
    pub(super) struct Outside;
    impl Outside {
        pub(super) fn words(&self) -> String {
            OUTSIDE.to_owned()
        }
    }
    impl PackagePath {
        pub(super) fn new(campaign: &Path, relative: &str) -> Result<Self, Outside> {
            let path = Path::new(relative);
            let lexical = path.starts_with(FOLDER)
                && crate::content::is_note_file(path)
                && path
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)));
            let no_link = || {
                path.ancestors().skip(1).all(|folder| {
                    folder.as_os_str().is_empty()
                        || fs::symlink_metadata(campaign.join(folder))
                            .map_or(true, |meta| !meta.file_type().is_symlink())
                })
            };
            if lexical && no_link() {
                Ok(Self {
                    relative: relative.to_owned(),
                    absolute: campaign.join(relative),
                })
            } else {
                Err(Outside)
            }
        }
        pub(super) fn as_path(&self) -> &Path {
            &self.absolute
        }
        pub(super) fn relative(&self) -> &str {
            &self.relative
        }
    }
    pub(super) const OUTSIDE: &str = "It is outside the campaign package.";
}
#[cfg(feature = "test-support")]
pub(super) use proof::saving_to;
use proof::{Away, KeyScope, Live, Notes, PackagePath, Unreadable};
pub(super) use proof::{Saving, saving};

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    #[test]
    fn fmt_f1_import_routes_stay_in_the_end_fence_when_refreshed() {
        let root = tempfile::tempdir().unwrap();
        let mut manifest = super::Manifest::read(&saving(), root.path()).unwrap();
        let owner = uuid::Uuid::new_v4();
        let text = manifest.text(owner).unwrap();
        assert!(text.contains("splat_schema: 2"));
        assert!(text.contains("<!-- splat:yaml path=splat_import_routes -->"));
        let path = root.path().join(super::MANIFEST);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{text}\n%% Keep %%\n")).unwrap();
        manifest = super::Manifest::read(&saving(), root.path()).unwrap();
        manifest.routes.insert(
            "test".into(),
            super::Route {
                name: "Test".into(),
                kind: "rule".into(),
                id: uuid::Uuid::new_v4(),
                place: super::Place::Campaign {
                    path: "Campaign Package/Rules/Test.md".into(),
                },
                sources: vec![],
            },
        );
        let after = manifest.text(owner).unwrap();
        assert_eq!(
            after
                .matches("<!-- splat:yaml path=splat_import_routes -->")
                .count(),
            1
        );
        assert!(after.ends_with("%% Keep %%\n"));
        assert!(
            !after
                .split("\n---\n")
                .next()
                .unwrap()
                .contains("splat_import_routes:")
        );
        std::fs::write(&path, &after).unwrap();
        assert_eq!(
            super::Manifest::read(&saving(), root.path())
                .unwrap()
                .routes,
            manifest.routes
        );
        let pending = after.replacen(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_import_moves: {rod: {owed: []}}",
            1,
        );
        std::fs::write(&path, &pending).unwrap();
        let error = Manifest::read(&saving(), root.path()).err().unwrap();
        assert!(
            error.contains(MANIFEST) && error.contains("unfinished moves"),
            "{error}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), pending);
    }

    use super::super::tests::sample;
    use super::*;

    const WORDS: &str = "A slim wand of dark wood that hums when held.";
    const CAMPAIGN: Uuid = Uuid::from_u128(1);
    const PACKAGE: Uuid = Uuid::from_u128(2);
    const WAND: Uuid = Uuid::from_u128(3);
    const IDENTITY: &str = "item:1:8";
    const LISTED: &str = "splat_dndbeyond_ids:\n- item:1:8\n";

    #[track_caller]
    fn save_sheet(campaign: &Path, destinations: &Destinations, record: &EntitySnapshot) {
        record
            .save_campaign_copy_to(campaign, destinations)
            .unwrap();
    }

    #[track_caller]
    fn read_manifest(campaign: &Path) -> Manifest {
        Manifest::read(&saving(), campaign).unwrap()
    }

    #[track_caller]
    fn review(
        campaign: &Path,
        destinations: &Destinations,
        records: &[EntitySnapshot],
    ) -> Vec<Proposal> {
        check(campaign, destinations, records).unwrap()
    }

    #[track_caller]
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
    #[track_caller]
    fn campaign_with_listed_rod() -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let campaign = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let folder = package(shared.path());
        (campaign, shared, folder)
    }
    fn enabled(folder: &Path) -> Destinations {
        Destinations::new(
            CAMPAIGN,
            vec![EnabledPackage {
                id: PACKAGE,
                name: "Test".into(),
                path: folder.to_owned(),
                only: None,
            }],
        )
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
    /// The outcomes of an Apply, after checking it gave one line per reviewed proposal, in order.
    /// `Slots` fixes how many lines there are, not which proposal each line pairs with.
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
    /// A note's path inside the campaign.
    fn relative(campaign: &Path, note: &Path) -> String {
        note.strip_prefix(campaign)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
    fn to_rod() -> Move {
        Move::ToPackage("Rod (Test)".into())
    }

    #[test]
    fn a_new_definition_goes_to_the_note_that_lists_its_id_whatever_its_name_or_words() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let record = with_words();

        save_sheet(campaign.path(), &enabled(&folder), &record);
        assert!(sheet_uses(&record, campaign.path(), WAND));
        assert!(campaign_notes(campaign.path(), "item").is_empty());
        let text = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let entry = Entry::parse("Rod.md", &text).unwrap();
        super::super::tests::assert_unconverted(&entry);
        // It fills in what the note lacks, and keeps what the note says.
        assert!(entry.fields["splat_item"].get("equipment").is_some());
        assert_eq!(
            entry.fields["splat_item"]["category"].as_str(),
            Some("gear")
        );
        assert!(entry.body.contains("Other words entirely"));

        // The next refresh fills in a newly supplied fact on a note that already has coverage.
        let mut record = record;
        for item in &mut record.inventory {
            item.definition["weight"] = json!(2.0);
        }
        save_sheet(campaign.path(), &enabled(&folder), &record);
        let text = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let refreshed = Entry::parse("Rod.md", &text).unwrap();
        assert_eq!(
            refreshed.fields["splat_item"]["mass"]["value"].as_f64(),
            Some(2.0)
        );
        super::super::tests::assert_unconverted(&refreshed);
        assert!(refreshed.body.contains("Other words entirely"));
        assert!(review(campaign.path(), &enabled(&folder), &[record]).is_empty());
    }

    #[test]
    fn matching_words_alone_only_suggest_a_move_and_applying_it_writes_the_id() {
        let (campaign, shared) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = package_with(shared.path(), "", WORDS);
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
        // The owner can change after the package was indexed, even when its note did not.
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
        fs::write(&manifest, owner).unwrap();
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert_eq!(outcomes(&applied, &keys), [Outcome::Moved]);
        assert!(old.exists());
        assert!(sheet_uses(&records[0], campaign.path(), WAND));
        let text = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let entry = Entry::parse("Rod.md", &text).unwrap();
        assert_eq!(listed_ids(&entry), [IDENTITY]);
    }

    #[test]
    fn a_definition_no_package_lists_goes_to_the_campaign_package_for_every_character() {
        let campaign = tempfile::tempdir().unwrap();
        let record = with_words();
        let mut other = record.clone();
        other.source.character_id = "999".into();
        other.definition.splat_id = Uuid::from_u128(9);
        let path_of = |record: &EntitySnapshot| {
            route(
                read_manifest(campaign.path()),
                campaign.path(),
                &none(),
                record.content_notes().unwrap(),
            )
            .unwrap()
            .notes
            .remove(0)
            .0
        };
        assert_eq!(path_of(&record), path_of(&other));
        assert!(path_of(&record).starts_with(campaign.path().join(FOLDER)));
        // The harness never needs the path returned by a save. Compare the
        // entire tree, including the path record and the owner's manifest.
        #[cfg(feature = "test-support")]
        for owner in [Uuid::from_u128(101), Uuid::from_u128(102)] {
            let normal = tempfile::tempdir().unwrap();
            let fixture = tempfile::tempdir().unwrap();
            let destinations = Destinations::new(owner, Vec::new());
            let path = record
                .save_campaign_copy_to(normal.path(), &destinations)
                .unwrap();
            assert!(path.is_file());
            record
                .seed_campaign_copy(fixture.path(), &destinations)
                .unwrap();
            assert_eq!(tree(normal.path()), tree(fixture.path()));
        }
        // The shared key does not hang on the order of the note's fields.
        let note = record.content_notes().unwrap().remove(0);
        let entry = Entry::parse(&note.relative_path, &note.markdown).unwrap();
        let mut turned = entry.clone();
        let mut fields: Vec<_> = entry.fields.iter().collect();
        fields.reverse();
        turned.fields = fields
            .into_iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<serde_yaml_ng::Mapping>()
            .into();
        assert_eq!(
            source_key(&turned, &[]).unwrap(),
            source_key(&entry, &[]).unwrap()
        );
    }

    #[test]
    fn an_existing_note_waits_for_review_then_moves_when_applied() {
        let (campaign, shared, folder) = campaign_with_listed_rod();
        let before = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let record = with_words();
        save_sheet(campaign.path(), &none(), &record);
        let destinations = enabled(&folder);
        save_sheet(campaign.path(), &destinations, &record);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        assert_eq!(
            fs::read_to_string(folder.join("Items/Rod.md")).unwrap(),
            before
        );
        let records = [record];
        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].change, to_rod());
        assert_eq!(proposals[0].blocked, None);
        assert!(note.exists());

        // After the review the same key comes to mean another note, another package or
        // another file. The reviewed choice is stale, and Apply writes nothing.
        let rod = folder.join("Items/Rod.md");
        let manifest = folder.join("Package.md");
        let (rod_text, manifest_text) = (
            fs::read_to_string(&rod).unwrap(),
            fs::read_to_string(&manifest).unwrap(),
        );
        type Change<'a> = (&'a str, Box<dyn Fn() + 'a>, Uuid);
        let changes: [Change; 4] = [
            (
                "another note",
                Box::new(|| {
                    fs::write(&rod, rod_text.replace(LISTED, "")).unwrap();
                    fs::write(
                        folder.join("Items/Copy.md"),
                        package_note(LISTED, "Other words.")
                            .replace(&WAND.to_string(), &Uuid::from_u128(4).to_string())
                            .replace("test:items/wand", "test:items/copy"),
                    )
                    .unwrap();
                }),
                PACKAGE,
            ),
            (
                "another package",
                Box::new(|| {
                    fs::write(
                        &manifest,
                        manifest_text
                            .replace(&PACKAGE.to_string(), &Uuid::from_u128(12).to_string()),
                    )
                    .unwrap();
                }),
                Uuid::from_u128(12),
            ),
            (
                "a second file with the same id",
                Box::new(|| {
                    fs::write(&rod, rod_text.replace(LISTED, "")).unwrap();
                    fs::write(folder.join("Items/Copy.md"), &rod_text).unwrap();
                }),
                PACKAGE,
            ),
            (
                "another file",
                Box::new(|| {
                    fs::remove_file(&rod).unwrap();
                    fs::write(folder.join("Items/Rod again.md"), &rod_text).unwrap();
                }),
                PACKAGE,
            ),
        ];
        for (change, make, package) in &changes {
            make();
            let now = Destinations::new(
                CAMPAIGN,
                vec![EnabledPackage {
                    id: *package,
                    name: "Test".into(),
                    path: folder.clone(),
                    only: None,
                }],
            );
            let fresh = review(campaign.path(), &now, &records);
            assert_eq!(fresh.len(), 1, "{change}: {fresh:?}");
            if *change == "a second file with the same id" {
                // R7: a target id that two files of its package hold blocks the move.
                assert_eq!(
                    fresh[0].blocked.as_deref(),
                    Some(
                        "2 notes in Test have this identity: Items/Copy.md, Items/Rod.md. Keep one."
                    )
                );
            }
            assert_eq!(fresh[0].key, proposals[0].key, "{change}");
            let (campaign_files, package_files) = (tree(campaign.path()), tree(shared.path()));
            let applied = apply(campaign.path(), &now, &records, &proposals);
            assert_eq!(applied.lines()[0].outcome, Outcome::Stale, "{change}");
            assert_eq!(
                tree(campaign.path()),
                campaign_files,
                "{change}: nothing written"
            );
            assert_eq!(
                tree(shared.path()),
                package_files,
                "{change}: nothing written"
            );
            let _ = fs::remove_file(folder.join("Items/Copy.md"));
            let _ = fs::remove_file(folder.join("Items/Rod again.md"));
            fs::write(&rod, &rod_text).unwrap();
            fs::write(&manifest, &manifest_text).unwrap();
        }
        assert_eq!(review(campaign.path(), &destinations, &records), proposals);

        let keys = proposals.clone();
        assert_eq!(
            apply(campaign.path(), &destinations, &records, &keys).done(),
            1
        );
        assert!(note.exists());
        remove_unused(campaign.path(), &destinations, &records);
        assert!(!note.exists());
        assert!(note.with_extension("md.splat-archive").exists());
        assert!(sheet_uses(&records[0], campaign.path(), WAND));
        assert!(
            fs::read_to_string(folder.join("Items/Rod.md"))
                .unwrap()
                .contains("equipment:")
        );
        assert!(review(campaign.path(), &destinations, &records).is_empty());
    }

    fn second_package(root: &Path, id: u128, listed: &str) -> (Uuid, PathBuf) {
        let folder = root.join(format!("package-{id}"));
        let package = Uuid::from_u128(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("Package.md"),
            crate::content::formats::fixture("Fixture.md", &format!("splat_id: {package}\nsplat_kind: package\nsplat_name: Other\nsplat_namespace: other{id}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        fs::write(
            folder.join("Staff.md"),
            package_note(listed, "Words of another book, about a staff.")
                .replace(&WAND.to_string(), &Uuid::from_u128(id + 1).to_string())
                .replace("test:items/wand", &format!("other{id}:items/staff")),
        )
        .unwrap();
        (package, folder)
    }

    #[test]
    fn returning_to_the_campaign_cannot_send_a_definition_to_another_package() {
        let (campaign, shared, folder) = campaign_with_listed_rod();
        let (other, other_folder) = second_package(shared.path(), 20, LISTED);
        let records = [with_words()];
        save_sheet(campaign.path(), &enabled(&folder), &records[0]);
        let only_other = || {
            Destinations::new(
                CAMPAIGN,
                vec![EnabledPackage {
                    id: other,
                    name: "Other".into(),
                    path: other_folder.clone(),
                    only: None,
                }],
            )
        };
        let proposals = review(campaign.path(), &only_other(), &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].change, Move::ToCampaign);
        save_sheet(campaign.path(), &only_other(), &records[0]);
        assert!(
            sheet_uses(&records[0], campaign.path(), WAND),
            "a save keeps the old route until the change is applied"
        );
        assert!(campaign_notes(campaign.path(), "item").is_empty());
        let applied = apply(campaign.path(), &only_other(), &records, &proposals);
        assert_eq!(outcomes(&applied, &proposals), [Outcome::Moved]);
        assert!(!sheet_uses(
            &records[0],
            campaign.path(),
            Uuid::from_u128(21)
        ));
        assert!(!sheet_uses(&records[0], campaign.path(), WAND));
        let notes = campaign_notes(campaign.path(), "item");
        assert_eq!(notes.len(), 1);
        let note = &notes[0];
        assert!(review(campaign.path(), &none(), &records).is_empty());
        assert_eq!(
            review(campaign.path(), &enabled(&folder), &records)[0].change,
            to_rod(),
            "the original package can take the definition again"
        );

        // The other package is still only a choice. Moving leaves the old note alone.
        let proposals = review(campaign.path(), &only_other(), &records);
        assert_eq!(proposals.len(), 1);
        assert!(matches!(&proposals[0].change, Move::ToPackage(name) if name.contains("Other")));
        let applied = apply(campaign.path(), &only_other(), &records, &proposals);
        assert_eq!(outcomes(&applied, &proposals), [Outcome::Moved]);
        assert!(sheet_uses(
            &records[0],
            campaign.path(),
            Uuid::from_u128(21)
        ));
        assert!(note.exists());
        // The campaign ID stays the same on the next return. An outside rename
        // must not cause another file with that same ID to appear.
        let back = review(campaign.path(), &none(), &records);
        let back = back.iter().find(|p| p.change == Move::ToCampaign).unwrap();
        let renamed = note.with_file_name("Renamed.md");
        fs::rename(note, &renamed).unwrap();
        let rows = review(campaign.path(), &none(), &records);
        let blocked = rows.iter().find(|p| p.change == Move::ToCampaign).unwrap();
        assert!(
            blocked
                .blocked
                .as_deref()
                .is_some_and(|why| why.contains("Renamed.md")),
            "{blocked:?}"
        );
        let before = tree(campaign.path());
        let result = apply(
            campaign.path(),
            &none(),
            &records,
            std::slice::from_ref(back),
        );
        assert_eq!(result.lines()[0].outcome, Outcome::Stale);
        assert_eq!(tree(campaign.path()), before);
        fs::rename(&renamed, note).unwrap();
        remove_unused(campaign.path(), &only_other(), &records);
        assert!(!note.exists());
        assert!(note.with_extension("md.splat-archive").exists());
        assert!(review(campaign.path(), &only_other(), &records).is_empty());

        // R14: the cache given to Apply has dropped the item, but the sheet's file still uses
        // the package note. That sheet owes a save too, and its save drops the reference.
        let campaign = tempfile::tempdir().unwrap();
        let record = with_words();
        save_sheet(campaign.path(), &enabled(&folder), &record);
        let mut dropped = record.clone();
        dropped.inventory.clear();
        let records = [dropped];
        let proposals = review(campaign.path(), &none(), &records);
        assert_eq!(proposals[0].change, Move::ToCampaign);
        assert!(sheet_requires(&records[0], campaign.path(), WAND));
        let applied = apply(campaign.path(), &none(), &records, &proposals);
        assert_eq!(applied.done(), 1);
        assert!(
            !sheet_requires(&records[0], campaign.path(), WAND),
            "its save dropped the reference"
        );
        let unused = review(campaign.path(), &none(), &records);
        assert_eq!(unused.len(), 1);
        assert_eq!(unused[0].change, Move::Forget);
        assert_eq!(read_manifest(campaign.path()).routes[IDENTITY].id, WAND);

        // R18: an intact note of another id stands at the move's future local path. The dry
        // run refuses the move, and Apply writes nothing.
        let campaign = tempfile::tempdir().unwrap();
        let records = [with_words()];
        save_sheet(campaign.path(), &enabled(&folder), &records[0]);
        let proposals = review(campaign.path(), &none(), &records);
        let future = campaign.path().join(note_path_for(
            "item",
            "Wand",
            campaign_entry_id(CAMPAIGN, IDENTITY),
        ));
        fs::create_dir_all(future.parent().unwrap()).unwrap();
        fs::write(
            &future,
            super::super::campaign::stamped(
                &package_note("", "Words of a different wand.")
                    .replace(&WAND.to_string(), &Uuid::from_u128(78).to_string()),
                super::super::campaign::PERSONAL_NOTES,
            ),
        )
        .unwrap();
        let (before, shared_before) = (tree(campaign.path()), tree(shared.path()));
        let applied = apply(campaign.path(), &none(), &records, &proposals);
        assert!(
            matches!(&outcomes(&applied, &proposals)[0], Outcome::NotDone { reason, added: None, .. } if reason.starts_with("Example: ")),
            "{applied:?}"
        );
        assert_eq!(tree(campaign.path()), before, "nothing written");
        assert_eq!(tree(shared.path()), shared_before, "nothing written");
    }

    /// Whether the sheet's file requires this id, by its parsed references.
    fn sheet_requires(record: &EntitySnapshot, campaign: &Path, id: Uuid) -> bool {
        let text = fs::read_to_string(record.campaign_path(campaign)).unwrap();
        let entry = Entry::parse("sheet.md", &text).unwrap();
        crate::content::required_references(&entry)
            .or_stop()
            .unwrap()
            .contains(&Reference::Id(id))
    }

    #[test]
    fn a_note_that_cannot_be_read_blocks_removal() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let record = with_words();
        save_sheet(campaign.path(), &none(), &record);
        let destinations = enabled(&folder);
        save_sheet(campaign.path(), &destinations, &record);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        let note_id = Entry::parse("note.md", &fs::read_to_string(&note).unwrap())
            .unwrap()
            .id;
        // A sheet that cannot be parsed, whose text still requires the note (its id in the
        // simple form, in capitals): the removal is blocked, and names the file.
        let sheet = record.campaign_path(campaign.path());
        fs::write(
            &sheet,
            format!(
                "---\nsplat_schema: [\nsplat_requires:\n- id: {}\n---\n",
                note_id.simple().to_string().to_uppercase()
            ),
        )
        .unwrap();
        let proposals = check(campaign.path(), &destinations, &[]).unwrap();
        // One row for the route, blocked: its key's shared move takes it in (F2: one fact,
        // one row), so the route has no removal row of its own.
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        assert_eq!(proposals[0].change, to_rod());
        assert_eq!(
            proposals[0].blocked.as_deref(),
            Some(unreadable_words("Characters/D&D Beyond/Example.md").as_str())
        );
        let applied = apply(campaign.path(), &destinations, &[], &proposals);
        assert_eq!(outcomes(&applied, &proposals), [Outcome::Stale]);
        assert!(note.exists());
        // A note that requires the definition by a link to its name, with no id, made
        // unreadable. While it cannot be read, no removal runs (it may use anything): each
        // names the note. After the note is repaired its link still opens the definition.
        let campaign = tempfile::tempdir().unwrap();
        let orb = (
            5,
            "Orb",
            "A glass orb that holds a slow swirl of grey smoke inside it.",
        );
        character(201, "Ash", &[(8, "Wand", WORDS), orb])
            .save_campaign_copy_to(campaign.path(), &none())
            .unwrap();
        let records = [character(201, "Ash", &[])];
        save_sheet(campaign.path(), &none(), &records[0]);
        let (entries, _) = crate::content::read_directory(campaign.path()).unwrap();
        let wand = entries
            .iter()
            .find(|entry| entry.kind == "item" && entry.name == "Wand")
            .unwrap()
            .clone();
        let custom = campaign.path().join("Custom.md");
        fs::write(
            &custom,
            "---\nsplat_schema: [\nsplat_requires:\n- \"[[Wand]]\"\n---\n",
        )
        .unwrap();
        let rows: Vec<_> = review(campaign.path(), &none(), &records)
            .into_iter()
            .filter(|p| p.change == Move::Forget)
            .collect();
        let by_name = |name: &str| rows.iter().find(|p| p.name == name).unwrap().clone();
        assert_eq!(
            by_name("Wand").blocked.as_deref(),
            Some(unreadable_words("Custom.md").as_str())
        );
        assert_eq!(
            by_name("Orb").blocked.as_deref(),
            Some(unreadable_words("Custom.md").as_str())
        );
        let reviewed = [by_name("Wand"), by_name("Orb")];
        let applied = apply(campaign.path(), &none(), &records, &reviewed);
        assert_eq!(
            outcomes(&applied, &reviewed),
            [Outcome::Stale, Outcome::Stale]
        );
        assert!(campaign.path().join(&wand.path).exists(), "Wand stays");
        fs::write(
            &custom,
            crate::content::formats::fixture(
                "Custom.md",
                &format!("splat_id: {}\nsplat_name: Custom rule\nsplat_kind: rule\nsplat_rule: {{}}\nsplat_requires:\n- \"[[Wand]]\"\n", Uuid::from_u128(90)),
                "",
            )
            .unwrap(),
        )
        .unwrap();
        let (entries, errors) = crate::content::read_directory(campaign.path()).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            crate::content::formats::Readable::new(&entries).resolve("[[Wand]]", |_| true),
            Ok(wand.id),
            "the repaired link still opens the definition"
        );
        // #973: a note that requires Wand by id, with a fault after its fields read, is known:
        // it still requires Wand, which has no removal row, and Orb's removal is free.
        let valid = crate::content::formats::fixture(
            "Custom.md",
            &format!(
                "splat_id: {}\nsplat_name: Custom rule\nsplat_kind: rule\nsplat_rule: {{}}\n",
                Uuid::from_u128(90)
            ),
            "",
        )
        .unwrap();
        let needs = format!("---\nsplat_stats: 3\nsplat_needs:\n  id: {}\n", wand.id);
        fs::write(&custom, valid.replacen("---\n", &needs, 1)).unwrap();
        let (_, errors) = crate::content::read_directory(campaign.path()).unwrap();
        assert_eq!(errors.len(), 1, "Custom.md fails its check: {errors:?}");
        let rows: Vec<_> = review(campaign.path(), &none(), &records)
            .into_iter()
            .filter(|p| p.change == Move::Forget)
            .collect();
        assert!(
            rows.iter().all(|p| p.name != "Wand"),
            "the broken note still requires Wand: {rows:?}"
        );
        assert_eq!(
            rows.iter()
                .find(|p| p.name == "Orb")
                .map(|p| p.blocked.as_deref()),
            Some(None),
            "nothing requires Orb: its removal is free: {rows:?}"
        );
        let mut forced = reviewed[0].clone();
        forced.blocked = None;
        let _ = apply(campaign.path(), &none(), &records, &[forced]);
        assert!(campaign.path().join(&wand.path).exists(), "Wand stays");
        // #1086: a note that parses and requires Wand by its key uses Wand, as by its id.
        // The DM gives Wand a key. With nothing requiring it, Wand has a removal row (its edit
        // only asks first).
        let wand_file = campaign.path().join(&wand.path);
        let wand_text = fs::read_to_string(&wand_file).unwrap();
        let wand_key = "ash:items/wand";
        fs::write(
            &wand_file,
            wand_text.replacen("splat_id:", &format!("splat_key: {wand_key}\nsplat_id:"), 1),
        )
        .unwrap();
        fs::write(&custom, &valid).unwrap();
        let forget = || -> Vec<Proposal> {
            check(campaign.path(), &none(), &records)
                .unwrap()
                .into_iter()
                .filter(|p| p.change == Move::Forget)
                .collect()
        };
        let rows = forget();
        assert!(rows.iter().any(|p| p.name == "Wand"), "{rows:?}");
        let by_key = valid.replacen("---\n", &format!("---\nsplat_requires:\n- {wand_key}\n"), 1);
        fs::write(&custom, by_key).unwrap();
        let rows = forget();
        assert!(
            rows.iter().all(|p| p.name != "Wand"),
            "a key requirement uses Wand: {rows:?}"
        );
        assert_eq!(
            rows.iter()
                .find(|p| p.name == "Orb")
                .map(|p| p.blocked.as_deref()),
            Some(None),
            "{rows:?}"
        );
        // A key may name a note of an enabled package: a shared route that a campaign note
        // requires by its key is used, as by its id. Two notes with the key name both files and
        // stop the check; so does a key that no note has, by the note that requires it.
        let held = tempfile::tempdir().unwrap();
        let destinations = enabled(&folder);
        let mut dropped = with_words();
        dropped
            .save_campaign_copy_to(held.path(), &destinations)
            .unwrap();
        dropped.inventory.clear();
        dropped
            .save_campaign_copy_to(held.path(), &destinations)
            .unwrap();
        let dropped = [dropped];
        let shared_rows = || {
            check(held.path(), &destinations, &dropped).map(|rows| {
                rows.into_iter()
                    .filter_map(|p| match p.op {
                        Op::Forget {
                            route: Some(held), ..
                        } => Some((p.name, held.package)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            shared_rows(),
            Ok(vec![("Wand".to_owned(), Some(PACKAGE))]),
            "nothing uses the shared route"
        );
        let needs = |key: &str| {
            let text = valid.replacen("---\n", &format!("---\nsplat_requires:\n- {key}\n"), 1);
            fs::write(held.path().join("Custom.md"), text).unwrap();
        };
        needs("test:items/wand");
        assert_eq!(
            shared_rows(),
            Ok(vec![]),
            "a key requirement uses the shared note"
        );
        let copy = crate::content::formats::fixture(
            "Copy.md",
            &format!(
                "splat_id: {}\nsplat_name: Copy rule\nsplat_kind: rule\nsplat_rule: {{}}\nsplat_key: test:items/wand\n",
                Uuid::from_u128(91)
            ),
            "",
        )
        .unwrap();
        fs::write(held.path().join("Copy.md"), copy).unwrap();
        assert_eq!(
            shared_rows(),
            Err("Custom.md: the key test:items/wand names Copy.md and Items/Rod.md (Test), so Splat cannot tell which one it needs.".to_owned())
        );
        fs::remove_file(held.path().join("Copy.md")).unwrap();
        needs("test:items/gone");
        assert_eq!(
            shared_rows(),
            Err("Custom.md: no note of the campaign or of its packages has the key test:items/gone, so Splat cannot tell what it needs.".to_owned())
        );
        // #1085: a note that parses with a `splat_requires` Splat cannot read may require
        // anything: the check stops, as for any reference it cannot read, and names the file.
        // One text reads as a list of one.
        fs::write(
            &custom,
            valid.replacen("---\n", "---\nsplat_requires: [5]\n", 1),
        )
        .unwrap();
        let stopped = check(campaign.path(), &none(), &records).unwrap_err();
        assert!(stopped.starts_with("Custom.md: "), "{stopped}");
        let one = valid.replacen("---\n", &format!("---\nsplat_requires: {wand_key}\n"), 1);
        fs::write(&custom, one).unwrap();
        assert!(forget().iter().all(|p| p.name != "Wand"), "a list of one");
        fs::write(&custom, &valid).unwrap();
        fs::write(&wand_file, &wand_text).unwrap();
        // A broken note whose reading dropped an item (the number in its list), or that
        // requires Wand by key or by link, is not known: every removal waits for its file,
        // and Apply leaves Wand.
        for spelling in [
            format!("splat_requires:\n- {}\n- 5\n", wand.id),
            "splat_needs:\n  key: test:items/wand\n".to_owned(),
            "splat_requires:\n- \"[[Wand]]\"\n".to_owned(),
        ] {
            let lines = format!("---\nsplat_stats: 3\n{spelling}");
            fs::write(&custom, valid.replacen("---\n", &lines, 1)).unwrap();
            let read = crate::content::read_folder(campaign.path()).unwrap();
            assert!(
                read.known("Custom.md").is_none(),
                "a note with a dropped value, a key or a link is not known: {spelling}"
            );
            let rows: Vec<_> = review(campaign.path(), &none(), &records)
                .into_iter()
                .filter(|p| p.change == Move::Forget)
                .collect();
            let wand_row = rows.iter().find(|p| p.name == "Wand").unwrap().clone();
            assert_eq!(
                wand_row.blocked.as_deref(),
                Some(unreadable_words("Custom.md").as_str()),
                "{spelling}"
            );
            let mut unblocked = wand_row.clone();
            unblocked.blocked = None;
            let applied = apply(campaign.path(), &none(), &records, &[wand_row, unblocked]);
            assert!(
                campaign.path().join(&wand.path).exists(),
                "Wand stays: {spelling} {applied:?}"
            );
        }

        // R3, at the clean-up itself: a note that parses but whose references cannot all be
        // read stops a removal, and so does a route that changed since the review. Nothing is
        // archived in either case.
        let campaign = tempfile::tempdir().unwrap();
        let mut record = with_words();
        save_sheet(campaign.path(), &none(), &record);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        record.inventory.clear();
        save_sheet(campaign.path(), &none(), &record);
        let reviewed: Vec<_> = review(campaign.path(), &none(), &[record])
            .into_iter()
            .filter(|p| p.kind == "item")
            .collect();
        assert!(matches!(
            reviewed[0].op,
            Op::Forget {
                route: Some(_),
                note: Some(_)
            }
        ));
        let custom = campaign.path().join("Custom.md");
        fs::write(
            &custom,
            crate::content::formats::fixture(
                "Custom.md",
                &format!("splat_id: {}\nsplat_name: Custom rule\nsplat_kind: rule\nsplat_rule: {{}}\nsplat_extra_ref:\n  id: not-a-uuid\n", Uuid::from_u128(88)),
                "",
            )
            .unwrap(),
        )
        .unwrap();
        let mut got = vec![None];
        remove(
            &saving(),
            campaign.path(),
            &none(),
            &reviewed,
            &[0],
            &mut got,
        );
        assert!(
            matches!(&got[0], Some(Outcome::NotDone { reason, archived: None, .. }) if reason.contains("Invalid reference UUID")),
            "{got:?}"
        );
        assert!(note.exists() && !note.with_extension("md.splat-archive").exists());
        fs::remove_file(&custom).unwrap();
        let mut manifest = read_manifest(campaign.path());
        let Op::Forget {
            route: Some(held), ..
        } = &reviewed[0].op
        else {
            unreachable!()
        };
        manifest.routes.get_mut(&held.key).unwrap().id = Uuid::from_u128(89);
        fs::write(
            campaign.path().join(MANIFEST),
            manifest.text(CAMPAIGN).unwrap(),
        )
        .unwrap();
        let mut got = vec![None];
        remove(
            &saving(),
            campaign.path(),
            &none(),
            &reviewed,
            &[0],
            &mut got,
        );
        assert_eq!(got, [Some(Outcome::not_done("Its route changed."))]);
        assert!(note.exists() && !note.with_extension("md.splat-archive").exists());

        // T2 (#968): the holder itself cannot be read. Its route is used, its own note is not
        // found, and the read is partial: one blocked row says it cannot be checked.
        let campaign = tempfile::tempdir().unwrap();
        let records = [with_words()];
        save_sheet(campaign.path(), &none(), &records[0]);
        let holder = campaign_notes(campaign.path(), "item").remove(0);
        let original = fs::read_to_string(&holder).unwrap();
        let holder_id = Entry::parse("note.md", &original).unwrap().id;
        // The note itself: its text still names its id.
        fs::write(
            &holder,
            format!("---\nsplat_schema: [\nsplat_id: {holder_id}\n---\n"),
        )
        .unwrap();
        let relative = relative(campaign.path(), &holder);
        // F2: where a package can take its key, the one shared move is blocked with the file,
        // and there is no row of its own (one fact, one row).
        let rows = review(campaign.path(), &enabled(&folder), &records);
        assert_eq!(
            rows.iter()
                .map(|p| (&p.change, p.blocked.as_deref()))
                .collect::<Vec<_>>(),
            [(&to_rod(), Some(unreadable_words(&relative).as_str()))]
        );
        // With no package for its key, its own row says it cannot be checked.
        let rows = review(campaign.path(), &none(), &records);
        let unknown: Vec<_> = rows.iter().filter(|p| p.change == Move::Unknown).collect();
        assert_eq!(unknown.len(), 1, "{rows:?}");
        assert_eq!(
            (
                unknown[0].name.as_str(),
                unknown[0].kind.as_str(),
                unknown[0].blocked.as_deref()
            ),
            ("Wand", "item", Some(unreadable_words(&relative).as_str()))
        );
        let applied = apply(
            campaign.path(),
            &none(),
            &records,
            std::slice::from_ref(unknown[0]),
        );
        assert_eq!(applied.lines()[0].outcome, Outcome::Stale);
        // #973: the holder fails a check after its fields read (its id is known), and a sync
        // tool left a readable copy of it at another path. The copy never stands for the
        // broken note at the route's path: both rows still wait for that file.
        fs::write(
            &holder,
            original.replacen("---\n", "---\nsplat_stats: 3\n", 1),
        )
        .unwrap();
        fs::write(holder.with_file_name("Wand copy.md"), &original).unwrap();
        let rows = review(campaign.path(), &enabled(&folder), &records);
        assert_eq!(
            rows.iter()
                .map(|p| (&p.change, p.blocked.as_deref()))
                .collect::<Vec<_>>(),
            [(&to_rod(), Some(unreadable_words(&relative).as_str()))]
        );
        let rows = review(campaign.path(), &none(), &records);
        assert_eq!(
            rows.iter()
                .filter(|p| p.name == "Wand")
                .map(|p| (&p.change, p.blocked.as_deref()))
                .collect::<Vec<_>>(),
            [(&Move::Unknown, Some(unreadable_words(&relative).as_str()))],
            "the copy never stands for the broken holder: {rows:?}"
        );
        // The broken file at the route's path has another id, and the sheet still uses the
        // route. Nothing may act on that file: the move names its path and waits.
        fs::remove_file(holder.with_file_name("Wand copy.md")).unwrap();
        assert!(original.contains(&holder_id.to_string()));
        fs::write(
            &holder,
            original
                .replace(&holder_id.to_string(), &Uuid::from_u128(77).to_string())
                .replacen("---\n", "---\nsplat_stats: 3\n", 1),
        )
        .unwrap();
        let read = crate::content::read_folder(campaign.path()).unwrap();
        assert!(read.known(&relative).is_some(), "{:?}", read.errors);
        let rows = review(campaign.path(), &enabled(&folder), &records);
        assert_eq!(
            rows.iter()
                .map(|p| (&p.change, p.blocked.as_deref()))
                .collect::<Vec<_>>(),
            [(&to_rod(), Some(unreadable_words(&relative).as_str()))],
            "a broken note of another id at the route's path blocks the move"
        );
    }

    #[test]
    fn a_note_the_campaign_no_longer_selects_takes_no_writes() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let path = folder.join("Items/Rod.md");
        let original = fs::read_to_string(&path).unwrap();
        let records = [with_words()];
        save_sheet(campaign.path(), &enabled(&folder), &records[0]);
        fs::write(&path, &original).unwrap();
        let limited = Destinations::new(
            CAMPAIGN,
            vec![EnabledPackage {
                id: PACKAGE,
                name: "Test".into(),
                path: folder.clone(),
                only: Some(Vec::new()),
            }],
        );
        save_sheet(campaign.path(), &limited, &records[0]);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(
            review(campaign.path(), &limited, &records)[0].change,
            Move::ToCampaign
        );
    }

    /// Every file under `root`, by path inside it, with its bytes.
    pub(super) fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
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

    /// A sheet that carries these items: (definition id, name, words).
    pub(super) fn character(id: u64, name: &str, items: &[(u64, &str, &str)]) -> EntitySnapshot {
        let abilities: Vec<_> = ["str", "dex", "con", "int", "wis", "cha"]
            .iter()
            .map(|name| json!({"name": name, "score": 14, "modifier": 2, "save": 4}))
            .collect();
        let skills: Vec<_> = [
            "Athletics", "Acrobatics", "Sleight of Hand", "Stealth", "Arcana", "History",
            "Investigation", "Nature", "Religion", "Animal Handling", "Insight", "Medicine",
            "Perception", "Survival", "Deception", "Intimidation", "Performance", "Persuasion",
        ]
            .iter()
            .map(|name| json!({"name": name, "modifier": 2, "isProficient": false, "isExpert": false, "isHalfProficient": false, "isAdvantage": false, "isDisadvantage": false}))
            .collect();
        let inventory: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(at, (item, name, _))| json!({"id": 100 + at, "quantity": 1, "equipped": false, "definition": {"id": item, "entityTypeId": 9, "name": name}}))
            .collect();
        let mut record = EntitySnapshot::from_beyond(
            json!({"id": id, "name": name, "campaign": {"id": 456}, "race": {"sizeId": 3, "creatureTypeId": 11}, "classes": [], "inventory": inventory}),
            json!({"characterId": id, "name": name, "campaign": {"id": 456}, "level": 1, "armorClass": 12, "proficiencyBonus": 2, "initiativeBonus": 1, "passivePerception": 10, "passiveInsight": 10, "passiveInvestigation": 10, "abilities": abilities, "skills": skills, "hitPointInfo": {"maximum": 8, "current": 8, "temp": 0}, "deathSaveInfo": {"successCount": 0, "failCount": 0}, "speeds": [{"name": "Walking", "distance": 30}], "race": {"name": "Goblin"}, "classes": [], "attacks": [], "castingInfo": {"saveDcs": []}, "inspiration": false}),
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
        // The local destination and route are published. The sheet write fails.
        use super::super::disk::faults;
        faults::arm(2);
        let stopped = apply(root, &none(), &records, &proposals);
        faults::disarm();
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

    /// One shared row for all the local notes of one D&D Beyond ID.
    #[test]
    fn two_holders_of_one_id_move_as_one() {
        {
            let (campaign, shared, folder) = campaign_with_listed_rod();
            let records = [
                with_words(),
                character(
                    301,
                    "Cedar",
                    &[(
                        8,
                        "Wand",
                        "Another wand of the same make, in other words entirely.",
                    )],
                ),
            ];
            for record in &records {
                save_sheet(campaign.path(), &none(), record);
            }
            let olds = campaign_notes(campaign.path(), "item");
            assert_eq!(olds.len(), 2, "two local variants of one ID");
            let hash_keys: Vec<String> = read_manifest(campaign.path())
                .routes
                .into_keys()
                .filter(|key| key != IDENTITY)
                .collect();
            assert_eq!(hash_keys.len(), 2);
            let proposals = review(campaign.path(), &enabled(&folder), &records);
            assert_eq!(proposals.len(), 1, "one row for the ID: {proposals:?}");
            assert_eq!(
                (
                    proposals[0].key.as_str(),
                    &proposals[0].change,
                    &proposals[0].blocked
                ),
                (IDENTITY, &to_rod(), &None)
            );
            {
                // R5: a note that cannot be read blocks the move, and names the file; the
                // planner refuses the whole plan on its own read.
                let broken = campaign.path().join("Broken.md");
                let Op::ToPackage { from, .. } = &proposals[0].op else {
                    unreachable!()
                };
                fs::write(
                    &broken,
                    format!(
                        "---\nsplat_schema: [\nsplat_requires:\n- id: {}\n---\n",
                        from[1].id
                    ),
                )
                .unwrap();
                let now = review(campaign.path(), &enabled(&folder), &records);
                assert_eq!(
                    now.iter()
                        .find(|p| p.key == IDENTITY)
                        .unwrap()
                        .blocked
                        .as_deref(),
                    Some(unreadable_words("Broken.md").as_str())
                );
                let manifest = read_manifest(campaign.path());
                assert!(matches!(
                    plan_moves(
                        &saving(),
                        campaign.path(),
                        &enabled(&folder),
                        &records,
                        &proposals,
                        &manifest,
                        vec![0],
                    ),
                    Err(error) if error == unreadable_words("Broken.md")
                ));
                let applied = apply(campaign.path(), &enabled(&folder), &records, &proposals);
                assert_eq!(outcomes(&applied, &proposals), [Outcome::Stale]);
                fs::remove_file(&broken).unwrap();
                // F2: the second holder's own note cannot be parsed (its id still in it). The
                // holders come from the manifest, so it is still in the one shared row, which
                // it blocks; Apply writes nothing.
                let Op::ToPackage {
                    notes: held_notes, ..
                } = &proposals[0].op
                else {
                    unreachable!()
                };
                let second = campaign.path().join(&held_notes[1].path);
                let second_text = fs::read_to_string(&second).unwrap();
                fs::write(
                    &second,
                    format!(
                        "---\nsplat_schema: [\nsplat_id: {}\n---\n",
                        held_notes[1].id
                    ),
                )
                .unwrap();
                let now = review(campaign.path(), &enabled(&folder), &records);
                assert_eq!(
                    now.iter()
                        .map(|p| (p.key.as_str(), p.blocked.as_deref()))
                        .collect::<Vec<_>>(),
                    [(
                        IDENTITY,
                        Some(unreadable_words(&held_notes[1].path).as_str())
                    )],
                    "one row, blocked by the second holder"
                );
                let (before, package_before) = (tree(campaign.path()), tree(shared.path()));
                for reviewed in [&proposals, &now] {
                    let applied = apply(campaign.path(), &enabled(&folder), &records, reviewed);
                    assert_eq!(outcomes(&applied, reviewed), [Outcome::Stale]);
                }
                assert_eq!(
                    tree(campaign.path()),
                    before,
                    "both sheets and the manifest"
                );
                assert_eq!(tree(shared.path()), package_before, "the target");
                fs::write(&second, second_text).unwrap();
            }
            let moved = apply(campaign.path(), &enabled(&folder), &records, &proposals);
            assert_eq!(outcomes(&moved, &proposals), [Outcome::Moved]);
            assert!(
                records
                    .iter()
                    .all(|r| sheet_requires(r, campaign.path(), WAND))
            );
            let remaining = review(campaign.path(), &enabled(&folder), &records);
            assert_eq!(remaining.len(), 2, "{remaining:?}");
            assert!(remaining.iter().all(|row| row.change == Move::Forget));
            let text = fs::read_to_string(&olds[0]).unwrap();
            fs::write(&olds[0], format!("{text}My note.\n")).unwrap();
            let removed = apply(campaign.path(), &enabled(&folder), &records, &remaining);
            assert_eq!(removed.done(), 1);
            assert!(olds[0].exists() && !olds[1].exists());
        }

        // G2: the whole group of holders comes first. A third holder of the ID that nothing
        // uses, readable, is in the one shared row and has no removal row of its own.
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let elm_wand = (
            8,
            "Wand",
            "A third wand of that make, worded in yet another way.",
        );
        let records = [
            with_words(),
            character(
                301,
                "Cedar",
                &[(
                    8,
                    "Wand",
                    "Another wand of the same make, in other words entirely.",
                )],
            ),
            character(302, "Elm", &[elm_wand]),
        ];
        for record in &records {
            save_sheet(campaign.path(), &none(), record);
        }
        let records = [
            records[0].clone(),
            records[1].clone(),
            character(302, "Elm", &[]),
        ];
        records[2]
            .save_campaign_copy_to(campaign.path(), &none())
            .unwrap();
        assert_eq!(campaign_notes(campaign.path(), "item").len(), 3);
        let rows = review(campaign.path(), &enabled(&folder), &records);
        assert_eq!(
            rows.len(),
            1,
            "one row, no removal of the unused holder: {rows:?}"
        );
        assert!(
            matches!(&rows[0].op, Op::ToPackage { from, .. } if from.len() == 3),
            "{rows:?}"
        );
        // Two package notes list the key while a note cannot be read: the one row names the
        // unreadable file first, before "more than one note fits".
        fs::write(
            folder.join("Items/Copy.md"),
            package_note(LISTED, "Other words.")
                .replace(&WAND.to_string(), &Uuid::from_u128(4).to_string())
                .replace("test:items/wand", "test:items/copy"),
        )
        .unwrap();
        fs::write(
            campaign.path().join("Broken.md"),
            "---\nsplat_schema: [\n---\n",
        )
        .unwrap();
        let rows = review(campaign.path(), &enabled(&folder), &records);
        assert_eq!(
            rows.iter()
                .map(|p| (p.key.as_str(), p.blocked.as_deref()))
                .collect::<Vec<_>>(),
            [(IDENTITY, Some(unreadable_words("Broken.md").as_str()))]
        );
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
        // R8: both moves go to one note, and the commit fails. Only the move whose own change
        // was written says that the note took its data.
        let rod = folder.join("Items/Rod.md");
        let rod_before = fs::read_to_string(&rod).unwrap();
        super::super::disk::faults::arm(1);
        let applied = apply(campaign.path(), &enabled(&folder), &records, &proposals);
        super::super::disk::faults::disarm();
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
        let dest = enabled(&folder);
        let rows = review(campaign.path(), &dest, &records);
        let root = campaign.path();
        assert_eq!(apply(root, &dest, &records, &rows[..1]).done(), 1);
        assert!(sheet_requires(&records[0], root, WAND));
        remove_unused(root, &dest, &records);
        // The sheet already uses Rod for Wand. Staff's route commits but the sheet fails.
        let staff = review(root, &dest, &records);
        assert_eq!(staff.len(), 1, "{staff:?}");
        assert_eq!(staff[0].key, "item:1:9");
        let old_staff = campaign_notes(root, "item").remove(0);
        super::super::disk::faults::arm(1);
        let stopped = apply(root, &dest, &records, &staff);
        super::super::disk::faults::disarm();
        assert!(
            matches!(stopped.lines()[0].outcome, Outcome::NotDone { .. }),
            "{stopped:?}"
        );
        assert_eq!(read_manifest(root).routes["item:1:9"].id, WAND);
        let update = review(root, &dest, &records);
        assert_eq!(update.len(), 1, "{update:?}");
        assert_eq!(update[0].change, Move::UpdateSheet);
        assert_eq!(apply(root, &dest, &records, &update).done(), 1);
        remove_unused(root, &dest, &records);
        assert!(!old_staff.exists());
        assert!(review(root, &dest, &records).is_empty());
        let back: Vec<_> = review(campaign.path(), &none(), &records)
            .into_iter()
            .filter(|p| p.change == Move::ToCampaign)
            .collect();
        assert_eq!(back.len(), 2);
        assert_eq!(apply(campaign.path(), &none(), &records, &back).done(), 2);
        assert_eq!(read_manifest(campaign.path()).routes.len(), 2);
    }

    #[test]
    fn removal_stays_inside_the_campaign_package() {
        // A removal's note is the one at its route's path, which is inside the campaign
        // package. A copy moved outside it is not the route's note: the removal takes the
        // route only, and leaves that file where it is.
        let campaign = tempfile::tempdir().unwrap();
        let mut record = with_words();
        save_sheet(campaign.path(), &none(), &record);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        record.inventory.clear();
        save_sheet(campaign.path(), &none(), &record);
        let elsewhere = campaign.path().join("Elsewhere/Wand.md");
        fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        fs::rename(&note, &elsewhere).unwrap();
        let records = [record];
        let rows: Vec<_> = review(campaign.path(), &none(), &records)
            .into_iter()
            .filter(|p| p.kind == "item")
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(
            matches!(
                &rows[0].op,
                Op::Forget {
                    route: Some(_),
                    note: None
                }
            ),
            "{rows:?}"
        );
        assert_eq!(rows[0].blocked, None);
        let applied = apply(campaign.path(), &none(), &records, &rows);
        assert_eq!(
            outcomes(&applied, &rows),
            [Outcome::Removed { archived: None }]
        );
        assert!(elsewhere.exists(), "the file outside stays");
    }
    /// A: one id has one file. After a move back to the campaign package the route is under
    /// the D&D Beyond ID, so two sheets that name the item differently share it: both write
    /// the note at the route's path. A rename on D&D Beyond keeps the path too.
    #[test]
    fn one_id_has_one_file_whatever_a_sheet_names_it() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let ash = with_words();
        save_sheet(campaign.path(), &enabled(&folder), &ash);
        let proposals = check(campaign.path(), &none(), std::slice::from_ref(&ash)).unwrap();
        assert_eq!(proposals[0].change, Move::ToCampaign);
        let applied = apply(
            campaign.path(),
            &none(),
            std::slice::from_ref(&ash),
            &proposals,
        );
        assert_eq!(applied.done(), 1);
        let route = read_manifest(campaign.path()).routes[IDENTITY].clone();
        let path = route.path().unwrap().to_owned();
        let made = fs::read(campaign.path().join(&path)).unwrap();
        let cedar = character(301, "Cedar", &[(8, "Old Wand", WORDS)]);
        cedar
            .save_campaign_copy_to(campaign.path(), &none())
            .unwrap();
        let files = campaign_notes(campaign.path(), "item");
        assert_eq!(files, [campaign.path().join(&path)], "one file for one id");
        assert!(sheet_requires(&ash, campaign.path(), route.id));
        assert!(sheet_requires(&cedar, campaign.path(), route.id));
        // #977 R5: the Undo would remove the note the Apply made, and Cedar, saved since, needs
        // it. (Cedar's save wrote the note too: here it holds the Apply's bytes again, so only
        // the need stops the Undo.) The Undo refuses by Cedar's name, and nothing changes.
        let written = fs::read(campaign.path().join(&path)).unwrap();
        fs::write(campaign.path().join(&path), &made).unwrap();
        let before_undo = tree(campaign.path());
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Needed { note, user } if note == &campaign.path().join(&path) && user == "Cedar"),
            "the Undo refuses by the name of the note that needs it: {undone:?}"
        );
        assert_eq!(tree(campaign.path()), before_undo, "nothing changed");
        fs::write(campaign.path().join(&path), &written).unwrap();
        // Renamed on D&D Beyond: the note takes the new name, and keeps its path and its id.
        let mut renamed = ash.clone();
        for item in &mut renamed.inventory {
            item.name = "Wand of Ash".into();
        }
        renamed
            .save_campaign_copy_to(campaign.path(), &none())
            .unwrap();
        assert_eq!(
            campaign_notes(campaign.path(), "item"),
            files,
            "the path stays"
        );
        let text = fs::read_to_string(&files[0]).unwrap();
        let note = Entry::parse("Wand.md", super::super::campaign::parts(&text).generated).unwrap();
        assert_eq!((note.name.as_str(), note.id), ("Wand of Ash", route.id));
        assert!(text.contains("# Wand of Ash"), "{text}");
    }

    #[test]
    fn a_failed_apply_can_run_again() {
        let campaign = tempfile::tempdir().unwrap();
        let destinations = none();
        let first = with_words();
        first
            .save_campaign_copy_to(campaign.path(), &destinations)
            .unwrap();
        let note = campaign_notes(campaign.path(), "item").remove(0);
        // The character no longer carries the item, so the note has no use.
        let mut record = first.clone();
        record.inventory.clear();
        save_sheet(campaign.path(), &destinations, &record);
        let records = [record];
        let sheet = records[0].campaign_path(campaign.path());
        let saved = fs::read_to_string(&sheet).unwrap();
        let proposals = review(campaign.path(), &destinations, &records);
        let keys: Vec<_> = proposals
            .iter()
            .filter(|p| p.change == Move::Forget && p.kind == "item")
            .cloned()
            .collect();
        assert_eq!(keys.len(), 1);

        // A removal saves no sheet, so an edited sheet does not stop it.
        fs::write(&sheet, saved.replace("# Example", "# Edited")).unwrap();
        let (start, words) = (tree(campaign.path()), fs::read(&note).unwrap());
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert!(
            matches!(&applied.lines()[0].outcome, Outcome::Removed { archived: Some(archive) } if archive.exists()),
            "{applied:?}"
        );
        assert!(!note.exists());
        let archive = note.with_extension("md.splat-archive");
        assert!(archive.exists());
        // #977 R2: the campaign folder moved away. The Undo makes no folder: it refuses by the
        // first path whose folder is gone, and the old folder stays absent.
        let moved = campaign.path().with_extension("moved");
        fs::rename(campaign.path(), &moved).unwrap();
        let undone = applied.undo();
        assert!(
            matches!(&undone, Undone::Changed { path, .. } if path == &note),
            "the Undo refuses by the path whose folder is gone: {undone:?}"
        );
        assert!(!campaign.path().exists(), "the Undo made no folder");
        fs::rename(&moved, campaign.path()).unwrap();
        // #977: its Undo. A file that a sync put at the note's path since refuses it, by that
        // path, and nothing changes.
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
        // With the path free again, the Undo puts the note back. The archive changed since
        // (the DM wrote in it), so it stays, and the Undo says so.
        fs::remove_file(&note).unwrap();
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
        fs::write(&sheet, &saved).unwrap();
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert!(matches!(
            &applied.lines()[0].outcome,
            Outcome::Removed { .. }
        ));

        // A move whose sheet fails its dry run (here: an edited sheet) is refused, and Apply
        // writes nothing at all. With the edit gone, the same move runs.
        let (campaign, shared, folder) = campaign_with_listed_rod();
        let records = [with_words()];
        save_sheet(campaign.path(), &enabled(&folder), &records[0]);
        let proposals = review(campaign.path(), &none(), &records);
        assert_eq!(proposals[0].change, Move::ToCampaign);
        let sheet = records[0].campaign_path(campaign.path());
        let saved = fs::read_to_string(&sheet).unwrap();
        fs::write(&sheet, saved.replace("# Example", "# Edited")).unwrap();
        let (before, shared_before) = (tree(campaign.path()), tree(shared.path()));
        let applied = apply(campaign.path(), &none(), &records, &proposals);
        assert!(
            matches!(&applied.lines()[0].outcome, Outcome::NotDone { reason, added: None, archived: None } if reason.starts_with("Example: ")),
            "{applied:?}"
        );
        assert_eq!(tree(campaign.path()), before, "the campaign is as it was");
        assert_eq!(
            tree(shared.path()),
            shared_before,
            "the package is as it was"
        );
        assert_eq!(review(campaign.path(), &none(), &records), proposals);

        fs::write(&sheet, &saved).unwrap();
        let applied = apply(campaign.path(), &none(), &records, &proposals);
        assert_eq!(applied.done(), 1, "{applied:?}");
        let local = campaign_notes(campaign.path(), "item").remove(0);
        let (entries, _) = crate::content::read_directory(campaign.path()).unwrap();
        let id = entries
            .iter()
            .find(|entry| campaign.path().join(&entry.path) == local)
            .unwrap()
            .id;
        assert!(sheet_uses(&records[0], campaign.path(), id));
        assert!(!sheet_uses(&records[0], campaign.path(), WAND));
    }

    #[test]
    fn a_route_keeps_its_link_while_its_package_is_away() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let record = with_words();
        save_sheet(campaign.path(), &enabled(&folder), &record);
        let link = |campaign: &Path| match &read_manifest(campaign).routes[IDENTITY].place {
            Place::Package { link, .. } => link.clone(),
            Place::Campaign { .. } => None,
        };
        let before = link(campaign.path());
        assert!(before.as_deref().unwrap().ends_with("package/Items/Rod.md"));
        save_sheet(campaign.path(), &none(), &record);
        assert_eq!(link(campaign.path()), before);

        // T5 (#968): the route's note is doubled in its enabled package. A save treats it as
        // away: no package file changes, and the link is the stored one.
        let rod = folder.join("Items/Rod.md");
        let original = package_note(LISTED, "Other words entirely, about a different rod.");
        fs::write(&rod, &original).unwrap();
        fs::write(folder.join("Items/Copy.md"), &original).unwrap();
        let before_files = tree(&folder);
        save_sheet(campaign.path(), &enabled(&folder), &record);
        assert_eq!(tree(&folder), before_files, "no package file changes");
        assert_eq!(link(campaign.path()), before, "the stored link stands");

        // Keep the first index alive. A rename changes neither file count nor newest mtime.
        fs::remove_file(folder.join("Items/Copy.md")).unwrap();
        let indexed = enabled(&folder);
        let renamed = folder.join("Items/Staff.md");
        fs::rename(&rod, &renamed).unwrap();
        record
            .save_campaign_copy_to(campaign.path(), &enabled(&folder))
            .unwrap();
        assert!(
            link(campaign.path())
                .unwrap()
                .ends_with("package/Items/Staff.md"),
            "an overlapping read follows the renamed package note"
        );
        drop(indexed);

        // F3: a first save, with the package note doubled and only one copy listing the ID.
        // No new route goes to a note that is not the one: the definition goes to the
        // campaign package, the sheet's link opens a note that exists, and both package files
        // keep their bytes.
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        fs::write(
            folder.join("Items/Copy.md"),
            package_note("", "Other words entirely, about a different rod."),
        )
        .unwrap();
        let before_files = tree(&folder);
        save_sheet(campaign.path(), &enabled(&folder), &record);
        assert_eq!(
            tree(&folder),
            before_files,
            "both package files keep their bytes"
        );
        let route = read_manifest(campaign.path());
        assert!(
            route.routes.values().all(|route| route.package().is_none()),
            "{:?}",
            route.routes
        );
        let local = campaign_notes(campaign.path(), "item").remove(0);
        let local_id = Entry::parse("note.md", &fs::read_to_string(&local).unwrap())
            .unwrap()
            .id;
        assert!(sheet_requires(&record, campaign.path(), local_id));
        assert!(!sheet_requires(&record, campaign.path(), WAND));
    }

    #[test]
    fn a_package_that_is_not_the_one_registered_takes_nothing() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let original = fs::read_to_string(folder.join("Items/Rod.md")).unwrap();
        let wrong = Destinations::new(
            CAMPAIGN,
            vec![EnabledPackage {
                id: Uuid::from_u128(99),
                name: "Test".into(),
                path: folder.clone(),
                only: None,
            }],
        );
        assert!(!wrong.lists(IDENTITY));
        with_words()
            .save_campaign_copy_to(campaign.path(), &wrong)
            .unwrap();
        assert_eq!(
            fs::read_to_string(folder.join("Items/Rod.md")).unwrap(),
            original
        );
        let indexed = enabled(&folder);
        let manifest = folder.join("Package.md");
        let owner = fs::read_to_string(&manifest).unwrap();
        fs::write(
            &manifest,
            owner.replace(&PACKAGE.to_string(), &Uuid::from_u128(99).to_string()),
        )
        .unwrap();
        let before = tree(&folder);
        let fresh = tempfile::tempdir().unwrap();
        let record = with_words();
        record
            .save_campaign_copy_to(fresh.path(), &indexed)
            .unwrap();
        assert!(
            tree(&folder) == before && !sheet_uses(&record, fresh.path(), WAND),
            "a refresh gives no write or new route to a package whose owner changed"
        );
    }

    #[test]
    fn a_default_save_uses_the_campaigns_own_identity() {
        let id_of = |campaign_id: u128| {
            let campaign = tempfile::tempdir().unwrap();
            let id = Uuid::from_u128(campaign_id);
            fs::write(
                campaign.path().join("Campaign.md"),
                crate::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: campaign\nsplat_name: C\nsplat_namespace: c{campaign_id}\n"), "").expect("schema-2 fixture"),
            )
            .unwrap();
            with_words().save_campaign_copy(campaign.path()).unwrap();
            let text = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
            let entry = Entry::parse(MANIFEST, &text).unwrap();
            assert_eq!(entry.id, package_id(id));
            entry.id
        };
        assert_ne!(id_of(31), id_of(32));
    }

    #[test]
    fn empty_identities_are_not_identities() {
        let mut record = with_words();
        for item in &mut record.inventory {
            item.definition["definitionKey"] = json!("");
        }
        assert!(
            source_words(std::slice::from_ref(&record))
                .keys()
                .all(|k| k != "item:")
        );
        assert!(record.content_notes().unwrap()[0].sources.is_empty());
    }

    #[test]
    fn a_spell_has_one_identity_everywhere() {
        let mut record = with_words();
        record.character.spells.push(json!({"definition": {
            "name": "Spark", "definitionKey": "spell-key", "level": 0,
            "description": "<p>A spark leaps from your finger to the target.</p>",
        }}));
        let notes = record.content_notes().unwrap();
        let spell = notes
            .iter()
            .find(|note| note.sources.iter().any(|s| s.starts_with("spell:")))
            .unwrap();
        assert_eq!(spell.sources, ["spell:spell-key"]);
        let entry = Entry::parse(&spell.relative_path, &spell.markdown).unwrap();
        let words = "A spark leaps from your finger to the target.";
        assert_eq!(entry.spell().unwrap().description, words);
        let renamed_gap = spell
            .markdown
            .replace("spell resolution requires conversion", "resolution pending");
        assert_ne!(renamed_gap, spell.markdown);
        let revised = Entry::parse(&spell.relative_path, &renamed_gap).unwrap();
        let key = source_key(&entry, &[]).unwrap();
        assert_eq!(key, source_key(&revised, &[]).unwrap());
        let different = spell.markdown.replace(words, "A different spell.");
        let other = Entry::parse(&spell.relative_path, &different).unwrap();
        assert_ne!(key, source_key(&other, &[]).unwrap());
        assert!(source_words(&[record]).contains_key("spell:spell-key"));
    }

    #[test]
    fn saves_at_the_same_time_keep_each_others_routes() {
        for _ in 0..12 {
            let campaign = tempfile::tempdir().unwrap();
            let saved: Vec<_> = (0..4)
                .map(|n| {
                    let mut record = with_words();
                    for item in &mut record.inventory {
                        item.definition["definitionKey"] = json!(format!("1:{n}"));
                        item.definition["description"] =
                            json!(format!("<p>Words of the wand number {n}, which hums.</p>"));
                    }
                    record
                })
                .collect();
            std::thread::scope(|scope| {
                for record in &saved {
                    let path = campaign.path();
                    scope.spawn(move || record.save_campaign_copy_to(path, &none()).unwrap());
                }
            });
            let routes = read_manifest(campaign.path()).routes;
            let items = routes.values().filter(|route| route.kind == "item").count();
            assert_eq!(items, 4);
        }
    }

    #[test]
    fn a_note_that_changes_while_it_retires_stays() {
        let campaign = tempfile::tempdir().unwrap();
        let record = with_words();
        record.save_campaign_copy(campaign.path()).unwrap();
        let note = campaign_notes(campaign.path(), "item").remove(0);
        let text = fs::read_to_string(&note).unwrap();
        let id = Entry::parse("note.md", &text).unwrap().id;
        fs::write(&note, format!("{text}Mine.\n")).unwrap();
        assert_eq!(
            retire(
                &PackagePath::new(campaign.path(), &relative(campaign.path(), &note)).unwrap(),
                id
            )
            .unwrap(),
            Retired::Kept("It has personal notes.".into())
        );
        assert!(note.exists());
        fs::write(&note, &text).unwrap();
        // Another note at the reviewed path stays.
        assert_eq!(
            retire(
                &PackagePath::new(campaign.path(), &relative(campaign.path(), &note)).unwrap(),
                Uuid::from_u128(77)
            )
            .unwrap(),
            Retired::Kept("Another note is at its path.".into())
        );
        assert!(note.exists());
        assert!(matches!(
            retire(
                &PackagePath::new(campaign.path(), &relative(campaign.path(), &note)).unwrap(),
                id
            )
            .unwrap(),
            Retired::Archived(_)
        ));
        assert!(!note.exists());
        assert_eq!(
            fs::read_to_string(note.with_extension("md.splat-archive")).unwrap(),
            text
        );
    }

    #[test]
    fn a_note_that_no_route_knows_is_offered_for_removal() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let destinations = enabled(&folder);
        let records = [with_words()];
        save_sheet(campaign.path(), &none(), &records[0]);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        // A failed apply leaves this state: the route has moved, and the sheet follows it.
        let mut manifest = read_manifest(campaign.path());
        manifest.routes.retain(|_, route| route.kind != "item");
        let text = manifest.text(CAMPAIGN).unwrap();
        fs::write(campaign.path().join(MANIFEST), text).unwrap();
        save_sheet(campaign.path(), &destinations, &records[0]);
        assert!(sheet_uses(&records[0], campaign.path(), WAND));
        assert!(note.exists());

        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].change, Move::Forget);
        assert!(proposals[0].key.starts_with(UNROUTED));
        let keys = proposals.clone();

        // A sync copy blocks the reviewed removal, whether it is next to the note or elsewhere.
        let text = fs::read_to_string(&note).unwrap();
        let backup = campaign.path().join("A-backup/Kept.md");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        for copy in [&backup, &note.with_file_name("Wand copy.md")] {
            fs::write(copy, &text).unwrap();
            let blocked = review(campaign.path(), &destinations, &records);
            assert_eq!(blocked.len(), 1, "{blocked:?}");
            let mut paths = [
                relative(campaign.path(), copy),
                relative(campaign.path(), &note),
            ];
            paths.sort();
            assert_eq!(
                blocked[0].blocked.as_deref(),
                Some(
                    format!(
                        "2 notes have this identity: {}. Keep one.",
                        paths.join(", ")
                    )
                    .as_str()
                )
            );
            let before = tree(campaign.path());
            let applied = apply(campaign.path(), &destinations, &records, &keys);
            assert_eq!(applied.lines()[0].outcome, Outcome::Stale, "{copy:?}");
            assert_eq!(
                tree(campaign.path()),
                before,
                "the stale removal writes nothing"
            );
            fs::remove_file(copy).unwrap();
        }

        let archive = note.with_extension("md.splat-archive");
        use super::super::disk::faults;
        faults::arm(1);
        let failed = apply(campaign.path(), &destinations, &records, &keys);
        faults::disarm();
        assert_eq!(fs::read_to_string(&note).unwrap(), text);
        assert_eq!(fs::read_to_string(&archive).unwrap(), text);
        assert!(
            matches!(&failed.lines()[0].outcome, Outcome::NotDone { archived:Some(path),.. } if path == &archive),
            "{failed:?}"
        );
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert_eq!(
            applied.lines()[0].outcome,
            Outcome::Removed {
                archived: Some(archive.clone())
            }
        );
        assert!(!note.exists());
        assert_eq!(fs::read_to_string(&archive).unwrap(), text);
        assert!(review(campaign.path(), &destinations, &records).is_empty());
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
        // A sheet with only the feature already follows A. Adding the action
        // must not silently copy its ID from B to A.
        let existing = tempfile::tempdir().unwrap();
        let mut single = records[0].source.raw.clone();
        single["actions"] = json!({});
        let single =
            EntitySnapshot::from_beyond(single, sample().source.computed, "456", "123", 10, 11)
                .unwrap();
        save_sheet(existing.path(), &split, &single);
        let old = read_manifest(existing.path());
        assert_eq!(old.routes[FEATURE].id, target);
        let before = (tree(existing.path()), tree(&folder));
        let error = records[0]
            .save_campaign_copy_to(existing.path(), &split)
            .unwrap_err();
        assert!(error.to_string().contains(ACTION), "{error}");
        assert_eq!((tree(existing.path()), tree(&folder)), before);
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
        let fresh = tempfile::tempdir().unwrap();
        save_sheet(fresh.path(), &split, &records[0]);
        assert_eq!(
            fields(fresh.path()),
            [local.id; 2],
            "a first save cannot pick a winner"
        );

        // A save refuses conflicting destinations for the same definition.
        let mut pending_manifest = read_manifest(fresh.path());
        for (key, id) in [(FEATURE, target), (ACTION, Uuid::from_u128(12))] {
            pending_manifest.routes.insert(
                key.into(),
                Route {
                    name: local.name.clone(),
                    kind: "rule".into(),
                    id,
                    place: Place::Package {
                        package: PACKAGE,
                        link: None,
                    },
                    sources: vec![key.into()],
                },
            );
        }
        fs::write(
            fresh.path().join(MANIFEST),
            pending_manifest.text(CAMPAIGN).unwrap(),
        )
        .unwrap();
        let before = tree(fresh.path());
        assert!(
            records[0]
                .save_campaign_copy_to(fresh.path(), &split)
                .is_err()
        );
        assert_eq!(tree(fresh.path()), before);
        // When both rows point to A, the return must give one rule.
        fs::remove_file(folder.join("B.md")).unwrap();
        let fixed = enabled(&folder);
        let mut same = read_manifest(fresh.path());
        same.routes.get_mut(ACTION).unwrap().id = target;
        fs::write(fresh.path().join(MANIFEST), same.text(CAMPAIGN).unwrap()).unwrap();
        let rows = review(fresh.path(), &fixed, &records);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].change, Move::UpdateSheet);
        assert_eq!(apply(fresh.path(), &fixed, &records, &rows).done(), 1);
        assert_eq!(fields(fresh.path()), [target; 2]);
        remove_unused(fresh.path(), &fixed, &records);
        let back = review(fresh.path(), &none(), &records);
        assert_eq!(back.len(), 1, "{back:?}");
        // A later refresh with only the feature cannot split a known pair.
        save_sheet(fresh.path(), &fixed, &single);
        let one = std::slice::from_ref(&single);
        let back = review(fresh.path(), &none(), one);
        assert_eq!(back.len(), 1, "{back:?}");
        assert_eq!(apply(fresh.path(), &none(), one, &back).done(), 1);
        save_sheet(fresh.path(), &none(), &records[0]);
        let returned = read_manifest(fresh.path());
        assert_eq!(returned.routes.len(), 1);
        assert_eq!(
            fields(fresh.path()),
            [returned.routes.values().next().unwrap().id; 2]
        );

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
        // Regeneration can also reassign a previously known ID to B.
        write("A", target, &format!("{DNDBEYOND_IDS}:\n- {FEATURE}\n"));
        write(
            "B",
            Uuid::from_u128(12),
            &format!("{DNDBEYOND_IDS}:\n- {ACTION}\n"),
        );
        let before = (tree(root), tree(&folder));
        let error = single
            .save_campaign_copy_to(root, &enabled(&folder))
            .unwrap_err();
        assert!(error.to_string().contains(ACTION), "{error}");
        assert_eq!((tree(root), tree(&folder)), before);
        fs::remove_file(folder.join("B.md")).unwrap();
        write("A", target, "");
        save_sheet(root, &enabled(&folder), &records[0]);
        assert_eq!(listed(), [ACTION, FEATURE], "refresh restores both IDs");
        let back = review(root, &none(), &records);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].change, Move::ToCampaign);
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
    fn removing_an_unused_note_needs_separate_approval() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let destinations = enabled(&folder);
        let first = with_words();
        save_sheet(campaign.path(), &none(), &first);
        // This definition has a second ID, as one rule on two source records can.
        let mut manifest = read_manifest(campaign.path());
        let route = manifest
            .routes
            .values_mut()
            .find(|r| r.kind == "item")
            .unwrap();
        route.sources.push("item:other".into());
        let text = manifest.text(CAMPAIGN).unwrap();
        fs::write(campaign.path().join(MANIFEST), text).unwrap();
        let note = campaign_notes(campaign.path(), "item").remove(0);

        let records = [first];
        let proposals = review(campaign.path(), &destinations, &records);
        let keys = proposals.clone();
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert_eq!(outcomes(&applied, &keys), [Outcome::Moved]);
        assert!(sheet_uses(&records[0], campaign.path(), WAND));
        assert!(note.exists());
        assert!(!note.with_extension("md.splat-archive").exists());
        remove_unused(campaign.path(), &destinations, &records);
        assert!(!note.exists());
        assert!(note.with_extension("md.splat-archive").exists());
        assert!(review(campaign.path(), &destinations, &records).is_empty());
    }

    /// F5: the check walks each note's references once. Doubling the notes outside the
    /// campaign package does not more than double the walk.
    #[test]
    fn the_check_walks_the_notes_once() {
        let walk = |unrelated: usize| {
            let campaign = tempfile::tempdir().unwrap();
            let records = [with_words()];
            save_sheet(campaign.path(), &none(), &records[0]);
            fs::create_dir_all(campaign.path().join("World")).unwrap();
            for at in 0..unrelated {
                fs::write(
                    campaign.path().join(format!("World/Place {at}.md")),
                    crate::content::formats::fixture(
                        "Fixture.md",
                        &format!(
                            "splat_id: {}\nsplat_kind: rule\nsplat_name: Place {at}\nsplat_rule: {{}}\n",
                            Uuid::from_u128(10_000 + at as u128)
                        ),
                        "",
                    )
                    .unwrap(),
                )
                .unwrap();
            }
            proof::WALKED.set(0);
            review(campaign.path(), &none(), &records);
            proof::WALKED.get()
        };
        let (once, twice) = (walk(100), walk(200));
        assert!(
            twice <= 2 * once,
            "100 notes: {once} places; 200 notes: {twice}"
        );
    }

    #[test]
    fn personal_notes_and_edits_block_a_move() {
        let (campaign, shared, folder) = campaign_with_listed_rod();
        let records = [with_words()];
        save_sheet(campaign.path(), &none(), &records[0]);
        let destinations = enabled(&folder);
        save_sheet(campaign.path(), &destinations, &records[0]);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        let text = fs::read_to_string(&note).unwrap();

        fs::write(&note, format!("{text}Mine.\n")).unwrap();
        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(
            proposals[0].blocked.as_deref(),
            Some("It has personal notes.")
        );
        let keys = proposals.clone();
        assert_eq!(
            apply(campaign.path(), &destinations, &records, &keys).done(),
            0
        );
        assert!(note.exists());

        fs::write(
            &note,
            text.replace("splat_name: Wand", "splat_name: My wand"),
        )
        .unwrap();
        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(proposals[0].blocked.as_deref(), Some("It has local edits."));

        // The note is found at its route's path with its id, and nowhere else (H2). The DM
        // renamed the wand's note inside the campaign package, and another item's note stands
        // at its old path: the move is blocked by the check, and refused by Apply when the
        // change comes after the review. The package note keeps its bytes.
        fs::write(&note, &text).unwrap();
        let orb = character(
            205,
            "Orb keeper",
            &[(5, "Orb", "A glass orb that holds grey smoke.")],
        );
        save_sheet(campaign.path(), &destinations, &orb);
        let orb_note = campaign_notes(campaign.path(), "item")
            .into_iter()
            .find(|path| path != &note)
            .unwrap();
        let wand_row = |proposals: Vec<Proposal>| {
            proposals
                .into_iter()
                .filter(|p| p.name == "Wand")
                .collect::<Vec<_>>()
        };
        let reviewed = wand_row(review(campaign.path(), &destinations, &records));
        assert_eq!(reviewed.len(), 1, "{reviewed:?}");
        assert_eq!(reviewed[0].blocked, None);
        let moved = note.with_file_name("Moved wand.md");
        fs::rename(&note, &moved).unwrap();
        fs::copy(&orb_note, &note).unwrap();
        let relative = |path: &Path| {
            path.strip_prefix(campaign.path())
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        let package_before = tree(shared.path());
        let applied = apply(campaign.path(), &destinations, &records, &reviewed);
        assert_eq!(applied.done(), 0, "{applied:?}");
        assert_eq!(
            tree(shared.path()),
            package_before,
            "the package note keeps its bytes"
        );
        let proposals = wand_row(review(campaign.path(), &destinations, &records));
        assert_eq!(
            proposals[0].blocked,
            Some(format!("Another note, Orb, is at {}.", relative(&note)))
        );
        fs::remove_file(&note).unwrap();
        let proposals = wand_row(review(campaign.path(), &destinations, &records));
        assert_eq!(
            proposals[0].blocked,
            Some(format!(
                "Its note is at {}, not at {}.",
                relative(&moved),
                relative(&note)
            ))
        );
        let applied = apply(campaign.path(), &destinations, &records, &proposals);
        assert_eq!(applied.done(), 0, "{applied:?}");
        assert_eq!(
            tree(shared.path()),
            package_before,
            "the package note keeps its bytes"
        );

        // A route's path is a file the DM can edit. One that leaves the campaign package
        // refuses the save, which writes nothing.
        let mut manifest = read_manifest(campaign.path());
        let route = manifest
            .routes
            .values_mut()
            .find(|route| route.name == "Wand")
            .unwrap();
        route.place = Place::Campaign {
            path: "Campaign Package/../Wand.md".into(),
        };
        fs::write(
            campaign.path().join(MANIFEST),
            manifest.text(CAMPAIGN).unwrap(),
        )
        .unwrap();
        let before = tree(campaign.path());
        let error = records[0]
            .save_campaign_copy_to(campaign.path(), &destinations)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(MANIFEST) && error.contains("Campaign Package/../Wand.md"),
            "{error}"
        );
        assert_eq!(tree(campaign.path()), before, "nothing written");
    }

    #[test]
    fn sheets_without_saved_data_block_a_move() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let record = with_words();
        save_sheet(campaign.path(), &none(), &record);
        let destinations = enabled(&folder);
        save_sheet(campaign.path(), &destinations, &record);
        let proposals = check(campaign.path(), &destinations, &[]).unwrap();
        assert!(
            proposals[0]
                .blocked
                .as_deref()
                .unwrap()
                .contains("no saved")
        );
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
        // With two candidates it does not guess: the definition goes to the campaign package.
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
            package_write(
                &enabled(&folder).target(PACKAGE, WAND).unwrap(),
                None,
                Some(&note),
                &[IDENTITY.to_owned()],
            )
            .is_err()
        );
    }

    #[test]
    fn a_note_with_several_traits_takes_ids_and_no_rule_data() {
        let shared = tempfile::tempdir().unwrap();
        // The species note is in a package the campaign enables: its target is proved.
        fs::write(
            shared.path().join("Package.md"),
            crate::content::formats::fixture("Fixture.md", &format!("splat_id: {PACKAGE}\nsplat_kind: package\nsplat_name: Test\nsplat_namespace: test\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let path = shared.path().join("Goblin.md");
        let body = "\n# Goblin\n\n## Source text\n\n***Fury.*** You hit hard.\n";
        fs::write(
            &path,
            crate::content::formats::fixture("Fixture.md", &format!("splat_id: {WAND}\nsplat_kind: reference\nsplat_name: Goblin\nsplat_reference:\n  source: Test\n  category: species\n  executable: false\n"), body).expect("schema-2 fixture"),
        )
        .unwrap();
        let note = Entry::parse(
            "note.md",
            &crate::content::formats::fixture("Fixture.md", &format!("splat_id: {CAMPAIGN}\nsplat_kind: rule\nsplat_name: Fury\nsplat_rule:\n  mechanic: test:rules/fury\n  implementation: test:rules/fury\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let destinations = enabled(shared.path());
        let live = destinations.target(PACKAGE, WAND).unwrap();
        let write = package_write(&live, None, Some(&note), &["feature:1".to_owned()])
            .unwrap()
            .unwrap();
        assert!(write.text.contains("- feature:1"));
        assert!(!write.text.contains("splat_rule"));
        assert_eq!(
            Entry::parse("Goblin.md", &write.text).unwrap().body,
            Entry::parse("Goblin.md", &fs::read_to_string(&path).unwrap())
                .unwrap()
                .body
        );
    }

    #[test]
    fn a_trait_looks_first_in_the_characters_species_note() {
        let shared = tempfile::tempdir().unwrap();
        let folder = package_with(shared.path(), "", "Unrelated words about a rod.");
        for (name, n) in [("Goblin", 5u128), ("Tabaxi", 6)] {
            fs::write(
                folder.join(format!("{name}.md")),
                crate::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: reference\nsplat_name: {name}\nsplat_reference:\n  source: Test\n  category: species\n  executable: false\n", Uuid::from_u128(n)), &format!("\n# {name}\n\n***Darkvision.*** You see in the dark for 60 feet.\n\n***Small.*** You are Small.\n")).expect("schema-2 fixture"),
            )
            .unwrap();
        }
        let destinations = enabled(&folder);
        let source = |text: &str, species: &str| SourceWords {
            words: normalized(text),
            species: species.into(),
        };
        let dark = "You see in the dark for 60 feet.";
        assert!(matches!(
            destinations.suggested("rule", &source(dark, "Goblin")),
            Found::One(_, entry) if entry.name == "Goblin"
        ));
        assert!(matches!(
            destinations.suggested("rule", &source(dark, "Dwarf")),
            Found::Several(_)
        ));
        // Short text can match only in the character's own species note.
        assert!(matches!(
            destinations.suggested("rule", &source("You are Small.", "Tabaxi")),
            Found::One(_, entry) if entry.name == "Tabaxi"
        ));
        assert!(matches!(
            destinations.suggested("rule", &source("You are Small.", "Dwarf")),
            Found::None
        ));
    }

    #[test]
    fn a_selection_of_other_entries_is_not_a_destination() {
        let shared = tempfile::tempdir().unwrap();
        let folder = package(shared.path());
        let limited = |only: Vec<Reference>| {
            Destinations::new(
                CAMPAIGN,
                vec![EnabledPackage {
                    id: PACKAGE,
                    name: "Test".into(),
                    path: folder.clone(),
                    only: Some(only),
                }],
            )
        };
        assert!(matches!(limited(Vec::new()).mapped(IDENTITY), Found::None));
        assert!(matches!(
            limited(vec![Reference::Key("test:items/wand".into())]).mapped(IDENTITY),
            Found::One(..)
        ));
    }

    #[test]
    fn words_match_only_as_whole_words() {
        let package = normalized("*Gear*\n\nA \u{2019}slim\u{2019} wand of dark wood hums.");
        assert!(same_words(
            &package,
            &normalized("A 'slim' wand of dark wood hums.")
        ));
        assert!(!same_words(
            &package,
            &normalized("slim' wand of dark wood hums.")
        ));
        assert!(!same_words(&package, "hums."));
        assert!(!same_words(&package, ""));
        assert!(holds_words(&package, &normalized("A 'slim' wand")));
        assert!(!holds_words(&package, &normalized("A 'slim' wan")));
    }
}
