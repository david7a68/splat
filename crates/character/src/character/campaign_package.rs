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
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use uuid::Uuid;

pub const FOLDER: &str = "Campaign Package";
const MANIFEST: &str = "Campaign Package/Package.md";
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
    keys: Keys,
}

type Keys = BTreeMap<String, Vec<(Uuid, String)>>;

#[derive(Default)]
pub struct Destinations {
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
                let index = indexed(&package.path)?;
                (index.owner.id == package.id).then_some(Shared { package, index })
            })
            .collect();
        Self {
            campaign: Some(campaign),
            packages,
        }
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
        matches!(self.mapped(identity), Found::One(..))
    }
    fn package(&self, id: Uuid) -> Option<&Shared> {
        self.packages.iter().find(|shared| shared.package.id == id)
    }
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
    fn mapped(&self, identity: &str) -> Found<'_> {
        self.listed(&[identity.to_owned()])
    }
    fn listed(&self, sources: &[String]) -> Found<'_> {
        Found::of(
            self.entries()
                .filter(|(_, entry)| entry.dndbeyond_ids.iter().any(|id| sources.contains(id)))
                .collect(),
        )
    }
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

fn indexed(root: &Path) -> Option<Arc<PackageIndex>> {
    let folder = crate::content::read_folder(root).ok()?;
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
    let body = replace(rules::source_body(&entry));
    rules::written(relative_path, &fields, body.trim_matches('\n'))
}

pub(super) struct SharedWrite {
    pub path: PathBuf,
    owner: PackageOwner,
    previous: String,
    text: String,
}
impl SharedWrite {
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
    pub notes: Vec<(PathBuf, String)>,
    pub shared: Vec<SharedWrite>,
    pub manifest: Option<(Option<String>, String)>,
}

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
                links.insert(note.relative_path.clone(), link_to(&root, &path));
                placed.push((note, path, relative.clone()));
            }
            Place::Package { package, link } => {
                let found = match destinations.target(*package, route.id) {
                    Ok(live) => {
                        for source in route.sources.iter().filter(|id| !live.lists(id)) {
                            if !matches!(destinations.mapped(source), Found::None) {
                                return Err(format!(
                                    "Another package note lists {source}. List {} together on the note for {}.",
                                    route.sources.join(", "),
                                    entry.name
                                ));
                            }
                        }
                        if let Ok(Some(write)) =
                            package_write(&live, shared.get(live.path), Some(entry), &route.sources)
                        {
                            shared.insert(write.path.clone(), write);
                        }
                        Some(live.path)
                    }
                    Err(Away::NotSelected(path)) => Some(path),
                    Err(_) => None,
                };
                if let Some(found) = found {
                    *link = Some(link_to(&root, found));
                }
                if let Some(link) = link {
                    links.insert(note.relative_path.clone(), link.clone());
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
fn package_write(
    live: &Live,
    pending: Option<&SharedWrite>,
    note: Option<&Entry>,
    sources: &[String],
) -> Result<Option<SharedWrite>, String> {
    let path = live.path;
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
    if live.id != target.id {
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
        owner: live.owner.clone(),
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
}

impl Proposal {
    pub fn removal_path(&self) -> Option<&str> {
        self.note.as_ref().map(|(_, p)| p.as_str())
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
    fn shared(
        &self,
        campaign: &Path,
        d: &Destinations,
        writes: &mut BTreeMap<PathBuf, SharedWrite>,
    ) -> Result<bool, String> {
        let Some(to) = &self.to else { return Ok(true) };
        let Some(package) = to.package() else {
            return Ok(true);
        };
        let live = d.target(package, to.id).map_err(|e| e.words(&to.name))?;
        let mut changed = false;
        for (_, route) in &self.from {
            let relative = route.path().ok_or("Missing campaign path")?;
            let generated = fs::read_to_string(campaign.join(relative))
                .ok()
                .and_then(|s| Entry::parse(relative, super::campaign::parts(&s).generated).ok());
            if let Some(write) = package_write(
                &live,
                writes.get(live.path),
                generated.as_ref(),
                &to.sources,
            )? {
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
fn campaign_folder(campaign: &Path) -> Result<Arc<crate::content::Folder>, String> {
    crate::content::read_folder(campaign)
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
        let mut keys = Keys::new();
        for e in folder.entries.iter().chain(folder.broken()) {
            if let Some(key) = &e.key {
                let v = keys.entry(key.clone()).or_default();
                if !v.iter().any(|(id, _)| *id == e.id) {
                    v.push((e.id, e.path.clone()))
                }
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
                    Reference::Key(k) => {
                        let mut found = keys.get(&k).cloned().unwrap_or_default();
                        if let Some(d) = d {
                            for shared in &d.packages {
                                for (id, p) in shared.index.keys.get(&k).into_iter().flatten() {
                                    if !found.iter().any(|(other, _)| other == id) {
                                        found.push((*id, format!("{p} ({})", shared.package.name)));
                                    }
                                }
                            }
                            if found.is_empty() {
                                if let Some((id, _)) = builtin_keys().get(k.as_str()) {
                                    found.push((*id, String::new()))
                                } else {
                                    return Err(format!(
                                        "{path}: no note of the campaign or of its packages has the key {k}, so Splat cannot tell what it needs."
                                    ));
                                }
                            }
                        }
                        match found.as_slice() {
                            [] => continue,
                            [(id, _)] => *id,
                            _ => {
                                return Err(format!(
                                    "{path}: the key {k} names {}, so Splat cannot tell which one it needs.",
                                    found
                                        .iter()
                                        .map(|(_, p)| p.as_str())
                                        .collect::<Vec<_>>()
                                        .join(" and ")
                                ));
                            }
                        }
                    }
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
fn builtin_keys() -> &'static BTreeMap<&'static str, (Uuid, &'static str)> {
    static KEYS: OnceLock<BTreeMap<&'static str, (Uuid, &'static str)>> = OnceLock::new();
    KEYS.get_or_init(|| {
        crate::content::builtin::entries()
            .iter()
            .filter_map(|entry| Some((entry.key.as_deref()?, (entry.id, entry.path.as_str()))))
            .collect()
    })
}

pub(super) type Saving = std::sync::MutexGuard<'static, ()>;
pub(super) fn saving() -> Saving {
    static SAVING: Mutex<()> = Mutex::new(());
    SAVING.lock().unwrap_or_else(PoisonError::into_inner)
}
struct Live<'a> {
    owner: &'a PackageOwner,
    path: &'a Path,
    id: Uuid,
    listed: &'a [String],
}
impl<'a> Live<'a> {
    fn of(destinations: &'a Destinations, package: Uuid, entry: Uuid) -> Result<Self, Away<'a>> {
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
    fn lists(&self, source: &str) -> bool {
        self.listed.iter().any(|id| id == source)
    }
}

#[derive(Debug)]
enum Away<'a> {
    NotEnabled,
    Owner(String),
    Missing,
    Several(String),
    NotSelected(&'a Path),
}
impl Away<'_> {
    fn words(&self, name: &str) -> String {
        match self {
            Self::NotEnabled => format!("The package of {name} is not enabled."),
            Self::Owner(words) => words.clone(),
            Self::Missing => format!("{name} is no longer in its package."),
            Self::Several(words) => words.clone(),
            Self::NotSelected(_) => format!("The campaign does not select {name}."),
        }
    }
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
    let folder = campaign_folder(campaign)?;
    let notes = Notes::read(&folder, Some(destinations))?;
    let cached: BTreeSet<Uuid> = records
        .iter()
        .map(|record| record.definition.splat_id)
        .collect();
    let unreadable = notes.unknown.clone();
    let words = source_words(records);
    let mut proposals = Vec::new();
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
        let generated = Entry::parse_generated(&creature.relative_path, &creature.markdown)?;
        let mut actual = notes
            .required
            .get(sheet.path.as_str())
            .cloned()
            .unwrap_or_default();
        let mut expected = BTreeSet::new();
        let mut away = None;
        for reference in refs(&generated)? {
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
    let definitions = local_groups(manifest);
    let mut groups = BTreeMap::new();
    for (key, ids) in &definitions {
        groups.entry(&ids[0]).or_insert_with(Vec::new).push(*key);
    }
    for keys in groups.into_values() {
        let sources = &definitions[keys[0]];
        let key = sources
            .iter()
            .find(|k| manifest.routes.contains_key(*k))
            .unwrap_or(&sources[0]);
        let first = &manifest.routes[keys[0]];
        if unreadable.is_none() && keys.iter().all(|k| notes.unused(manifest.routes[*k].id)) {
            continue;
        }
        let dest = destination(destinations, sources, &first.kind, &words);
        if matches!(dest, Found::None) {
            continue;
        }
        let mut p = Proposal::new(
            key,
            &first.name,
            &first.kind,
            Move::Unknown,
            unreadable.clone(),
        );
        for k in keys {
            let r = &manifest.routes[k];
            taken.insert(k.clone());
            let problem = notes
                .problem(r.id)
                .or_else(|| notes.several(r.id))
                .or_else(|| notes.misplaced(r.id, r.path().unwrap()))
                .or_else(|| local(r).and_then(|e| kept_note(campaign, e)))
                .or_else(|| user_block(r.id).map(|(_, why)| why));
            if problem.is_some() && p.review_file.is_none() {
                p.review_file = local(r).map(file);
            }
            p.blocked = p.blocked.or(problem);
            p.from.push((k.clone(), r.clone()));
        }
        match dest {
            Found::One(shared, found) => {
                p.change = Move::ToPackage(label(shared, found));
                p.target = Some(found.path.clone());
                p.to = Some(Route {
                    name: first.name.clone(),
                    kind: first.kind.clone(),
                    id: found.id,
                    place: Place::Package {
                        package: shared.package.id,
                        link: Some(link_to(
                            &campaign.join("Characters/D&D Beyond"),
                            &found.path,
                        )),
                    },
                    sources: sources.to_vec(),
                });
                p.blocked = p
                    .blocked
                    .take()
                    .or_else(|| p.shared(campaign, destinations, &mut BTreeMap::new()).err());
            }
            Found::Several(names) => {
                p.change = Move::ToPackage(names.join(", "));
                p.blocked.get_or_insert_with(||format!("More than one note fits. List {} in {DNDBEYOND_IDS} on the right note only.",sources.join(", ")));
            }
            Found::None => unreachable!(),
        }
        if p.blocked.is_some() {
            p.review_file = p.review_file.or_else(|| local(first).map(file));
        }
        proposals.push(p);
    }
    let mut returns = return_groups(manifest, destinations, records);
    taken.extend(returns.values().flatten().cloned());
    let mut routed = BTreeSet::new();
    for (key, r) in &manifest.routes {
        routed.insert(r.id);
        if taken.contains(key) {
            continue;
        }
        let mut p = Proposal::new(key, &r.name, &r.kind, Move::Unknown, notes.problem(r.id));
        p.from.push((key.clone(), r.clone()));
        if notes.unused(r.id) && !pending.contains(&r.id) {
            p.change = Move::Forget;
            if r.path().is_some() {
                p.blocked = p.blocked.or_else(|| notes.several(r.id));
                p.note = local(r).map(file);
            }
        } else if r.path().is_some() && local(r).is_none() && p.blocked.is_some() {
        } else if r.package().is_some() && !destinations.holds(r) {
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
    } else if copy.notes != super::campaign::PERSONAL_NOTES {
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
        self.writes
            .undo(|changes| still_needed(&self.campaign, changes))
    }

    #[must_use = "the count of what was done is the only reason to ask for it"]
    pub fn done(&self) -> usize {
        self.lines()
            .iter()
            .filter(|line| matches!(line.outcome, Outcome::Moved | Outcome::Removed { .. }))
            .count()
    }
}

#[must_use = "an Apply’s lines say what was done; a caller that drops them tells the DM nothing"]
pub fn apply(
    campaign: &Path,
    destinations: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
) -> Applied {
    let mut results = vec![None; reviewed.len()];
    let (result, writes) =
        disk::recording(|| apply_lines(campaign, destinations, records, reviewed, &mut results));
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
    }
}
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

    let folder = match campaign_folder(campaign) {
        Ok(f) => f,
        Err(e) => return Some(Undone::Refused(e)),
    };
    let notes = match Notes::read(&folder, None) {
        Ok(n) => n,
        Err(e) => return Some(Undone::Refused(e)),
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
    campaign: &Path,
    d: &Destinations,
    records: &[EntitySnapshot],
    reviewed: &[Proposal],
    results: &mut [Option<Outcome>],
) -> Result<(), String> {
    let lock = saving();
    let manifest = Manifest::read(&lock, campaign)?;
    let fresh = check_with(campaign, d, records, &manifest)?;
    let folder = campaign_folder(campaign)?;
    let notes = Notes::read(&folder, Some(d))?;
    let mut moves = BTreeMap::<usize, BTreeSet<Uuid>>::new();
    let mut removals = vec![];
    let mut seen = BTreeSet::new();
    let mut carried = BTreeMap::new();
    for record in records {
        let sources = record.content_notes().ok().map(|notes| {
            notes
                .into_iter()
                .flat_map(|n| n.sources)
                .collect::<BTreeSet<_>>()
        });
        carried.insert(record.definition.splat_id, sources);
    }
    for (i, p) in reviewed.iter().enumerate() {
        if !seen.insert(&p.key) || p.blocked.is_some() || !fresh.contains(p) {
            results[i] = Some(Outcome::Stale);
            continue;
        }
        if p.change == Move::Forget {
            removals.push(i);
            continue;
        }
        let mut sheets = BTreeSet::new();
        if let Some(to) = &p.to {
            for (&id, sources) in &carried {
                let carries = sources
                    .as_ref()
                    .is_none_or(|s| to.sources.iter().any(|k| s.contains(k)));
                if let Some(e) = notes.here(id) {
                    if carries
                        || notes
                            .required
                            .get(e.path.as_str())
                            .is_some_and(|ids| p.from.iter().any(|(_, r)| ids.contains_key(&r.id)))
                    {
                        sheets.insert(id);
                    }
                } else if carries && let Some(path) = notes.broken.get(&id) {
                    results[i] = Some(Outcome::not_done(unreadable_words(path)))
                }
            }
        } else if let Some((id, _)) = p.review_file {
            sheets.insert(id);
        }
        if results[i].is_none() {
            moves.insert(i, sheets);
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
                targets.extend(p.target.as_ref());
            }
        }
        let count = moves.len();
        moves.retain(|i, _| results[*i].is_none());
        if moves.len() < count {
            continue;
        }
        let mut local = BTreeMap::new();
        let sheets: BTreeSet<_> = moves.values().flatten().copied().collect();
        for r in records {
            let id = r.definition.splat_id;
            if !sheets.contains(&id) {
                continue;
            }
            match r.destinations(campaign, d, &planned) {
                Ok(files) => {
                    for note in files {
                        if targets.contains(&note.path) {
                            local.entry(note.path.clone()).or_insert(note);
                        }
                    }
                }
                Err(error) => {
                    let name = notes.here(id).map_or(&r.definition.splat_name, |e| &e.name);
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
            for w in writes.values() {
                replaced(&w.path, w.publish(&lock)?)?;
                written.insert(w.path.clone());
            }
            for (path, note) in local {
                note.publish(&lock)?;
                written.insert(path);
            }
            if planned.routes != manifest.routes {
                planned.write(&lock, campaign, d.owner(campaign)?)?;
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
    drop(lock);
    let mut failed = BTreeMap::new();
    for record in records {
        let id = record.definition.splat_id;
        if moves.values().any(|ids| ids.contains(&id))
            && let Err(error) = record.save_for_apply(campaign, d, &shared)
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
    let lock = saving();
    let mut manifest = Manifest::read(&lock, campaign)?;
    let folder = campaign_folder(campaign)?;
    let notes = Notes::read(&folder, Some(d))?;
    let mut archives = BTreeMap::new();
    let mut changed = vec![];
    for i in removals {
        let p = &reviewed[i];
        let mut remove = || {
            for id in p
                .from
                .iter()
                .map(|(_, r)| r.id)
                .chain(p.note.iter().map(|(id, _)| *id))
            {
                if let Some(e) = notes.problem(id).or_else(|| notes.several(id)) {
                    return Err(Outcome::not_done(e));
                }
                if !notes.unused(id) {
                    return Err(Outcome::not_done(format!("{} is used again.", p.name)));
                }
            }
            if p.from
                .iter()
                .any(|(key, r)| manifest.routes.get(key) != Some(r))
                || p.from.is_empty()
                    && manifest
                        .routes
                        .values()
                        .any(|r| p.note.as_ref().is_some_and(|(id, _)| r.id == *id))
            {
                return Err(Outcome::not_done("Its route changed."));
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
                if Entry::parse(path, copy.generated).map(|e| e.id) != Ok(*id) {
                    return Err(Outcome::not_done("Another note is at its path."));
                }
                let archive = super::campaign::archive_copy(&target, &text)
                    .map_err(|e| Outcome::not_done(e.to_string()))?;
                let result = replaced(&target, disk::remove(&target, text.as_bytes(), &archive));
                let archived = archive.into_path();
                if let Err(reason) = result {
                    return Err(Outcome::NotDone {
                        reason,
                        added: None,
                        archived: Some(archived),
                    });
                }
                archives.insert(path.clone(), archived);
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
        && let Err(reason) = manifest.write(&lock, campaign, Uuid::nil())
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
        assert!(entry.fields["splat_item"].get("equipment").is_some());
        assert_eq!(
            entry.fields["splat_item"]["category"].as_str(),
            Some("gear")
        );
        assert!(entry.body.contains("Other words entirely"));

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
        #[cfg(feature = "test-support")]
        for owner in [Uuid::from_u128(101), Uuid::from_u128(102)] {
            let normal = tempfile::tempdir().unwrap();
            let destinations = Destinations::new(owner, Vec::new());
            let path = record
                .save_campaign_copy_to(normal.path(), &destinations)
                .unwrap();
            assert!(path.is_file());
        }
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

    fn sheet_requires(record: &EntitySnapshot, campaign: &Path, id: Uuid) -> bool {
        let text = fs::read_to_string(record.campaign_path(campaign)).unwrap();
        let entry = Entry::parse("sheet.md", &text).unwrap();
        crate::content::required_references(&entry)
            .or_stop()
            .unwrap()
            .contains(&Reference::Id(id))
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
        save_sheet(campaign.path(), &none(), &cedar);
        let files = campaign_notes(campaign.path(), "item");
        assert_eq!(files, [campaign.path().join(&path)], "one file for one id");
        assert!(sheet_requires(&ash, campaign.path(), route.id));
        assert!(sheet_requires(&cedar, campaign.path(), route.id));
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
        let mut renamed = ash.clone();
        for item in &mut renamed.inventory {
            item.name = "Wand of Ash".into();
        }
        save_sheet(campaign.path(), &none(), &renamed);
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
        save_sheet(campaign.path(), &destinations, &first);
        let note = campaign_notes(campaign.path(), "item").remove(0);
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
        let applied = apply(campaign.path(), &destinations, &records, &keys);
        assert!(matches!(
            &applied.lines()[0].outcome,
            Outcome::Removed { .. }
        ));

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
        let (entries, _) = crate::content::read_directory(campaign.path()).unwrap();
        let id = entries
            .iter()
            .find(|entry| entry.kind == "item" && in_folder(&entry.path))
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

        let rod = folder.join("Items/Rod.md");
        let original = package_note(LISTED, "Other words entirely, about a different rod.");
        fs::write(&rod, &original).unwrap();
        fs::write(folder.join("Items/Copy.md"), &original).unwrap();
        let before_files = tree(&folder);
        save_sheet(campaign.path(), &enabled(&folder), &record);
        assert_eq!(tree(&folder), before_files, "no package file changes");
        assert_eq!(link(campaign.path()), before, "the stored link stands");

        fs::remove_file(folder.join("Items/Copy.md")).unwrap();
        let indexed = enabled(&folder);
        let renamed = folder.join("Items/Staff.md");
        fs::rename(&rod, &renamed).unwrap();
        save_sheet(campaign.path(), &enabled(&folder), &record);
        assert!(
            link(campaign.path())
                .unwrap()
                .ends_with("package/Items/Staff.md"),
            "an overlapping read follows the renamed package note"
        );
        drop(indexed);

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
        save_sheet(fresh.path(), &indexed, &record);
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
    fn a_note_that_no_route_knows_is_offered_for_removal() {
        let (campaign, _shared, folder) = campaign_with_listed_rod();
        let destinations = enabled(&folder);
        let records = [with_words()];
        save_sheet(campaign.path(), &none(), &records[0]);
        let note = campaign_notes(campaign.path(), "item").remove(0);
        let mut manifest = read_manifest(campaign.path());
        manifest.routes.retain(|_, route| route.kind != "item");
        let text = manifest.text(CAMPAIGN).unwrap();
        fs::write(campaign.path().join(MANIFEST), text).unwrap();
        save_sheet(campaign.path(), &destinations, &records[0]);
        assert!(sheet_uses(&records[0], campaign.path(), WAND));

        let proposals = review(campaign.path(), &destinations, &records);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].change, Move::Forget);
        assert!(proposals[0].key.starts_with(UNROUTED));
        let keys = proposals.clone();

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
