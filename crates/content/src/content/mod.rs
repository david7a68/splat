//! Read-only schema reader. Parsing/reference validation never implies execution support.
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const IDENTITY_FIELDS: [&str; 7] = [
    "splat_schema",
    "splat_id",
    "splat_key",
    "splat_kind",
    "splat_name",
    "splat_origin",
    "splat_sources",
];

pub const ROLLS_MARKER: &str = "<!-- splat:rolls ";

pub fn has_data_marker(text: &str) -> bool {
    text.match_indices("<!-- splat:")
        .any(|(at, _)| !text[at..].starts_with(ROLLS_MARKER))
}

pub mod adapters;
pub mod art;
pub mod builtin;
pub mod cells;
pub mod challenge;
pub mod character;
pub mod comments;
pub mod contracts;
pub mod creature_filter;
pub mod definitions;
pub mod dice_text;
pub mod dm_words;
pub mod encounter_group;
pub mod inspiration;
pub mod overrides;
mod ownership;
use ownership::CampaignPaths;
pub use ownership::FoldersWithoutNotes;
mod reading;
pub mod row_count;
pub mod sides;
#[cfg(any(test, feature = "test-support"))]
pub mod work;
pub use reading::Reading;
mod fields;
use fields::Yaml;
pub use fields::{ConversionHeading, Fields};
pub mod form;
pub mod formats;
pub mod generated;
pub mod layout;
pub mod links;
pub mod list_formats;
pub mod loot;
mod markdown;
mod model;
pub mod package_names;
pub mod spell;
pub mod spell_list;
pub mod spell_rolls;
pub mod uses;
pub mod written;
pub use markdown::{DataFence, body_text, inline_text, note_events, source_events};
mod shared;
mod shared_text;
pub use shared_text::SharedText;
pub mod stat_blocks;
pub use shared::validate_with_builtin;
mod table_mapping;
pub mod yaml;

#[cfg(test)]
mod formats_tests;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "Arc<EntryData>")]
pub struct Entry(Arc<EntryData>);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryData {
    pub path: String,
    pub id: Uuid,
    pub key: Option<String>,
    pub name: String,
    pub kind: String,
    pub fields: Fields,
    pub body: SharedText,
    #[serde(skip, default = "first_line")]
    pub body_line: usize,
    pub inventory: Vec<InventoryRow>,
    pub inventory_containers: Vec<String>,
    #[serde(default)]
    pub flags: Vec<layout::Flag>,
    /// Splat wrote this note from a sheet, and the DM changed nothing above their own notes.
    #[serde(skip)]
    pub copy: bool,
}

impl From<EntryData> for Entry {
    fn from(data: EntryData) -> Self {
        Self(Arc::new(data))
    }
}

/// The same entry in memory. Equal words from another read are another entry.
impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for Entry {
    type Target = EntryData;

    fn deref(&self) -> &EntryData {
        &self.0
    }
}

impl std::ops::DerefMut for Entry {
    fn deref_mut(&mut self) -> &mut EntryData {
        Arc::make_mut(&mut self.0)
    }
}

// A saved run carries the body without the frontmatter.
fn first_line() -> usize {
    1
}

fn check_schema(fields: &Mapping) -> Result<(), String> {
    match fields.field("splat_schema").as_u64() {
        Some(2) => Ok(()),
        _ => Err("splat_schema must be 2, the format that Splat reads.".into()),
    }
}

// Saved runs contain parsed entry copies. They obey the same schema boundary as notes.
impl TryFrom<Arc<EntryData>> for Entry {
    type Error = String;

    fn try_from(data: Arc<EntryData>) -> Result<Self, String> {
        check_schema(&data.fields)?;
        let entry = Self(data);
        entry.validate_shape()?;
        Ok(entry)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryRow {
    pub key: String,
    pub item: Reference,
    pub quantity: u64,
    pub equipment: String,
    pub container: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reference {
    Id(Uuid),
    Key(String),
}
impl std::fmt::Display for Reference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Id(id) => id.fmt(f),
            Self::Key(key) => key.fmt(f),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostic {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub entries: usize,
    pub reference_only: usize,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    pub limitations: Vec<String>,
}

pub fn map<const N: usize>(items: [(&str, Value); N]) -> Value {
    Value::Mapping(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn sequence<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key]
        .as_sequence()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn string<'a>(map: &'a Mapping, name: &str) -> Result<&'a str, String> {
    map.field(name).as_str().ok_or_else(|| match map.get(name) {
        None => format!("{name} is missing in the properties. Put the line back."),
        Some(Value::Null) => format!("{name} has no value. Type it after the colon."),
        Some(_) => format!("{name} must be text. Put its value in quotes."),
    })
}
fn valid_part(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(&c))
}
fn local_key(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_lowercase) && valid_part(value)
}
pub fn resource_key(value: &str) -> bool {
    value
        .split_once(':')
        .is_some_and(|(ns, tail)| valid_part(ns) && tail.split('/').all(valid_part))
}
fn reference(value: &str) -> Result<Reference, String> {
    if let Ok(id) = Uuid::parse_str(value) {
        Ok(Reference::Id(id))
    } else if resource_key(value) {
        Ok(Reference::Key(value.into()))
    } else {
        Err(format!("Invalid entry reference: {value}"))
    }
}

/// The property that each kind has. The usual kind of a property comes first.
const KIND_FIELDS: [(&str, &str); 16] = [
    ("package", "splat_namespace"),
    ("campaign", "splat_namespace"),
    ("creature", "splat_creature"),
    ("item", "splat_item"),
    ("container", "splat_item"),
    ("spell", "splat_spell"),
    ("effect", "splat_effect"),
    ("encounter", "splat_encounter"),
    ("encounter_group", "splat_encounter_group"),
    ("world", "splat_world"),
    ("sequence", "splat_sequence"),
    ("rule", "splat_rule"),
    ("rule_group", "splat_rule_group"),
    ("strategy", "splat_strategy"),
    ("seed", "splat_seed"),
    ("reference", "splat_reference"),
];

/// The property that a note of this kind has.
pub fn required_field(kind: &str) -> Option<&'static str> {
    let mut fields = KIND_FIELDS.iter();
    fields.find(|(of, _)| *of == kind).map(|(_, field)| *field)
}

/// The kind of a note that has this property.
pub fn kind_of_field(field: &str) -> Option<&'static str> {
    let mut fields = KIND_FIELDS.iter();
    fields.find(|(_, own)| *own == field).map(|(kind, _)| *kind)
}

struct Identity {
    id: Uuid,
    name: String,
    kind: String,
    key: Option<String>,
}

fn identity(fields: &Mapping, campaign: Option<Uuid>) -> Result<Identity, String> {
    let id = Uuid::parse_str(string(fields, "splat_id")?)
        .map_err(|_| "splat_id is damaged. Put the first id back.")?;
    let name = string(fields, "splat_name")?.to_owned();
    if name.trim().is_empty() {
        return Err("splat_name is empty. Type the name after it.".into());
    }
    let kind = string(fields, "splat_kind")?.to_owned();
    if required_field(&kind).is_none() {
        let right = if Some(id) == campaign {
            "campaign".to_owned()
        } else {
            kind.to_ascii_lowercase()
        };
        if required_field(&right).is_some() {
            return Err(format!("Change splat_kind from “{kind}” to “{right}”."));
        }
        return Err(format!(
            "Splat knows no kind “{kind}”. Correct splat_kind, for example to creature or item."
        ));
    }
    let key = match fields.get("splat_key") {
        Some(v) => {
            let k = v
                .as_str()
                .ok_or("splat_key must be text. Put its value in quotes.")?;
            if !resource_key(k) {
                return Err("splat_key is not valid. Write it as in my_package:goblin, or take the line out.".into());
            }
            Some(k.into())
        }
        None => None,
    };
    Ok(Identity {
        id,
        name,
        kind,
        key,
    })
}

struct Front<'a> {
    text: std::borrow::Cow<'a, str>,
    fields: Mapping,
    end: usize,
}

fn front(text: &str) -> Result<Front<'_>, String> {
    let text = crate::normalise_line_endings(text.strip_prefix('\u{feff}').unwrap_or(text));
    let rest = text
        .strip_prefix("---\n")
        .ok_or("This file must start with --- and its properties. Put them back at the top.")?;
    let end = rest
        .find("\n---\n")
        .or_else(|| rest.strip_suffix("\n---").map(str::len))
        .ok_or(
            "The properties at the top of this file do not end. Put a line of --- after them.",
        )?;
    // With the line end of the last property: a text has the same value there as in the middle.
    let value: Value = serde_yaml_ng::from_str(&rest[..=end])
        .map_err(|e| format!("Splat cannot read the properties: {e}"))?;
    let Value::Mapping(fields) = value else {
        return Err("The properties must be names with values, as in splat_name: Goblin.".into());
    };
    Ok(Front { text, fields, end })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileId {
    Id(Uuid),
    NoId,
    Unreadable(Option<Uuid>),
}

impl FileId {
    pub fn named(self) -> Option<Uuid> {
        match self {
            Self::Id(id) | Self::Unreadable(Some(id)) => Some(id),
            Self::NoId | Self::Unreadable(None) => None,
        }
    }

    pub fn whole(self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(id),
            Self::NoId | Self::Unreadable(_) => None,
        }
    }
}

/// The id that a note of any kind claims: an entry, or a session.
pub fn claimed_id(text: &str) -> Option<Uuid> {
    let mut fields = ["splat_id", "session_id"].into_iter();
    fields.find_map(|field| id_in(text, field).named())
}

pub fn file_id(text: &str) -> FileId {
    id_in(text, "splat_id")
}

fn id_in(text: &str, field: &str) -> FileId {
    let id = |raw: &str| Uuid::parse_str(raw.trim()).ok().filter(|id| !id.is_nil());
    if let Ok(front) = front(text) {
        return match front.fields.get(field) {
            None => FileId::NoId,
            Some(value) => value
                .as_str()
                .and_then(id)
                .map_or(FileId::Unreadable(None), FileId::Id),
        };
    }
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some("---") {
        return FileId::NoId;
    }
    let named = lines
        .take_while(|line| line.trim() != "---")
        .find_map(|line| line.strip_prefix(field)?.strip_prefix(':'))
        .and_then(|raw| match serde_yaml_ng::from_str::<Value>(raw) {
            Ok(Value::String(raw)) => id(&raw),
            _ => None,
        });
    FileId::Unreadable(named)
}

#[derive(Debug, Clone)]
pub struct Failed {
    pub message: String,
    pub known: Option<Box<Entry>>,
}

impl Failed {
    fn unknown(message: String) -> Self {
        Self {
            message,
            known: None,
        }
    }
}

impl Entry {
    pub fn stat(&self, key: &str) -> Option<i64> {
        self.fields.stat(key)
    }

    /// The body as a reader shows it. What gives a number to a roll or a counter reads this.
    pub fn shown_body(&self) -> std::borrow::Cow<'_, str> {
        written::shown(&self.body)
    }

    pub fn parse(path: &str, text: &str) -> Result<Self, String> {
        Self::parse_in_campaign(path, text, None)
    }

    /// An expected campaign ID can give better advice. It never makes an invalid entry valid.
    pub fn parse_in_campaign(
        path: &str,
        text: &str,
        campaign: Option<Uuid>,
    ) -> Result<Self, String> {
        Self::read_text(path, text, None, campaign).map_err(|failed| failed.message)
    }

    pub fn read(path: &str, text: &str) -> Result<Self, Failed> {
        Self::read_text(path, text, None, None)
    }

    fn parse_embedded(path: &str, text: &'static str) -> Result<Self, String> {
        let source = SharedText::embedded(text);
        Self::read_text(path, text, Some(&source), None).map_err(|failed| failed.message)
    }

    fn read_text(
        path: &str,
        text: &str,
        source: Option<&SharedText>,
        campaign: Option<Uuid>,
    ) -> Result<Self, Failed> {
        #[cfg(any(test, feature = "test-support"))]
        work::entry_work(work::EntryWork::Parse);
        let Front {
            text,
            mut fields,
            end,
        } = front(text).map_err(Failed::unknown)?;
        let rest = &text["---\n".len()..];
        check_schema(&fields).map_err(Failed::unknown)?;
        let Identity {
            id,
            name,
            kind,
            key,
        } = identity(&fields, campaign).map_err(Failed::unknown)?;
        let body = rest.get(end + 5..).unwrap_or("");
        let tables = stat_blocks::owns(
            &kind,
            fields.contains_key("splat_character") || body.contains("path=splat_payload"),
        );
        let clean;
        let source_body = if tables {
            clean = stat_blocks::without_marked_stats(body, &kind);
            &clean
        } else {
            body
        };
        let (inventory, inventory_containers) =
            markdown::read(source_body, &mut fields).map_err(Failed::unknown)?;
        let mut flags = formats::read(&text, &mut fields);
        if kind == "spell" && flags.is_empty() && spell::description_section(body).is_none() {
            flags.push(layout::Flag::new(
                1,
                "Add a Description heading after the Spell table.".into(),
            ));
        }
        let copy = fields.contains_key("splat_external") && generated::parts(&text).intact;
        let entry = Self::from(EntryData {
            path: path.into(),
            id,
            key,
            name,
            kind,
            copy,
            fields: fields.into(),
            body_line: text[..text.len() - body.len()]
                .bytes()
                .filter(|b| *b == b'\n')
                .count()
                + 1,
            body: match source {
                Some(source) if matches!(&text, std::borrow::Cow::Borrowed(_)) => {
                    source.suffix(body.len())
                }
                _ => body.into(),
            },
            inventory,
            inventory_containers,
            flags,
        });
        // Every field is read: a fault from here on leaves the note's facts known.
        match entry.validate() {
            Ok(()) => Ok(entry),
            Err(message) => Err(Failed {
                message,
                known: entry.whole().then(|| Box::new(entry)),
            }),
        }
    }
    fn validate(&self) -> Result<(), String> {
        self.validate_shape()?;
        self.reading()?;
        character::validate(self)?;
        definitions::conversion(self)?;
        Ok(())
    }
    fn whole(&self) -> bool {
        self.flags.is_empty()
            && self.kind != "campaign"
            && matches!(required_references(self), Requirements::Known(references)
                if references
                    .iter()
                    .all(|reference| matches!(reference, Reference::Id(_))))
    }
    pub fn reference_metadata(&self) -> Option<&Mapping> {
        self.fields.field("splat_reference").as_mapping()
    }
    pub fn category(&self) -> &str {
        // A feat, a species, a background and a class feature are rules with a category.
        let rule = || self.fields.get("splat_rule")?.get("category");
        self.reference_metadata()
            .and_then(|m| m.get("category"))
            .or_else(rule)
            .and_then(Value::as_str)
            .unwrap_or(&self.kind)
    }
    fn validate_shape(&self) -> Result<(), String> {
        if let Some(name) = required_field(&self.kind) {
            let value = self
                .fields
                .get(name)
                .ok_or_else(|| format!("Missing {name}"))?;
            if name == "splat_namespace" {
                let ns = value.as_str().ok_or("splat_namespace must be a string")?;
                if !resource_key(&format!("{ns}:entry")) {
                    return Err("Invalid namespace".into());
                }
            } else if !value.is_mapping() {
                return Err(format!("{name} must be a mapping"));
            }
        }
        if self.kind == "encounter"
            && let Some(roster) = self.fields.field("splat_encounter")["roster"].as_sequence()
        {
            for slot in roster {
                let Some(block) = slot.get("overrides") else {
                    continue;
                };
                let key = slot["key"].as_str().unwrap_or("A slot");
                let block = block
                    .as_mapping()
                    .ok_or_else(|| format!("{key}: overrides must be a mapping."))?;
                overrides::Overrides::parse(block).map_err(|e| format!("{key}: {e}"))?;
            }
        }
        if self.kind == "reference" {
            let meta = self
                .reference_metadata()
                .ok_or("splat_reference must be a mapping")?;
            string(meta, "source")?;
            string(meta, "category")?;
            if meta.field("executable").as_bool() != Some(false) {
                return Err("Reference notes must explicitly be non-executable".into());
            }
        }
        for row in &self.inventory {
            let inside_container = row.container.is_some() || self.kind == "container";
            if inside_container && row.equipment != "stored" {
                return Err(format!(
                    "Contained inventory row {} must be stored",
                    row.key
                ));
            }
            if self.kind == "creature" && !inside_container && row.equipment == "stored" {
                return Err(format!(
                    "Root creature inventory row {} cannot be stored",
                    row.key
                ));
            }
        }
        if let Some(stats) = self.fields.get("splat_stats") {
            for (key, value) in stats.as_mapping().ok_or("splat_stats must be a mapping")? {
                let stat = value
                    .as_mapping()
                    .ok_or("Stat definition must be a mapping")?;
                if stat.contains_key("value") == stat.contains_key("derive") {
                    return Err(format!("Stat {key:?} requires exactly one of value/derive"));
                }
            }
        }
        if let Some(resources) = self.fields.get("splat_resources") {
            for (key, value) in resources
                .as_mapping()
                .ok_or("splat_resources must be a mapping")?
            {
                let key = key.as_str().ok_or("Pool key must be string")?;
                if !local_key(key) {
                    return Err(format!("Invalid pool key {key}"));
                }
                let pool = value.as_mapping().ok_or("Pool must be a mapping")?;
                let max = pool.get("max").ok_or("Pool requires max")?;
                if !max.is_mapping() && max.as_u64().is_none() {
                    return Err(format!("Invalid pool maximum {key}"));
                }
                if let Some(max) = max.as_u64()
                    && let Some(initial) = pool.get("initial")
                    && initial.as_u64().is_none_or(|i| i > max)
                {
                    return Err(format!("Invalid initial pool amount {key}"));
                }
            }
        }
        for name in ["splat_actions", "splat_effects", "splat_budgets"] {
            if let Some(value) = self.fields.get(name) {
                for key in value
                    .as_mapping()
                    .ok_or_else(|| format!("{name} must be a mapping"))?
                    .keys()
                {
                    if !key.as_str().is_some_and(local_key) {
                        return Err(format!("Invalid local key in {name}"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn references(value: &Value, out: &mut Vec<Reference>) -> Result<(), String> {
    match value {
        Value::Mapping(map) => {
            if !map.is_empty()
                && map
                    .keys()
                    .all(|k| matches!(k.as_str(), Some("id" | "key" | "link")))
            {
                let target = match (map.get("id"), map.get("key")) {
                    (Some(_), Some(_)) => return Err("Reference has both id and key".into()),
                    (Some(id), None) => Reference::Id(
                        Uuid::parse_str(id.as_str().ok_or("Reference id must be string")?)
                            .map_err(|_| "Invalid reference UUID")?,
                    ),
                    (None, Some(key)) => {
                        reference(key.as_str().ok_or("Reference key must be string")?)?
                    }
                    _ => return Err("Reference requires id or key".into()),
                };
                out.push(target);
                if map.get("link").is_some_and(|v| !v.is_string()) {
                    return Err("Reference link must be string".into());
                }
                return Ok(());
            }
            for v in map.values() {
                references(v, out)?
            }
        }
        Value::Sequence(seq) => {
            for v in seq {
                references(v, out)?
            }
        }
        _ => (),
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub enum Requirements {
    Known(Vec<Reference>),
    Unknown(String),
}

impl Requirements {
    pub fn or_stop(self) -> Result<Vec<Reference>, String> {
        match self {
            Self::Known(references) => Ok(references),
            Self::Unknown(reason) => Err(reason),
        }
    }
}

fn unread_requires(entry: &Entry) -> Option<&layout::Flag> {
    let unread = layout::FlagKind::Unread(layout::Field::Requires);
    entry.flags.iter().find(|flag| flag.kind == unread)
}

pub fn required_references(entry: &Entry) -> Requirements {
    if let Some(flag) = unread_requires(entry) {
        return Requirements::Unknown(format!("{}: {}", entry.path, flag.message));
    }
    match field_references(&entry.fields) {
        Ok(mut result) => {
            result.extend(entry.inventory.iter().map(|row| row.item.clone()));
            Requirements::Known(result)
        }
        Err(reason) => Requirements::Unknown(reason),
    }
}

fn field_references(fields: &Mapping) -> Result<Vec<Reference>, String> {
    if let Some(raw) = fields
        .field("splat_requires")
        .as_sequence()
        .and_then(|values| values.iter().find_map(Value::as_str))
    {
        return Err(format!("Requirement {raw} needs a catalogue match"));
    }
    let mut result = Vec::new();
    for (_, value) in fields.iter().filter(|(key, _)| {
        key.as_str().is_some_and(|key| {
            key.starts_with("splat_")
                && ![
                    "splat_optional",
                    "splat_origin",
                    "splat_sources",
                    "splat_reading",
                    "splat_conversion",
                    "splat_contracts",
                    "splat_packages",
                ]
                .contains(&key)
        })
    }) {
        // The fields are named splat_*, so the top level is never a reference itself.
        references(value, &mut result)?;
    }
    Ok(result)
}

impl Report {
    fn error(&mut self, entry: &Entry, message: String) {
        self.errors.push(Diagnostic {
            path: entry.path.clone(),
            message,
        });
    }
}

pub fn validate(entries: &[Entry]) -> Report {
    validate_all(&entries.iter().collect::<Vec<_>>())
}

pub fn validate_all(entries: &[&Entry]) -> Report {
    let mut report = Report {
        entries: entries.len(),
        reference_only: entries.iter().filter(|e| e.kind == "reference").count(),
        ..Report::default()
    };
    let mut ids = BTreeMap::new();
    let mut keys = BTreeMap::new();
    let mut namespaces = BTreeSet::new();
    for &e in entries {
        let later_id = ids.insert(e.id, e).is_some();
        let later_key = e
            .key
            .as_ref()
            .is_some_and(|key| keys.insert(key.clone(), e).is_some());
        validate_identity(e, later_id, later_key, &mut report);
        if matches!(e.kind.as_str(), "package" | "campaign") {
            match e.fields.field("splat_namespace").as_str() {
                Some(ns) if namespaces.insert(ns) => {}
                Some(ns) => report.error(e, format!("Duplicate namespace {ns}")),
                None => report.error(e, "splat_namespace must be a string".into()),
            }
        }
    }
    let resolve = |r: &Reference| match r {
        Reference::Id(id) => ids.get(id).copied(),
        Reference::Key(k) => keys.get(k).copied(),
    };
    validate_contents(entries, resolve, &mut report);
    report.limitations.push("Read-only structural/reference validation. Nested mechanics, ownership, rule selection, and runtime semantics are not fully validated. This structural check does not compile or execute mechanics.".into());
    report
}

pub fn validate_identity(entry: &Entry, later_id: bool, later_key: bool, report: &mut Report) {
    if later_id {
        report.error(entry, format!("Duplicate UUID {}", entry.id));
    }
    if later_key && let Some(key) = &entry.key {
        report.error(entry, format!("Duplicate key {key}"));
    }
}

pub fn validate_contents<'a>(
    entries: &[&Entry],
    resolve: impl Fn(&Reference) -> Option<&'a Entry>,
    report: &mut Report,
) {
    let has_containment = |entry: &Entry| {
        entry
            .fields
            .field("splat_item")
            .get("containment")
            .is_some()
    };
    let setup_item = |setup: &Entry| {
        let mut items = Vec::new();
        references(setup.fields.get("splat_item")?, &mut items).ok()?;
        match items.as_slice() {
            [item] => resolve(item),
            _ => None,
        }
    };
    for &e in entries {
        let mut error = |message| report.error(e, message);
        let mut targets = vec![];
        for (key, value) in e.fields.iter() {
            let Some(name) = key.as_str().and_then(|s| s.strip_prefix("splat_")) else {
                continue;
            };
            let result = match name {
                "reading" => continue,
                "origin" | "optional" => references(value, &mut vec![]),
                _ => references(value, &mut targets),
            };
            if let Err(msg) = result {
                error(msg);
            }
        }
        for r in targets
            .iter()
            .chain(e.inventory.iter().map(|row| &row.item))
        {
            if resolve(r).is_none() {
                error(format!("Unresolved reference {r:?}"))
            }
        }
        if e.kind == "encounter_group"
            && let Ok(group) = encounter_group::EncounterGroup::of(e)
        {
            for member in &group.members {
                if resolve(member).is_some_and(|entry| entry.kind != "creature") {
                    error(format!("{member} must reference a creature entry"));
                }
            }
            if let Some(owner) = group.encounter
                && resolve(&Reference::Id(owner)).is_some_and(|entry| entry.kind != "encounter")
            {
                error(format!(
                    "A group’s encounter {owner} must reference an encounter entry"
                ));
            }
        }
        let sheet = e.fields.field("splat_character");
        if let Some(spells) = sheet["spells"].as_mapping() {
            for spell in spells.values() {
                if let Some(id) = spell["entry"]["id"]
                    .as_str()
                    .and_then(|s| Uuid::parse_str(s).ok())
                    && resolve(&Reference::Id(id)).is_some_and(|e| e.kind != "spell")
                {
                    let name = spell["name"].as_str().unwrap_or("Spell");
                    error(format!("{name} must reference a spell entry"));
                }
            }
        }
        let containers: std::collections::HashSet<_> = e.inventory_containers.iter().collect();
        for row in &e.inventory {
            if let Some(item) = resolve(&row.item) {
                if !["item", "container"].contains(&item.kind.as_str()) {
                    error(format!(
                        "Inventory {} must reference item or container",
                        row.key
                    ))
                }
                if item.kind == "container" && row.quantity != 1 {
                    error("Container setup placements require quantity one".into())
                }
                if containers.contains(&row.key) {
                    if row.quantity != 1 {
                        error("Populated containers require quantity one".into())
                    }
                    if item.kind == "container" {
                        error("Referenced setup and local contents cannot merge".into())
                    }
                    if !has_containment(item) {
                        error(format!("{} is not a container item", row.key))
                    }
                }
            }
        }
        let Some(details) = e.fields.get("splat_inventory_details") else {
            continue;
        };
        let Some(details) = details.as_mapping() else {
            error("splat_inventory_details must be a mapping".into());
            continue;
        };
        let by_key: HashMap<_, _> = e.inventory.iter().map(|r| (r.key.as_str(), r)).collect();
        for (key, detail) in details {
            let Some(row) = key.as_str().and_then(|key| by_key.get(key)) else {
                error(format!("Inventory details name unknown row {key:?}"));
                continue;
            };
            let Some(detail) = detail.as_mapping() else {
                error("Inventory details must be a mapping".into());
                continue;
            };
            let Some(resources) = detail.get("resources") else {
                continue;
            };
            let Some(resources) = resources.as_mapping() else {
                error("Item resource amounts must be a mapping".into());
                continue;
            };
            if row.quantity != 1 {
                error(format!(
                    "Per-item resources require quantity one: {}",
                    row.key
                ));
            }
            let Some(mut item) = resolve(&row.item) else {
                continue;
            };
            if item.kind == "container" {
                let Some(definition) = setup_item(item) else {
                    continue;
                };
                item = definition;
            }
            let pools = item.fields.field("splat_resources").as_mapping();
            for (pool, amount) in resources {
                let definition = pools.and_then(|m| m.get(pool)).and_then(Value::as_mapping);
                let Some(definition) = definition else {
                    error(format!("Unknown item pool {}.{pool:?}", row.key));
                    continue;
                };
                let max = definition.field("max").as_u64();
                if amount
                    .as_u64()
                    .is_none_or(|amount| max.is_some_and(|max| amount > max))
                {
                    error(format!("Invalid item pool amount {}.{pool:?}", row.key));
                }
            }
        }
    }
    // Setup contents may reference another setup; detect cycles across notes.
    fn setup_cycle<'a>(
        entry: &Entry,
        resolve: &impl Fn(&Reference) -> Option<&'a Entry>,
        cycles: &mut HashMap<Uuid, bool>,
    ) -> bool {
        if let Some(cyclic) = cycles.get(&entry.id) {
            return *cyclic;
        }
        // Reaching an active setup a second time closes a cycle.
        cycles.insert(entry.id, true);
        let cyclic = entry.inventory.iter().any(|row| {
            resolve(&row.item).is_some_and(|target| {
                target.kind == "container" && setup_cycle(target, resolve, cycles)
            })
        });
        cycles.insert(entry.id, cyclic);
        cyclic
    }
    let mut cycles = HashMap::new();
    for entry in entries.iter().filter(|e| e.kind == "container") {
        if setup_cycle(entry, &resolve, &mut cycles) {
            report.error(entry, "Container setup reference cycle".into());
        }
        if setup_item(entry).is_none_or(|e| e.kind != "item" || !has_containment(e)) {
            report.error(
                entry,
                "Container setup must reference one item with containment".into(),
            );
        }
    }
    static EXTRA: std::sync::LazyLock<BTreeSet<&str>> = std::sync::LazyLock::new(|| {
        "actions attack_bindings attack_options budgets character contracts conversion
         dndbeyond_campaign_id dndbeyond_campaign_name dndbeyond_ids effects external forms
         health hit_dice import import_form import_moves import_routes in_play initial
         inventory_details languages limits members old_names optional packages parameters party
         placement proficiencies reading relationships requires requires_mechanics resources
         rule_choices run_settings senses stat_policy stats traits"
            .split_ascii_whitespace()
            .collect()
    });
    for entry in entries {
        if entry.kind == "campaign"
            && let Err(message) = formats::fallback_party(&entry.fields)
        {
            report.warnings.push(Diagnostic {
                path: entry.path.clone(),
                message,
            });
        }
        for key in entry.fields.keys().filter_map(Value::as_str) {
            if entry.kind == "campaign" && formats::campaign_setting_key(key) == Some(key) {
                continue;
            }
            if let Some(field) = key.strip_prefix("splat_")
                && !IDENTITY_FIELDS.contains(&key)
                && !EXTRA.contains(field)
                && required_field(field) != Some(key)
                && field != "namespace"
            {
                report.warnings.push(Diagnostic{path:entry.path.clone(),message:format!("Unknown field {key} preserved; structured editing and execution are unavailable")});
            }
        }
    }
}

fn inline_value(line: &str, value: &Value) -> Option<String> {
    let (name, raw) = line.split_once(':')?;
    if raw.trim_start().starts_with(['|', '>']) {
        return None;
    }
    let encoded = yaml::words(value).ok()?;
    let encoded = encoded.trim_end();
    if encoded.contains('\n') {
        return None;
    }
    // The words after the colon are no YAML alone when they start with a tab.
    if raw.contains('#') && serde_yaml_ng::from_str::<Value>(line).is_err() {
        return None;
    }
    let comment = yaml::comments(line).first().map_or(0, |at| at.len());
    let old = &raw[..raw.len() - comment];
    let start = old.len() - old.trim_start().len();
    let end = old.trim_end().len().max(start);
    let pad = if raw.is_empty() { " " } else { &raw[..start] };
    let gap = if raw[end..].starts_with('#') { " " } else { "" };
    Some(format!("{name}:{pad}{encoded}{gap}{}", &raw[end..]))
}

/// The key that a line of front matter starts, plain or in quotes.
pub fn line_key(line: &str) -> Option<String> {
    if line.starts_with([' ', '\t', '#', '-']) {
        return None;
    }
    match serde_yaml_ng::from_str(line.split_once(':')?.0) {
        Ok(Value::String(key)) => Some(key),
        _ => None,
    }
}

/// True for a line that can belong to the key above it. A `]` can end a list over several lines.
pub fn below_key(line: &str) -> bool {
    line.is_empty() || line.starts_with([' ', '\t', '-', '#', ']', '}'])
}

/// The lines of a list, from its key to its last row, as `patch_fields` finds them.
pub fn list_lines(lines: &[&str], key: &str) -> Option<std::ops::Range<usize>> {
    let is_key = |line: &&str| line_key(line).as_deref() == Some(key);
    let start = lines.iter().position(is_key)?;
    let below = lines[start + 1..].iter();
    let below = below.take_while(|line| below_key(line) && **line != "---");
    let len = below.count();
    Some(start..start + yaml::value_lines(&lines[start..=start + len]))
}

pub fn patch_fields(text: &str, changes: &[(&str, Option<Value>)]) -> Result<String, String> {
    use std::borrow::Cow;
    let text = crate::normalise_line_endings(text);
    let raw = text.trim_start_matches('\u{feff}');
    let prefix = &text[..text.len() - raw.len()];
    let raw = raw.strip_prefix("---\n").ok_or("Missing frontmatter")?;
    let (front, _) = raw.split_once("\n---").ok_or("Missing frontmatter end")?;
    // The last property has its line end too, so its text stays the same when another one goes.
    let read = |front: &str| serde_yaml_ng::from_str::<Value>(&format!("{front}\n"));
    let original = read(front).map_err(|e| e.to_string())?;
    let source = original
        .as_mapping()
        .ok_or("Frontmatter must be a mapping")?;
    let mut expected = source.clone();
    let mut lines: Vec<_> = front
        .split('\n')
        .map(|line| Some(Cow::Borrowed(line)))
        .collect();
    let mut positions = HashMap::new();
    let mut append = Vec::new();
    for (i, line) in front.split('\n').enumerate() {
        if let Some(key) = line_key(line) {
            positions
                .entry(key)
                .and_modify(|at| *at = None)
                .or_insert(Some((i, line)));
        }
    }
    let simple = |v: &Value| !v.is_mapping() && !v.is_sequence();
    for &(key, ref value) in changes {
        let encoded = if let Some(v) = value {
            expected.insert(key.into(), v.clone());
            let yaml = yaml::words(&map([(key, v.clone())]))?;
            Some(Cow::Owned(yaml.trim_end().to_owned()))
        } else {
            expected.remove(key);
            None
        };
        let Some(before) = source.get(key) else {
            append.extend(encoded);
            continue;
        };
        let Some(&Some((i, line))) = positions.get(key) else {
            return Err(format!(
                "Cannot safely edit {key}. Use a plain, unquoted top-level field in Markdown first."
            ));
        };
        let below = lines[i + 1..].iter();
        let below = below.take_while(|slot| slot.as_deref().is_some_and(below_key));
        let below = below.count();
        let under: Vec<&str> = lines[i..=i + below]
            .iter()
            .flatten()
            .map(|l| &**l)
            .collect();
        let end = i + yaml::value_lines(&under).max(1);
        if value.as_ref() == Some(before) && under.iter().any(|line| line.contains('#')) {
            continue;
        }
        if end == i + 1
            && let Some(v) = value
            && simple(v)
            && simple(before)
            && let Some(patched) = inline_value(line, v)
        {
            lines[i] = Some(Cow::Owned(patched));
            continue;
        }
        let block = under[..end - i].iter().flat_map(|line| [*line, "\n"]);
        let block: String = block.collect();
        let new = value.as_ref().map(|value| map([(key, value.clone())]));
        if let Some(edited) = yaml::edit(key, &block, &new.unwrap_or(Value::Null))? {
            let words = yaml::text(&block, &edited);
            lines[i..end].fill(None);
            lines[i] = words
                .strip_suffix('\n')
                .map(|words| Cow::Owned(words.to_owned()));
            continue;
        }
        lines[i..end].fill(None);
        lines[i] = encoded;
    }
    if front == "{}" && !append.is_empty() {
        lines.clear();
    }
    let mut output = format!("{prefix}---\n");
    for line in lines.into_iter().flatten().chain(append) {
        output.push_str(&line);
        output.push('\n');
    }
    output.push_str(&raw[front.len() + 1..]);
    let (next, _) = output[prefix.len() + 4..]
        .split_once("\n---")
        .ok_or("Missing frontmatter end")?;
    if read(next).map_err(|e| e.to_string())? != Value::Mapping(expected) {
        return Err("Edit changed another property. The file was kept.".into());
    }
    let keys: Vec<_> = changes.iter().map(|(key, _)| *key).collect();
    yaml::kept(&keys.join(", "), front, next)?;
    Ok(output)
}

pub fn read_directory(root: &Path) -> Result<(Vec<Entry>, Vec<Diagnostic>), String> {
    read_folder(root).map(|folder| (folder.entries.clone(), folder.errors.clone()))
}

#[derive(Debug)]
pub struct Folder {
    pub expected_campaign: Option<Uuid>,
    pub other_campaigns: Arc<OtherCampaigns>,
    texts: Vec<(String, Text, bool)>,
    // If a save found different owners, reuse individual notes only.
    walked: Option<Vec<Diagnostic>>,
    by_path: HashMap<String, usize>,
    pub entries: Vec<Entry>,
    pub errors: Vec<Diagnostic>,
    broken: std::collections::BTreeMap<String, Entry>,
    generation: u64,
    uses: Vec<Arc<[uses::UseTarget]>>,
    users: HashMap<uses::UseTarget, Vec<usize>>,
    saved_rosters: HashMap<Uuid, Vec<usize>>,
    entry_at: HashMap<String, usize>,
}

/// A file that can change who owns its folder before the next campaign read.
pub fn another_campaign(owner: Uuid, path: &str, text: &str) -> bool {
    Manifest::read(path, text, None).is_some_and(|claim| claim != Manifest::Owner(owner))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manifest {
    Owner(Uuid),
    Unknown,
}

impl Manifest {
    fn of(entry: &Entry) -> Option<Self> {
        (entry.kind == "campaign").then_some(Self::Owner(entry.id))
    }

    fn at_path(entry: &Entry) -> Option<(PathBuf, Self)> {
        Self::of(entry).map(|claim| (PathBuf::from(&entry.path), claim))
    }

    fn read(path: &str, text: &str, last: Option<Self>) -> Option<Self> {
        if last.is_none() && !text.contains("campaign") {
            return None;
        }
        match splat_fields(text) {
            Ok(false) => Self::plain(text, last),
            Ok(true) => match Entry::parse(path, text) {
                Ok(entry) => Self::of(&entry),
                Err(_) => Self::damaged(text, last),
            },
            Err(_) => Self::damaged(text, last),
        }
    }

    // A damaged opening line can make a manifest look like plain Markdown.
    // White space still lets us read its ID on a first load. For other
    // damage, keep a known claim until the identifying lines are gone.
    fn plain(text: &str, last: Option<Self>) -> Option<Self> {
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if text.starts_with("---") && text.contains("splat_kind:") {
            return Self::damaged(text, last);
        }
        last.filter(|_| {
            text.is_empty()
                || (text.starts_with("---") && !text.contains("\n---"))
                || text
                    .lines()
                    .any(|line| line.starts_with("splat_id:") || line.starts_with("splat_kind:"))
        })
    }

    fn kind_matches(text: &str, matches: impl Fn(&str) -> bool) -> bool {
        if let Ok(front) = front(text) {
            let kind = front.fields.field("splat_kind");
            return kind.as_str().is_some_and(matches);
        }
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        if lines.next().map(str::trim) != Some("---") {
            return false;
        }
        lines
            .take_while(|line| line.trim() != "---")
            .filter_map(|line| line.strip_prefix("splat_kind:"))
            .any(|value| serde_yaml_ng::from_str::<String>(value).is_ok_and(|kind| matches(&kind)))
    }

    // The file can still identify a campaign even when another field is broken.
    fn damaged(text: &str, last: Option<Self>) -> Option<Self> {
        if !Self::kind_matches(text, |kind| kind == "campaign") {
            return last;
        }
        Some(
            file_id(text)
                .named()
                .map(Self::Owner)
                .or(last)
                .unwrap_or(Self::Unknown),
        )
    }
}

/// A second campaign keeps its own notes. In a campaign, another manifest at
/// the root or a copy with the same ID does not take over the rest of the folder.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OtherCampaigns {
    pub files: BTreeSet<String>,
    folders: BTreeMap<PathBuf, PathBuf>,
    wrong_root: Option<String>,
    manifests: BTreeMap<PathBuf, Manifest>,
}

impl OtherCampaigns {
    fn from_manifests(manifests: BTreeMap<PathBuf, Manifest>, id: Option<Uuid>) -> Self {
        // A registered package has no campaign of its own, even at its root.
        let allowed = id.map(Manifest::Owner);
        let mut other = Self {
            manifests,
            ..Self::default()
        };
        // A backup farther down the tree cannot speak for the root or its parents.
        let own = other
            .manifests
            .iter()
            .filter(|(_, owner)| Some(**owner) == allowed)
            .filter_map(|(path, _)| path.parent())
            .min_by_key(|folder| folder.components().count());
        for (path, &owner) in &other.manifests {
            if Some(owner) == allowed {
                continue;
            }
            let parent = path.parent().unwrap_or(Path::new(""));
            if id.is_none() || !parent.as_os_str().is_empty() {
                if own != Some(parent) {
                    other.folders.insert(parent.to_owned(), path.clone());
                }
            } else if owner == Manifest::Unknown {
                // The open campaign's own broken manifest can still be repaired.
                continue;
            } else if own != Some(parent) {
                other.wrong_root = Some(path.display().to_string());
                continue;
            }
            other.files.insert(path.display().to_string());
        }
        other
    }

    pub fn unidentified(&self, file: impl AsRef<Path>) -> bool {
        self.manifests.get(file.as_ref()) == Some(&Manifest::Unknown)
    }

    /// A hidden campaign file could still belong to the open campaign.
    pub fn unidentified_file(&self) -> Option<&str> {
        self.files
            .iter()
            .map(String::as_str)
            .find(|file| self.unidentified(file))
    }

    /// Check the actual destination, including a default path when no note was found.
    pub fn check_destination(&self, relative: impl AsRef<Path>) -> Result<(), String> {
        let path = relative.as_ref();
        let distinct = |file: &Path| !path.as_os_str().is_empty() && file != path;
        let file = match (self.wrong_root.as_deref(), self.owner_file(path)) {
            (_, Some(file)) if self.unidentified(file) => {
                return Err(if distinct(file) {
                    format!(
                        "Check the campaign ID in {} before changing {}.",
                        file.display(),
                        path.display()
                    )
                } else {
                    format!("Check the campaign ID in {}.", file.display())
                });
            }
            (Some(root), _) => Path::new(root),
            (None, Some(file)) if distinct(file) => {
                return Err(format!(
                    "The path {} belongs to another campaign. Check {}.",
                    path.display(),
                    file.display()
                ));
            }
            (None, Some(file)) => file,
            (None, None) => return Ok(()),
        };
        Err(format!(
            "{} belongs to another campaign. Check the campaign folder.",
            file.display()
        ))
    }

    pub fn contains(&self, path: impl AsRef<Path>) -> bool {
        self.owner_file(path.as_ref()).is_some()
    }

    fn owner_file(&self, path: &Path) -> Option<&Path> {
        if self.files.is_empty() {
            return None;
        }
        path.ancestors()
            .find_map(|p| self.folders.get(p))
            .map(PathBuf::as_path)
            .or_else(|| self.files.get(path.to_str()?).map(Path::new))
    }
}

#[derive(Debug, PartialEq, Clone)]
enum Text {
    Kept(Arc<str>),
    /// A note without Splat fields: the digest and the length of its text, and its properties.
    Plain(u64, usize, Option<Arc<str>>),
}

impl Text {
    fn plain(text: &str) -> Self {
        use std::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        hasher.write(text.as_bytes());
        let read = crate::normalise_line_endings(text.trim_start_matches('\u{feff}'));
        let front = crate::split_note(&read).map(|(front, _)| Arc::from(front));
        Self::Plain(hasher.finish(), text.len(), front)
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Kept(text) => Some(text),
            Self::Plain(..) => None,
        }
    }
}

/// Absolute paths let a check of a parent folder protect a copy chosen later.
#[derive(Default)]
pub struct SeenCampaigns(BTreeMap<PathBuf, Manifest>);

impl SeenCampaigns {
    /// Remember all campaigns, even when finding more than one stops Add.
    pub fn read(&mut self, root: &Path) -> Result<Arc<Folder>, String> {
        let folder = read_folder(root)?;
        self.remember(root, &folder.other_campaigns);
        Ok(folder)
    }

    fn remember(&mut self, root: &Path, known: &OtherCampaigns) {
        self.0.extend(
            known
                .manifests
                .iter()
                .map(|(path, &claim)| (root.join(path), claim)),
        );
    }

    pub fn extend(&mut self, found: Self) {
        self.0.extend(found.0);
    }

    /// Recheck only the files inside the copy. Allow just its own campaign.
    pub fn check_copy(&mut self, chosen: &Path, copy: &Path, manifest: &str) -> Result<(), String> {
        let subfolder = copy
            .strip_prefix(chosen)
            .map_err(|_| "Check the copied folder again.")?;
        let found = self
            .0
            .iter()
            .filter_map(|(path, &claim)| Some((path.strip_prefix(copy).ok()?.to_owned(), claim)));
        let known = checked_campaigns(copy, found.collect(), None)?;
        self.0.retain(|path, _| !path.starts_with(copy));
        self.remember(copy, &known);
        if let Some(file) = known.files.iter().find(|file| *file != manifest) {
            return Err(format!(
                "Check {}. Move the other campaign out of the copy, then try again.",
                subfolder.join(file).display()
            ));
        }
        Ok(())
    }
}

fn checked_campaigns(
    root: &Path,
    found: BTreeMap<PathBuf, Manifest>,
    target: Option<&Path>,
) -> Result<Arc<OtherCampaigns>, String> {
    let slot = folder_slot(root, None);
    let mut paths = slot.paths.lock().unwrap_or_else(|e| e.into_inner());
    let writer = paths.get_or_insert_with(|| CampaignPaths::cold(root));
    // A cached read may predate this writer. Keep both the campaigns in
    // that read and those it can no longer parse. Check for real removals.
    writer.discovered(found);
    let known = writer.other.clone();
    let owners = known.manifests.keys().filter_map(|path| path.parent());
    let target = target.into_iter().flat_map(|path| path.ancestors().skip(1));
    writer
        .refresh(None, owners.chain(target), false)
        .map(|owners| owners.expect("discovery uses file stamps without a watch"))
}

impl Folder {
    /// Discovery includes every note. When checking a package's identity, a nested
    /// campaign and its private package belong together.
    pub fn campaigns_in_package(
        &self,
        root: &Path,
        target: Option<&Path>,
    ) -> Result<Arc<OtherCampaigns>, String> {
        checked_campaigns(root, self.other_campaigns.manifests.clone(), target)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Compare the same files as a complete read. A caller may ignore a changed
    /// entry, or a plain note’s body when its path and properties are unchanged.
    pub fn same_except(
        &self,
        before: &Self,
        ignore_plain: impl FnMut(&str, Option<&str>) -> bool,
        ignore: impl FnMut(&Entry, &Entry) -> bool,
    ) -> bool {
        self.errors.is_empty()
            && before.errors.is_empty()
            && self.same_files_except(before, ignore_plain, ignore)
    }

    /// Confirm the saved text of each edited entry. Other files can still have
    /// the same parse error if both reads got their exact text.
    pub fn confirms_edits(&self, before: &Self, edits: &HashMap<String, SharedText>) -> bool {
        if edits
            .iter()
            .any(|(path, text)| self.text(path) != Some(text.as_str()))
        {
            return false;
        }
        self.generation == before.generation
            || self.errors == before.errors
                && self.read_all()
                && self.same_files_except(
                    before,
                    |_, _| false,
                    |_, after| edits.contains_key(&after.path),
                )
    }

    fn same_files_except(
        &self,
        before: &Self,
        mut ignore_plain: impl FnMut(&str, Option<&str>) -> bool,
        mut ignore: impl FnMut(&Entry, &Entry) -> bool,
    ) -> bool {
        self.other_campaigns == before.other_campaigns
            && self.texts.len() == before.texts.len()
            && self.texts.iter().zip(&before.texts).all(|(new, old)| {
                if new == old {
                    return true;
                }
                let ((path, text, _), (was, prior, _)) = (new, old);
                if path != was {
                    return false;
                }
                if let (Text::Plain(.., front), Text::Plain(.., previous)) = (text, prior) {
                    return front == previous
                        && !self.other_campaigns.contains(path)
                        && ignore_plain(path, front.as_deref());
                }
                before
                    .note(path)
                    .zip(self.note(path))
                    .is_some_and(|(a, b)| ignore(a, b))
            })
    }

    /// Whether Splat could read each file and folder in it. A file with wrong words counts as read.
    pub fn read_all(&self) -> bool {
        let mut errors = self.errors.iter();
        errors.all(|error| self.by_path.contains_key(&error.path))
    }

    /// A damaged file can name this campaign before we know its path well enough to offer Repair.
    pub fn no_campaign_found(&self) -> bool {
        let claims = &self.other_campaigns;
        let named = |path: &str| self.text(path).and_then(|text| file_id(text).named());
        self.read_all()
            && self.errors.iter().all(|error| {
                error.path != "Campaign.md"
                    && named(&error.path).is_none_or(|id| Some(id) != self.expected_campaign)
            })
            && claims
                .manifests
                .iter()
                .all(|(path, owner)| *owner != Manifest::Unknown && claims.contains(path))
    }

    /// The path and the properties of each note without Splat fields.
    pub fn plain_notes(&self) -> impl Iterator<Item = (&str, Option<Arc<str>>)> {
        let plain = self
            .texts
            .iter()
            .filter(|(path, _, splat)| !splat && !self.other_campaigns.contains(path));
        plain.map(|(path, text, _)| {
            let front = match text {
                Text::Plain(.., front) => front.clone(),
                Text::Kept(text) => match Text::plain(text) {
                    Text::Plain(.., front) => front,
                    Text::Kept(_) => None,
                },
            };
            (path.as_str(), front)
        })
    }

    pub fn broken(&self) -> impl Iterator<Item = &Entry> {
        self.broken.values()
    }

    pub fn known(&self, path: &str) -> Option<&Entry> {
        self.broken.get(path)
    }

    /// Prefer the known campaign. Without an ID, only one visible campaign
    /// file at the root can be a repair target.
    pub fn campaign_to_repair(&self, id: Uuid) -> Option<&str> {
        let claims = &self.other_campaigns;
        let visible = |claim| {
            claims.manifests.iter().filter(move |(path, owner)| {
                **owner == claim && claims.check_destination(path).is_ok()
            })
        };
        let mut own = visible(Manifest::Owner(id));
        if let Some((path, _)) = own.next() {
            let path = path.to_str()?;
            let text = self.text(path)?;
            let found = file_id(text).named();
            // A matching ID allows a typo, but never another known kind.
            let conflicts = |kind: &str| {
                kind != "campaign" && (found.is_none() || required_field(kind).is_some())
            };
            return (own.next().is_none()
                && found.is_none_or(|found| found == id)
                && !Manifest::kind_matches(text, conflicts))
            .then_some(path);
        }
        // A prior claim can outlive the line that gave the file its kind.
        let mut roots =
            visible(Manifest::Unknown).filter(|(path, _)| path.components().count() == 1);
        let path = roots.next()?.0.to_str()?;
        (roots.next().is_none()
            && Manifest::damaged(self.text(path)?, None) == Some(Manifest::Unknown))
        .then_some(path)
    }

    pub fn unknown(&self) -> impl Iterator<Item = &Diagnostic> {
        self.errors
            .iter()
            .filter(|error| !self.broken.contains_key(&error.path))
    }

    /// A note that Splat cannot read, so it can need any entry. A roster that names a creature by a
    /// link with no id is read: the DM has nothing to repair in it.
    pub fn may_require_anything(&self) -> Option<&str> {
        let unread = self.unknown().map(|error| error.path.as_str());
        let notes = self.entries.iter().chain(self.broken.values());
        let needs = notes.filter(|entry| unread_requires(entry).is_some());
        unread.chain(needs.map(|entry| entry.path.as_str())).next()
    }

    /// IDs as saved, before a visible creature link can override its backup.
    pub fn saved_rosters(&self, id: Uuid) -> impl Iterator<Item = &str> {
        self.saved_rosters
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&at| self.texts[at].0.as_str())
    }

    pub fn users(&self, target: &uses::UseTarget) -> impl Iterator<Item = &str> {
        self.users
            .get(target)
            .into_iter()
            .flatten()
            .map(|&at| self.texts[at].0.as_str())
    }

    pub fn note(&self, path: &str) -> Option<&Entry> {
        self.entry_at
            .get(path)
            .map(|&at| &self.entries[at])
            .or_else(|| self.broken.get(path))
    }

    fn visible_text(&self, path: &str) -> Option<&Text> {
        if self.other_campaigns.contains(path) {
            return None;
        }
        Some(&self.texts[*self.by_path.get(path)?].1)
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.visible_text(path)?.as_str()
    }

    /// The file that claims the id, also when the rest of its properties cannot be read.
    pub fn holder(&self, id: Uuid) -> Option<&str> {
        let read = self.entries.iter().find(|entry| entry.id == id);
        read.map(|entry| &*entry.path).or_else(|| {
            let unread = self.texts.iter().filter(|(path, ..)| {
                !self.entry_at.contains_key(path) && !self.other_campaigns.contains(path)
            });
            let claims = |text: &Text| match text {
                Text::Kept(text) => claimed_id(text) == Some(id),
                // A session outside the session folder is a plain note here.
                Text::Plain(.., front) => front.as_deref().and_then(claimed_id) == Some(id),
            };
            let mut holds = unread.filter(|(_, text, _)| claims(text));
            holds.next().map(|(path, ..)| &**path)
        })
    }

    /// A plain note occupies its path even though `shared_text` has no text for it.
    pub fn is_plain_note(&self, path: &str) -> bool {
        matches!(self.visible_text(path), Some(Text::Plain(..)))
    }

    pub fn shared_text(&self, path: &str) -> Option<Arc<str>> {
        match self.visible_text(path)? {
            Text::Kept(text) => Some(Arc::clone(text)),
            Text::Plain(..) => None,
        }
    }
}

fn unless_vanished<T>(result: std::io::Result<T>) -> Result<Option<T>, String> {
    crate::file_fault::if_there(result).map_err(|error| crate::file_fault::cause(&error))
}

pub struct WalkFault<'a> {
    pub path: &'a Path,
    pub message: String,
}

type WalkItem<'a> = Result<PathBuf, WalkFault<'a>>;

pub fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

pub fn walk_files(root: &Path, visit: &mut impl FnMut(WalkItem<'_>)) -> io::Result<()> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(root)? {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(error) => visit(Err(WalkFault {
                path: root,
                message: crate::file_fault::cause(&error),
            })),
        }
    }
    paths.sort();
    for path in paths {
        if hidden(&path) {
            continue;
        }
        match unless_vanished(std::fs::symlink_metadata(&path)) {
            Ok(Some(meta)) if meta.is_dir() => {
                if let Err(error) = walk_files(&path, visit) {
                    visit(Err(WalkFault {
                        path: &path,
                        message: crate::file_fault::cause(&error),
                    }));
                }
            }
            Ok(Some(meta)) if !meta.file_type().is_symlink() => visit(Ok(path)),
            Err(message) => visit(Err(WalkFault {
                path: &path,
                message,
            })),
            _ => {}
        }
    }
    Ok(())
}

fn splat_fields(text: &str) -> Result<bool, &'static str> {
    let text = crate::normalise_line_endings(text.trim_start_matches('\u{feff}'));
    if let Some(frontmatter) = text.strip_prefix("---\n") {
        let frontmatter = frontmatter
            .split_once("\n---")
            .map_or(frontmatter, |(front, _)| front);
        let has = |key: &str| frontmatter.lines().any(|line| line.starts_with(key));
        if has("splat_") {
            return Ok(true);
        }
        if ["schema:", "id:", "kind:"].iter().all(|key| has(key)) {
            return Err(
                "Line 2: These fields look like Splat content. Restore their splat_ prefixes.",
            );
        }
    } else if text.trim_start().starts_with("splat_") {
        return Err("Line 1: Splat fields need an opening --- line.");
    }
    Ok(false)
}

pub fn is_note_file(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

pub fn file_reading(name: &str, text: &str) -> (bool, Vec<Diagnostic>) {
    match splat_fields(text) {
        Ok(note) => (note, Vec::new()),
        Err(message) => (
            false,
            vec![Diagnostic {
                path: name.to_owned(),
                message: message.into(),
            }],
        ),
    }
}

pub fn read_folder(root: &Path) -> Result<Arc<Folder>, String> {
    read_campaign(root, None)
}

struct FolderRead {
    parsed: Mutex<Option<Arc<Folder>>>,
    paths: Mutex<Option<CampaignPaths>>,
}

/// Registered packages and the open campaign keep their ownership history.
/// The first read still decides when to scan and start a watch.
#[must_use]
pub struct CampaignReader {
    _slot: Arc<FolderRead>,
}

pub fn keep_campaign_reader(root: &Path, owner: Option<Uuid>) -> CampaignReader {
    CampaignReader {
        _slot: folder_slot(root, owner),
    }
}

/// A save checks the files that changed, including a note that became a
/// campaign in place. Without a reliable watch, compare all direct siblings
/// at each level. Destructive actions always read those files afresh.
pub fn campaign_paths(
    root: &Path,
    owner: Uuid,
    relative: &str,
) -> Result<Arc<OtherCampaigns>, String> {
    campaign_ancestors(root, owner, Path::new(relative).ancestors().skip(1))
}

/// Check the relative folders on a note's path. A recursive scan can pass
/// each folder once. A subsequent write always checks all its ancestors.
pub fn campaign_ancestors<'a>(
    root: &Path,
    owner: Uuid,
    folders: impl Iterator<Item = &'a Path>,
) -> Result<Arc<OtherCampaigns>, String> {
    paths_for(root, Some(owner), folders, false)
}

fn paths_for<'a>(
    root: &Path,
    owner: Option<Uuid>,
    parents: impl Iterator<Item = &'a Path>,
    fresh: bool,
) -> Result<Arc<OtherCampaigns>, String> {
    with_paths(root, owner, |current| {
        current.refresh(owner, parents, fresh)
    })
}

fn with_paths(
    root: &Path,
    owner: Option<Uuid>,
    refresh: impl FnOnce(&mut CampaignPaths) -> Result<Option<Arc<OtherCampaigns>>, String>,
) -> Result<Arc<OtherCampaigns>, String> {
    let slot = folder_slot(root, owner);
    {
        let mut paths = slot.paths.lock().unwrap_or_else(|e| e.into_inner());
        if owner.is_none() {
            // Package discovery sees all entries. Keep the writer's claims even
            // if a folder is temporarily offline.
            let mut current = paths
                .take()
                .filter(|p| p.root == root)
                .unwrap_or_else(|| CampaignPaths::cold(root));
            let other = refresh(&mut current);
            *paths = Some(current);
            return other.map(|o| o.expect("a package uses file stamps without a watch"));
        }
        if let Some(current) = paths.as_mut().filter(|p| p.root == root) {
            let result = refresh(current);
            if let Ok(Some(other)) = result {
                return Ok(other);
            }
            // Respect the latest ownership even if the next full read finds a broken file.
            current.require_read();
            result?;
        }
    }
    let folder = read_campaign(root, owner)?;
    Ok(folder.other_campaigns.clone())
}

pub fn check_campaign_note(root: &Path, owner: Uuid, relative: &str) -> Result<(), String> {
    campaign_paths(root, owner, relative)?.check_destination(relative)
}

/// A campaign added by sync can take over one part of a registered package.
pub fn check_package_note(root: &Path, relative: &str) -> Result<(), String> {
    paths_for(root, None, Path::new(relative).ancestors().skip(1), false)?
        .check_destination(relative)
}

pub fn check_campaign_files<'a>(
    root: &Path,
    owner: Uuid,
    files: impl Iterator<Item = &'a Path>,
) -> Result<(), String> {
    check_file_owners(root, Some(owner), files)
}

/// Refresh the ancestors of all targets before the first destructive change.
/// A campaign allows its own ID. A package allows no campaign.
pub fn check_file_owners<'a>(
    root: &Path,
    campaign: Option<Uuid>,
    files: impl Iterator<Item = &'a Path>,
) -> Result<(), String> {
    let files: Vec<_> = files.collect();
    if files.is_empty() {
        return Ok(());
    }
    let parents = files.iter().flat_map(|file| file.ancestors().skip(1));
    let other = paths_for(root, campaign, parents, true)?;
    for file in files {
        other.check_destination(file)?;
    }
    Ok(())
}

/// A whole-file write replaces its directory entry. Remember that change
/// only after the checked write succeeds, and only along that note's path.
pub fn campaign_note_written(root: &Path, owner: Uuid, relative: &str) {
    let slot = folder_slot(root, Some(owner));
    let mut paths = slot.paths.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(paths) = paths.as_mut().filter(|p| p.root == root) {
        paths.remember(&root.join(relative));
    }
}

type FolderCache = Mutex<Vec<((PathBuf, Option<Uuid>), Arc<FolderRead>)>>;
static FOLDER_CACHE: FolderCache = Mutex::new(Vec::new());

fn folder_slot(root: &Path, owner: Option<Uuid>) -> Arc<FolderRead> {
    cached_slot(&FOLDER_CACHE, root, owner)
}

fn cached_slot(slots: &FolderCache, root: &Path, owner: Option<Uuid>) -> Arc<FolderRead> {
    // Readers of the same campaign share the parse. Discovery sees all files.
    let key = (
        root.canonicalize().unwrap_or_else(|_| root.to_owned()),
        owner,
    );
    {
        let mut cache = slots.lock().unwrap_or_else(|e| e.into_inner());
        let slot = cache
            .iter()
            .position(|(path, _)| *path == key)
            .map(|i| cache.remove(i).1)
            .unwrap_or_else(|| {
                Arc::new(FolderRead {
                    parsed: Mutex::default(),
                    paths: Mutex::new(owner.map(|_| CampaignPaths::cold(root))),
                })
            });
        // An operation or an open campaign holds its slot. Once they
        // finish, trim the oldest unused slots in one pass.
        let excess = (cache.len() + 1).saturating_sub(64);
        cache
            .extract_if(.., |(_, slot)| Arc::strong_count(slot) == 1)
            .take(excess)
            .for_each(drop);
        cache.push((key, slot.clone()));
        slot
    }
}

/// Without an owner, discovery and folder checks see every campaign. With an owner,
/// a second campaign is named but its notes cannot supply links or take an identity.
pub fn read_campaign(root: &Path, owner: Option<Uuid>) -> Result<Arc<Folder>, String> {
    #[cfg(any(test, feature = "test-support"))]
    let count = work::walk_folder(root);
    let slot = folder_slot(root, owner);
    let mut cache = slot.parsed.lock().unwrap_or_else(|e| e.into_inner());
    let previous = cache.as_deref();
    // Discovery shares the package's parse slot, but never its writer's claims.
    let mut paths = owner.map(|_| CampaignPaths::start(root, &slot.paths));
    let claims = paths
        .as_ref()
        .map(|p| p.other.clone())
        .or_else(|| previous.map(|p| p.other_campaigns.clone()));
    let mut manifests = BTreeMap::new();
    let mut texts = Vec::new();
    let mut walked = Vec::new();
    let mut reused = Vec::new();
    let mut plain_links = HashMap::new();
    // Discovery records what it can identify now. The package writer knows
    // which earlier claims have already been released by a checked change.
    let prior = owner.and(claims.as_deref());
    let last = |path: &Path| prior?.manifests.get(path).copied();
    let relative = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let walk = walk_files(root, &mut |file| {
        let mut report = |WalkFault { path, message }| {
            walked.push(Diagnostic {
                path: relative(path),
                message,
            });
        };
        let path = match file {
            Ok(path) if is_note_file(&path) => path,
            Ok(_) => return,
            Err(issue) => return report(issue),
        };
        #[cfg(any(test, feature = "test-support"))]
        work::entry_work(work::EntryWork::FolderNote);
        if let Some(paths) = paths.as_mut() {
            paths.observe(&path);
        }
        let text = match unless_vanished(std::fs::read_to_string(&path)) {
            Ok(Some(text)) => text,
            Ok(None) => return,
            Err(message) => {
                return report(WalkFault {
                    path: &path,
                    message,
                });
            }
        };
        let name = relative(&path);
        let (note, errors) = file_reading(&name, &text);
        let plain = !note && errors.is_empty();
        walked.extend(errors);
        let old = previous.and_then(|p| p.by_path.get(&name).map(|&i| (&p.texts[i].1, &p.uses[i])));
        let stored = if plain {
            if let Some(claim) = Manifest::plain(&text, last(Path::new(&name))) {
                manifests.insert(PathBuf::from(&name), claim);
            }
            Text::plain(&text)
        } else {
            Text::Kept(Arc::from(text.as_str()))
        };
        if let Some((before, uses)) = old.filter(|(before, _)| **before == stored) {
            texts.push((name, before.clone(), note));
            reused.push(Some(uses.clone()));
        } else {
            if plain {
                let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
                plain_links.insert(texts.len(), uses::of_file(&text, folder, None));
            }
            texts.push((name, stored, note));
            reused.push(None);
        }
    });
    #[cfg(any(test, feature = "test-support"))]
    count();
    walk.map_err(crate::file_fault::on_read(root))?;
    if let Some(old) = previous
        && reused.iter().all(Option::is_some)
        && old.texts.len() == texts.len()
        && old.walked.as_ref() == Some(&walked)
        && let Some(start) = claims.as_ref()
        && start == &old.other_campaigns
        && paths.as_mut().is_none_or(|reader| {
            reader
                .publish(&slot.paths, start, &old.other_campaigns)
                .is_ok()
        })
    {
        return Ok(cache.as_ref().unwrap().clone());
    }
    let parse = |(i, (path, text, note)): (usize, &(String, Text, bool))| {
        let (true, Text::Kept(source)) = (*note, text) else {
            return None;
        };
        if reused[i].is_some()
            && let Some(old) = previous
            && let Some(&index) = old.entry_at.get(path)
            && !list_formats::resolves_fields(&old.entries[index])
        {
            return Some(Ok(old.entries[index].clone()));
        }
        let shared = SharedText::from(source.clone());
        Some(Entry::read_text(path, source, Some(&shared), owner))
    };
    let parsed: Vec<_> = if texts.len() < 32 {
        texts.iter().enumerate().map(parse).collect()
    } else {
        texts.par_iter().enumerate().map(parse).collect()
    };
    let mut entries = Vec::new();
    let mut broken = BTreeMap::new();
    let mut entry_at = HashMap::new();
    let mut by_path = HashMap::new();
    let mut errors = walked.clone();
    for (i, result) in parsed.into_iter().enumerate() {
        let path = &texts[i].0;
        by_path.insert(path.clone(), i);
        match result {
            Some(Ok(entry)) => {
                if let Some((path, claim)) = Manifest::at_path(&entry) {
                    manifests.insert(path, claim);
                }
                entry_at.insert(path.clone(), entries.len());
                entries.push(entry);
            }
            Some(Err(failed)) => {
                errors.push(Diagnostic {
                    path: path.clone(),
                    message: failed.message,
                });
                if let Some(known) = failed.known {
                    broken.insert(path.clone(), *known);
                }
            }
            None => {}
        }
    }
    for error in &errors {
        let path = Path::new(&error.path);
        let last = last(path);
        let claim = match by_path.get(&error.path).and_then(|&i| texts[i].1.as_str()) {
            Some(text) => Manifest::damaged(text, last),
            None => last,
        };
        if let Some(claim) = claim {
            manifests.insert(path.to_owned(), claim);
        }
    }
    let mut other_campaigns = Arc::new(if let Some(id) = owner {
        OtherCampaigns::from_manifests(manifests, Some(id))
    } else {
        // A cached read can predate registration. Keep its claims, but show
        // every note so the catalogue can diagnose a mixed folder.
        if !manifests.is_empty() {
            let mut paths = slot.paths.lock().unwrap_or_else(|e| e.into_inner());
            paths
                .get_or_insert_with(|| CampaignPaths::cold(root))
                .discovered(manifests.clone());
        }
        OtherCampaigns {
            manifests,
            ..OtherCampaigns::default()
        }
    });
    let scanned = other_campaigns.clone();
    if let (Some(reader), Some(owner), Some(mut since)) = (paths.as_mut(), owner, claims) {
        while let Err(now) = reader.publish(&slot.paths, &since, &other_campaigns) {
            other_campaigns = other_campaigns.after_saves(reader, owner, &since, &now)?;
            since = now;
        }
    }
    let walked = (other_campaigns == scanned).then_some(walked);
    let visible = entries
        .iter()
        .filter(|entry| !other_campaigns.contains(&entry.path));
    let mut saved_rosters: HashMap<Uuid, Vec<usize>> = HashMap::new();
    for entry in visible.clone().chain(broken.values()) {
        if matches!(entry.kind.as_str(), "encounter" | "encounter_group")
            && !other_campaigns.contains(&entry.path)
        {
            let at = by_path[&entry.path];
            for id in encounter_group::encounter_targets(entry) {
                saved_rosters.entry(id).or_default().push(at);
            }
        }
    }
    let readable = formats::Readable::new(visible);
    for entry in &mut entries {
        let text = texts[by_path[&entry.path]].1.as_str().unwrap();
        list_formats::resolve(entry, &readable, text);
    }
    static READINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut folder = Folder {
        expected_campaign: owner,
        other_campaigns,
        texts,
        by_path,
        entries,
        entry_at,
        broken,
        errors,
        walked,
        generation: READINGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        users: HashMap::new(),
        saved_rosters,
        uses: Vec::with_capacity(reused.len()),
    };
    // Links in an unchanged encounter can resolve differently when a folder changes owner.
    let changed = previous.is_some_and(|old| old.other_campaigns != folder.other_campaigns);
    for (i, prior) in reused.into_iter().enumerate() {
        let prior = prior.filter(|_| !changed || !folder.texts[i].2);
        let targets = prior.unwrap_or_else(|| {
            if let Some(links) = plain_links.remove(&i) {
                return links.into();
            }
            let (path, text, note) = &folder.texts[i];
            let entry = folder.note(path);
            let parent = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            let mut links = uses::of_file(text.as_str().unwrap(), parent, entry);
            if *note && entry.is_none() {
                links.push(uses::UseTarget::Anything);
            }
            links.into()
        });
        if !folder.other_campaigns.contains(&folder.texts[i].0) {
            for target in targets.iter() {
                folder.users.entry(target.clone()).or_default().push(i);
            }
        }
        folder.uses.push(targets);
    }
    // Keep the texts and their uses for the next read, including when another
    // campaign's manifest disappears. Expose only the current campaign's index.
    let others = &folder.other_campaigns;
    if !others.files.is_empty() {
        folder.entries.retain(|entry| !others.contains(&entry.path));
        folder.entry_at.clear();
        for (at, entry) in folder.entries.iter().enumerate() {
            folder.entry_at.insert(entry.path.clone(), at);
        }
        folder.broken.retain(|path, _| !others.contains(path));
        folder.errors.retain(|error| !others.contains(&error.path));
    }
    let folder = Arc::new(folder);
    *cache = Some(folder.clone());
    Ok(folder)
}
