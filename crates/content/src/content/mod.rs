//! Read-only schema reader. Parsing/reference validation never implies execution support.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// The properties that say which note a file is and where it came from: its identity, kind,
/// name and provenance. Only Splat writes them, for the note it makes; a copy of them in
/// another file (a template made from a note) would make a second note with the same
/// identity. Markdown data markers may not set them, and a template may not hold them
/// (`note_template::note_from`).
pub const IDENTITY_FIELDS: [&str; 7] = [
    "splat_schema",
    "splat_id",
    "splat_key",
    "splat_kind",
    "splat_name",
    "splat_origin",
    "splat_sources",
];

/// A note's line that makes the table below it rollable. It holds no entry data.
pub const ROLLS_MARKER: &str = "<!-- splat:rolls ";

/// True if a note's text has a marker that holds entry data.
pub fn has_data_marker(text: &str) -> bool {
    text.match_indices("<!-- splat:")
        .any(|(at, _)| !text[at..].starts_with(ROLLS_MARKER))
}

pub mod adapters;
pub mod art;
pub mod builtin;
pub mod character;
pub mod contracts;
pub mod creature_filter;
pub mod definitions;
pub mod dice_text;
pub mod dm_words;
pub mod encounter_group;
pub mod inspiration;
pub mod overrides;
mod reading;
pub mod row_count;
pub mod sides;
#[cfg(any(test, feature = "test-support"))]
pub mod work;
pub use reading::Reading;
mod fields;
pub use fields::{ConversionHeading, Fields};
pub mod formats;
pub mod generated;
pub mod layout;
pub mod links;
pub mod list_formats;
pub mod loot;
mod markdown;
mod model;
pub mod spell;
pub mod spell_former;
pub mod spell_list;
pub mod spell_rolls;
pub mod uses;
pub use markdown::{body_text, inline_text, note_events, source_events};
mod shared;
mod shared_text;
pub use shared_text::SharedText;
pub mod stat_blocks;
pub use shared::validate_with_builtin;
mod table_mapping;

#[cfg(test)]
mod formats_tests;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "EntryWire")]
pub struct Entry(Arc<EntryData>);

/// All views of a parsed note share one record. Editing a view gives it a private copy.
#[derive(Debug, Clone, Serialize)]
pub struct EntryData {
    pub path: String,
    pub id: Uuid,
    pub key: Option<String>,
    pub name: String,
    pub kind: String,
    pub fields: Fields,
    pub body: SharedText,
    /// Physical source line of the body, for flags resolved after all notes load.
    #[serde(skip)]
    pub body_line: usize,
    pub inventory: Vec<InventoryRow>,
    pub inventory_containers: Vec<String>,
    #[serde(default)]
    pub flags: Vec<layout::Flag>,
}

impl From<EntryData> for Entry {
    fn from(data: EntryData) -> Self {
        Self(Arc::new(data))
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

// Saved runs contain parsed entry copies. They obey the same schema boundary as notes.
#[derive(Deserialize)]
struct EntryWire {
    path: String,
    id: Uuid,
    key: Option<String>,
    name: String,
    kind: String,
    fields: Fields,
    body: SharedText,
    inventory: Vec<InventoryRow>,
    inventory_containers: Vec<String>,
    #[serde(default)]
    flags: Vec<layout::Flag>,
}
impl TryFrom<EntryWire> for Entry {
    type Error = String;
    fn try_from(wire: EntryWire) -> Result<Self, String> {
        match wire.fields.get("splat_schema").and_then(Value::as_u64) {
            Some(2) => {}
            _ => return Err("Unsupported content schema; expected 2".into()),
        }
        let entry = Self::from(EntryData {
            path: wire.path,
            id: wire.id,
            key: wire.key,
            name: wire.name,
            kind: wire.kind,
            fields: wire.fields,
            body: wire.body,
            body_line: 1,
            inventory: wire.inventory,
            inventory_containers: wire.inventory_containers,
            flags: wire.flags,
        });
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
    pub attuned: bool,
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
    pub executable_entries: usize,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    pub limitations: Vec<String>,
}

fn field<'a>(map: &'a Mapping, name: &str) -> Option<&'a Value> {
    map.get(Value::String(name.into()))
}
fn string<'a>(map: &'a Mapping, name: &str) -> Result<&'a str, String> {
    field(map, name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name} must be a string"))
}
fn local_key(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(&c))
}
pub fn resource_key(value: &str) -> bool {
    let Some((ns, tail)) = value.split_once(':') else {
        return false;
    };
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(&c))
    };
    valid(ns) && tail.split('/').all(valid)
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

/// One table for the kinds a note can declare and the field each requires.
/// Saved copies of entries also check known shapes, but keep their raw kind.
fn required_field(kind: &str) -> Option<&'static str> {
    match kind {
        "package" | "campaign" => Some("splat_namespace"),
        "creature" => Some("splat_creature"),
        "item" | "container" => Some("splat_item"),
        "spell" => Some("splat_spell"),
        "effect" => Some("splat_effect"),
        "encounter" => Some("splat_encounter"),
        "encounter_group" => Some("splat_encounter_group"),
        "world" => Some("splat_world"),
        "sequence" => Some("splat_sequence"),
        "rule" => Some("splat_rule"),
        "rule_group" => Some("splat_rule_group"),
        "strategy" => Some("splat_strategy"),
        "seed" => Some("splat_seed"),
        "reference" => Some("splat_reference"),
        _ => None,
    }
}

/// What every note must name. The reader and the writer check it the same way.
struct Identity {
    id: Uuid,
    name: String,
    kind: String,
    key: Option<String>,
}

fn identity(fields: &Mapping) -> Result<Identity, String> {
    let id = Uuid::parse_str(string(fields, "splat_id")?).map_err(|_| "Invalid splat_id UUID")?;
    let name = string(fields, "splat_name")?.to_owned();
    if name.trim().is_empty() {
        return Err("Empty splat_name".into());
    }
    let kind = string(fields, "splat_kind")?.to_owned();
    if required_field(&kind).is_none() {
        return Err(format!("Unknown kind {kind}"));
    }
    let key = match field(fields, "splat_key") {
        Some(v) => {
            let k = v.as_str().ok_or("splat_key must be a string")?;
            if !resource_key(k) {
                return Err("Invalid splat_key".into());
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

/// A note's text with one line ending, its properties, and where they end after the first line.
struct Front<'a> {
    text: std::borrow::Cow<'a, str>,
    fields: Mapping,
    end: usize,
}

fn front(text: &str) -> Result<Front<'_>, String> {
    use std::borrow::Cow;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = if text.as_bytes().contains(&b'\r') {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    };
    let rest = text
        .strip_prefix("---\n")
        .ok_or("Missing YAML frontmatter")?;
    let end = rest
        .find("\n---\n")
        .or_else(|| rest.strip_suffix("\n---").map(str::len))
        .ok_or("Unclosed YAML frontmatter")?;
    let value: Value =
        serde_yaml_ng::from_str(&rest[..end]).map_err(|e| format!("Invalid YAML: {e}"))?;
    let Value::Mapping(fields) = value else {
        return Err("Frontmatter must be a mapping".into());
    };
    Ok(Front { text, fields, end })
}

/// The id a file names in its properties (`file_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileId {
    /// The properties read whole and name this id.
    Id(Uuid),
    /// The file has no properties, or they name no `splat_id`.
    NoId,
    /// The properties do not read whole. The id their `splat_id` line names, when it names one:
    /// another broken property does not hide it.
    Unreadable(Option<Uuid>),
}

impl FileId {
    /// The id the file names, also when another property is broken: whose file it is.
    pub fn named(self) -> Option<Uuid> {
        match self {
            Self::Id(id) | Self::Unreadable(Some(id)) => Some(id),
            Self::NoId | Self::Unreadable(None) => None,
        }
    }

    /// The id, only when the properties read whole. A write that replaces a note's bytes asks
    /// this: bytes whose id cannot be read give no write.
    pub fn whole(self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(id),
            Self::NoId | Self::Unreadable(_) => None,
        }
    }
}

/// The one reader of "the id this file names", for a note that loads and for one that does
/// not: its properties as `Entry::parse` reads them, else line by line. The id may have hyphens
/// or none, in any case. Words below the properties never count: no caller searches a file's
/// text for an id's words.
pub fn file_id(text: &str) -> FileId {
    let id = |raw: &str| Uuid::parse_str(raw.trim()).ok().filter(|id| !id.is_nil());
    if let Ok(front) = front(text) {
        return match field(&front.fields, "splat_id") {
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
        .find_map(|line| line.strip_prefix("splat_id:"))
        .and_then(|raw| match serde_yaml_ng::from_str::<Value>(raw) {
            Ok(Value::String(raw)) => id(&raw),
            _ => None,
        });
    FileId::Unreadable(named)
}

/// A note that failed a check: why, and what Splat could still read of it (#973).
#[derive(Debug, Clone)]
pub struct Failed {
    pub message: String,
    /// The note as a valid one would read, when only a check after the reading failed and the
    /// reading was whole ([`Entry::whole`]): its id, name, kind, key and every field, and each
    /// thing it requires by id. None otherwise: then it may be any note and require anything.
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
    /// The whole number in a stat, when the note supplies one.
    pub fn stat(&self, key: &str) -> Option<i64> {
        self.fields.stat(key)
    }

    pub fn parse(path: &str, text: &str) -> Result<Self, String> {
        Self::read(path, text).map_err(|failed| failed.message)
    }

    /// A generated note is checked before it is written. A test window can
    /// reuse that check when it reads the exact same file in its folder.
    pub fn parse_generated(path: &str, text: &str) -> Result<Self, String> {
        #[cfg(not(feature = "test-support"))]
        {
            Self::parse(path, text)
        }
        #[cfg(feature = "test-support")]
        {
            Self::read_cached(path, &Arc::from(text), &Default::default())
                .map_err(|failed| failed.message)
        }
    }

    // Only the parse is shared. A folder resolves references against its own
    // neighbours after this step, including for an entry found in the cache.
    #[cfg(feature = "test-support")]
    fn read_cached(
        path: &str,
        text: &Arc<str>,
        fields: &fields::FieldPool,
    ) -> Result<Self, Failed> {
        static RECENT: crate::memo::Memo<Result<Entry, Failed>> = crate::memo::Memo::new(256);
        RECENT.get_or(&[path.as_bytes(), text.as_bytes()], || {
            let source = SharedText::from(Arc::clone(text));
            let mut entry = Self::read_text(path, text, Some(&source))?;
            if !list_formats::resolves_fields(&entry) {
                entry.fields.pack(fields, false);
            }
            Ok(entry)
        })
    }

    /// [`Entry::parse`] that keeps what it could read of a note that fails a check.
    pub fn read(path: &str, text: &str) -> Result<Self, Failed> {
        Self::read_text(path, text, None)
    }

    fn parse_embedded(path: &str, text: &'static str) -> Result<Self, String> {
        let source = SharedText::embedded(text);
        Self::read_text(path, text, Some(&source)).map_err(|failed| failed.message)
    }

    fn read_text(path: &str, text: &str, source: Option<&SharedText>) -> Result<Self, Failed> {
        #[cfg(any(test, feature = "test-support"))]
        work::entry_work(work::EntryWork::Parse);
        let Front {
            text,
            mut fields,
            end,
        } = front(text).map_err(Failed::unknown)?;
        let rest = &text["---\n".len()..];
        match fields.get("splat_schema").and_then(Value::as_u64) {
            Some(2) => {}
            _ => {
                return Err(Failed::unknown(
                    "Unsupported content schema; expected 2".into(),
                ));
            }
        }
        let Identity {
            id,
            name,
            kind,
            key,
        } = identity(&fields).map_err(Failed::unknown)?;
        let body = rest.get(end + 5..).unwrap_or("");
        let tables = stat_blocks::owns(
            &kind,
            fields.contains_key("splat_character") || body.contains("path=splat_payload"),
        );
        if tables {
            markdown::read(&stat_blocks::without_marked_stats(body, &kind), &mut fields)
                .map_err(Failed::unknown)?;
        } else {
            markdown::read(body, &mut fields).map_err(Failed::unknown)?;
        }
        let mut flags = formats::read(&text, &mut fields);
        if kind == "spell"
            && flags.is_empty()
            && let Some(flag) = spell_former::flag(body)
        {
            flags.push(flag);
        }
        if kind == "creature" && !fields.contains_key("splat_character") {
            stat_blocks::complete_challenge_fields(&mut fields);
        }
        let (inventory, inventory_containers) = inventory(body).map_err(Failed::unknown)?;
        let entry = Self::from(EntryData {
            path: path.into(),
            id,
            key,
            name,
            kind,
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
        let checked = entry
            .validate_shape()
            .and_then(|()| entry.reading())
            .and_then(|_| character::validate(&entry))
            .and_then(|()| definitions::conversion(&entry));
        match checked {
            Ok(_) => Ok(entry),
            Err(message) => Err(Failed {
                message,
                known: entry.whole().then(|| Box::new(entry)),
            }),
        }
    }

    /// Whether a note's reading kept everything: no field or item was dropped or skipped (any
    /// flag), it is not the campaign's manifest (whose rule choices are read later), and each
    /// thing it requires is named by id, which needs no other note to read. Only such a broken
    /// note's facts are known (#973); when in doubt it may require anything.
    fn whole(&self) -> bool {
        self.flags.is_empty()
            && self.kind != "campaign"
            && matches!(required_references(self), Requirements::Known(references)
                if references
                    .iter()
                    .all(|reference| matches!(reference, Reference::Id(_))))
    }
    pub fn reference_metadata(&self) -> Option<&Mapping> {
        self.fields
            .get("splat_reference")
            .and_then(Value::as_mapping)
    }
    pub fn category(&self) -> &str {
        self.reference_metadata()
            .and_then(|m| field(m, "category"))
            .and_then(Value::as_str)
            .unwrap_or(&self.kind)
    }
    fn validate_shape(&self) -> Result<(), String> {
        if let Some(name) = required_field(&self.kind) {
            let value = field(&self.fields, name).ok_or_else(|| format!("Missing {name}"))?;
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
            && let Some(roster) = field(&self.fields, "splat_encounter")
                .and_then(|encounter| encounter.get("roster"))
                .and_then(Value::as_sequence)
        {
            for slot in roster {
                let Some(block) = slot.get("overrides") else {
                    continue;
                };
                let key = slot.get("key").and_then(Value::as_str).unwrap_or("A slot");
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
            if field(meta, "executable").and_then(Value::as_bool) != Some(false) {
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
        if let Some(stats) = field(&self.fields, "splat_stats") {
            for (key, value) in stats.as_mapping().ok_or("splat_stats must be a mapping")? {
                let stat = value
                    .as_mapping()
                    .ok_or("Stat definition must be a mapping")?;
                if field(stat, "value").is_some() == field(stat, "derive").is_some() {
                    return Err(format!("Stat {key:?} requires exactly one of value/derive"));
                }
            }
        }
        if let Some(resources) = field(&self.fields, "splat_resources") {
            for (key, value) in resources
                .as_mapping()
                .ok_or("splat_resources must be a mapping")?
            {
                let key = key.as_str().ok_or("Pool key must be string")?;
                if !local_key(key) {
                    return Err(format!("Invalid pool key {key}"));
                }
                let pool = value.as_mapping().ok_or("Pool must be a mapping")?;
                let max = field(pool, "max").ok_or("Pool requires max")?;
                if !max.is_mapping() && max.as_u64().is_none() {
                    return Err(format!("Invalid pool maximum {key}"));
                }
                if let Some(max) = field(pool, "max").and_then(Value::as_u64)
                    && let Some(initial) = field(pool, "initial")
                    && initial.as_u64().is_none_or(|i| i > max)
                {
                    return Err(format!("Invalid initial pool amount {key}"));
                }
            }
        }
        for name in ["splat_actions", "splat_effects", "splat_budgets"] {
            if let Some(value) = field(&self.fields, name) {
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

fn inventory(body: &str) -> Result<(Vec<InventoryRow>, Vec<String>), String> {
    // The parser only recognizes this literal marker. Avoid a second Markdown
    // pass for notes without one; code examples containing it still go through
    // the parser so they cannot become inventory data.
    if !body.contains("<!-- splat:inventory") {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut result = Vec::new();
    let mut keys = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut pending: Option<Option<String>> = None;
    let mut current: Option<Option<String>> = None;
    let mut headers = Vec::<String>::new();
    let mut cells = Vec::<String>::new();
    let mut cell = String::new();
    let mut in_head = false;
    let mut in_cell = false;
    for event in Parser::new_ext(body, Options::ENABLE_TABLES) {
        match event {
            Event::Html(ref s) | Event::InlineHtml(ref s)
                if s.trim().starts_with("<!-- splat:inventory") =>
            {
                if pending.is_some() {
                    return Err("Inventory marker without table".into());
                }
                let marker = s.trim();
                let target = if marker == "<!-- splat:inventory -->" {
                    None
                } else {
                    let key = marker
                        .strip_prefix("<!-- splat:inventory container=")
                        .and_then(|s| s.strip_suffix(" -->"))
                        .ok_or("Invalid inventory marker")?;
                    if !local_key(key) {
                        return Err("Invalid container row key".into());
                    }
                    Some(key.to_owned())
                };
                if !targets.insert(target.clone()) {
                    return Err("Duplicate inventory table target".into());
                }
                pending = Some(target);
            }
            Event::Start(Tag::Table(_)) => {
                current = pending.take();
                headers.clear();
            }
            Event::Start(Tag::TableHead) if current.is_some() => {
                in_head = true;
                cells.clear();
            }
            Event::Start(Tag::TableRow) if current.is_some() => {
                cells.clear();
            }
            Event::Start(Tag::TableCell) if current.is_some() => {
                in_cell = true;
                cell.clear();
            }
            Event::Text(s) | Event::Code(s) if in_cell => cell.push_str(&s),
            Event::End(TagEnd::TableCell) if current.is_some() => {
                cells.push(cell.trim().to_owned());
                in_cell = false;
            }
            Event::End(TagEnd::TableHead) if current.is_some() => {
                headers = cells.clone();
                in_head = false;
                if headers.iter().collect::<BTreeSet<_>>().len() != headers.len() {
                    return Err("Duplicate inventory column".into());
                }
                for name in ["Key", "Item", "Quantity", "Equipment"] {
                    if !headers.iter().any(|h| h == name) {
                        return Err(format!("Missing inventory column {name}"));
                    }
                }
                if headers.iter().any(|h| {
                    !["Key", "Item", "Quantity", "Equipment", "Attuned", "Link"]
                        .contains(&h.as_str())
                }) {
                    return Err("Unknown inventory column".into());
                }
            }
            Event::End(TagEnd::TableRow) if current.is_some() && !in_head => {
                let get = |name: &str| {
                    headers
                        .iter()
                        .position(|h| h == name)
                        .and_then(|i| cells.get(i))
                        .map(String::as_str)
                        .unwrap_or("")
                };
                let key = get("Key");
                if !local_key(key) || !keys.insert(key.to_owned()) {
                    return Err(format!("Invalid or duplicate inventory key {key}"));
                }
                let quantity = get("Quantity")
                    .parse::<u64>()
                    .ok()
                    .filter(|q| *q > 0)
                    .ok_or("Quantity must be a positive integer")?;
                let equipment = get("Equipment");
                if !["carried", "worn", "wielded", "stored"].contains(&equipment) {
                    return Err("Invalid equipment state".into());
                }
                let attuned = match get("Attuned") {
                    "" | "false" => false,
                    "true" => true,
                    _ => return Err("Attuned must be true or false".into()),
                };
                result.push(InventoryRow {
                    key: key.into(),
                    item: reference(get("Item"))?,
                    quantity,
                    equipment: equipment.into(),
                    attuned,
                    container: current.clone().flatten(),
                });
            }
            Event::End(TagEnd::Table) => {
                current = None;
            }
            Event::Start(_) if pending.is_some() => {
                return Err("Inventory marker must immediately precede a table".into());
            }
            _ => (),
        }
    }
    if pending.is_some() {
        return Err("Inventory marker without table".into());
    }
    let containers: Vec<_> = targets.into_iter().flatten().collect();
    for key in &containers {
        if !keys.contains(key) {
            return Err(format!("Missing container row {key}"));
        }
    }
    for row in &result {
        let mut seen = BTreeSet::new();
        let mut parent = row.container.as_deref();
        while let Some(key) = parent {
            if key == row.key || !seen.insert(key) {
                return Err("Inventory containment cycle".into());
            }
            parent = result
                .iter()
                .find(|r| r.key == key)
                .ok_or_else(|| format!("Missing container row {key}"))?
                .container
                .as_deref();
        }
    }
    Ok((result, containers))
}

fn references(value: &Value, out: &mut Vec<Reference>) -> Result<(), String> {
    match value {
        Value::Mapping(map) => {
            if !map.is_empty()
                && map.keys().all(|k| {
                    k.as_str()
                        .is_some_and(|s| ["id", "key", "link"].contains(&s))
                })
            {
                let id = field(map, "id");
                let key = field(map, "key");
                if id.is_some() && key.is_some() {
                    return Err("Reference has both id and key".into());
                }
                if let Some(id) = id {
                    out.push(Reference::Id(
                        Uuid::parse_str(id.as_str().ok_or("Reference id must be string")?)
                            .map_err(|_| "Invalid reference UUID")?,
                    ));
                } else if let Some(key) = key {
                    out.push(reference(
                        key.as_str().ok_or("Reference key must be string")?,
                    )?);
                } else {
                    return Err("Reference requires id or key".into());
                }
                if let Some(link) = field(map, "link")
                    && !link.is_string()
                {
                    return Err("Reference link must be string".into());
                }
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

/// What a note requires (`required_references`): the list, or unknown and why. Unknown is not
/// nothing: such a note may require anything, so it stops each answer that needs all of a
/// campaign's requirements, and the answer names its file. It has no `ok()`: a caller says
/// what unknown means for its answer.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub enum Requirements {
    Known(Vec<Reference>),
    Unknown(String),
}

impl Requirements {
    /// For a caller that stops on unknown with its reason, as an error.
    pub fn or_stop(self) -> Result<Vec<Reference>, String> {
        match self {
            Self::Known(references) => Ok(references),
            Self::Unknown(reason) => Err(reason),
        }
    }
}

/// Required content references, excluding provenance and optional selections.
/// Engine contract names are not content entry references. The one answer for a valid note,
/// a broken note whose fields were read, and a note whose `splat_requires` was not read.
pub fn required_references(entry: &Entry) -> Requirements {
    if let Some(flag) = entry
        .flags
        .iter()
        .find(|flag| flag.kind == layout::FlagKind::Unread(layout::Field::Requires))
    {
        return Requirements::Unknown(format!("{}: {}", entry.path, flag.message));
    }
    match entry.fields.references() {
        Ok(mut result) => {
            result.extend(entry.inventory.iter().map(|row| row.item.clone()));
            Requirements::Known(result)
        }
        Err(reason) => Requirements::Unknown(reason),
    }
}

fn field_references(fields: &Mapping) -> Result<Vec<Reference>, String> {
    if let Some(raw) = fields
        .get("splat_requires")
        .and_then(Value::as_sequence)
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

pub fn validate(entries: &[Entry]) -> Report {
    validate_all(&entries.iter().collect::<Vec<_>>())
}

/// [`validate`] for entries that are not held in one slice, such as the Library's notes.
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
        let mut error = |path: &str, message: String| {
            report.errors.push(Diagnostic {
                path: path.into(),
                message,
            })
        };
        if ["package", "campaign"].contains(&e.kind.as_str()) {
            match e
                .fields
                .get("splat_namespace")
                .and_then(Value::as_str)
                .ok_or_else(|| "splat_namespace must be a string".to_owned())
            {
                Ok(ns) => {
                    if !namespaces.insert(ns) {
                        error(&e.path, format!("Duplicate namespace {ns}"))
                    }
                }
                Err(msg) => error(&e.path, msg),
            }
        }
    }
    let resolve = |r: &Reference| match r {
        Reference::Id(id) => ids.get(id).copied(),
        Reference::Key(k) => keys.get(k).copied(),
    };
    validate_contents(entries, resolve, &mut report);
    report.limitations.push("Read-only structural/reference validation. Nested mechanics, ownership, rule selection, and runtime semantics are not fully validated. This structural check does not compile or execute mechanics; executable_entries is zero. Use verify-content --executable for the bounded execution profiles.".into());
    report
}

/// A duplicate is reported on each file after the first, in catalogue order.
pub fn validate_identity(entry: &Entry, later_id: bool, later_key: bool, report: &mut Report) {
    if later_id {
        report.errors.push(Diagnostic {
            path: entry.path.clone(),
            message: format!("Duplicate UUID {}", entry.id),
        });
    }
    if later_key && let Some(key) = &entry.key {
        report.errors.push(Diagnostic {
            path: entry.path.clone(),
            message: format!("Duplicate key {key}"),
        });
    }
}

/// Validation of a note's own fields. The catalogue that resolves the
/// references can change even when the fields are still the same.
#[derive(Clone, Debug, Default, PartialEq)]
struct FieldChecks {
    errors: Vec<String>,
    targets: Vec<Reference>,
}

fn check_fields(fields: &Mapping) -> FieldChecks {
    let mut checks = FieldChecks::default();
    let mut required_fields: Vec<_> = fields
        .iter()
        .filter(|(key, _)| key.as_str().is_some_and(|key| key.starts_with("splat_")))
        .collect();
    // Provenance is optional: deleting the original must not invalidate a copy.
    // These removals keep Mapping::remove's order: the last field takes the gap.
    for name in ["splat_optional", "splat_reading", "splat_origin"] {
        if let Some(at) = required_fields
            .iter()
            .position(|(key, _)| key.as_str() == Some(name))
        {
            required_fields.swap_remove(at);
        }
    }
    if let Some(origin) = field(fields, "splat_origin")
        && let Err(msg) = references(origin, &mut Vec::new())
    {
        checks.errors.push(msg);
    }
    if let Some(optional) = field(fields, "splat_optional")
        && let Err(msg) = references(optional, &mut Vec::new())
    {
        checks.errors.push(msg);
    }
    // The fields are named splat_*, so the top level is never a reference itself.
    if let Err(msg) = required_fields
        .into_iter()
        .try_for_each(|(_, value)| references(value, &mut checks.targets))
    {
        checks.errors.push(msg)
    }
    checks
}

/// Check one file against the same catalogue as a full validation. The caller keeps the
/// identity, key and namespace checks, which belong to the catalogue rather than its bodies.
pub fn validate_contents<'a>(
    entries: &[&Entry],
    resolve: impl Fn(&Reference) -> Option<&'a Entry>,
    report: &mut Report,
) {
    let mut error = |path: &str, message: String| {
        report.errors.push(Diagnostic {
            path: path.into(),
            message,
        })
    };
    for &e in entries {
        let checks = e.fields.validation();
        for message in &checks.errors {
            error(&e.path, message.clone());
        }
        for r in checks
            .targets
            .iter()
            .chain(e.inventory.iter().map(|row| &row.item))
        {
            if resolve(r).is_none() {
                error(&e.path, format!("Unresolved reference {r:?}"))
            }
        }
        if e.kind == "encounter_group"
            && let Ok(group) = encounter_group::EncounterGroup::of(e)
        {
            for member in &group.members {
                if resolve(&member.creature).is_some_and(|entry| entry.kind != "creature") {
                    error(
                        &e.path,
                        format!("{} must reference a creature entry", member.creature),
                    );
                }
            }
            if let Some(owner) = group.encounter
                && resolve(&Reference::Id(owner)).is_some_and(|entry| entry.kind != "encounter")
            {
                error(
                    &e.path,
                    format!("A group’s encounter {owner} must reference an encounter entry"),
                );
            }
        }
        if let Some(character) = e.fields.get("splat_character") {
            match serde_yaml_ng::from_value::<character::Sheet>(character.clone()) {
                Ok(sheet) => {
                    for spell in sheet.spells.values() {
                        if resolve(&Reference::Id(spell.entry.id))
                            .is_some_and(|e| e.kind != "spell")
                        {
                            error(
                                &e.path,
                                format!("{} must reference a spell entry", spell.name),
                            );
                        }
                    }
                }
                Err(message) => error(&e.path, message.to_string()),
            }
        }
        for row in &e.inventory {
            if let Some(item) = resolve(&row.item) {
                if !["item", "container"].contains(&item.kind.as_str()) {
                    error(
                        &e.path,
                        format!("Inventory {} must reference item or container", row.key),
                    )
                }
                if item.kind == "container" && row.quantity != 1 {
                    error(
                        &e.path,
                        "Container setup placements require quantity one".into(),
                    )
                }
                if e.inventory_containers.contains(&row.key) {
                    if row.quantity != 1 {
                        error(&e.path, "Populated containers require quantity one".into())
                    }
                    if item.kind == "container" {
                        error(
                            &e.path,
                            "Referenced setup and local contents cannot merge".into(),
                        )
                    }
                    if item
                        .fields
                        .get("splat_item")
                        .and_then(Value::as_mapping)
                        .and_then(|m| field(m, "containment"))
                        .is_none()
                    {
                        error(&e.path, format!("{} is not a container item", row.key))
                    }
                }
            }
        }
        if let Some(details) = e.fields.get("splat_inventory_details") {
            if let Some(details) = details.as_mapping() {
                for (key, detail) in details {
                    let Some(row) = key
                        .as_str()
                        .and_then(|key| e.inventory.iter().find(|r| r.key == key))
                    else {
                        error(
                            &e.path,
                            format!("Inventory details name unknown row {key:?}"),
                        );
                        continue;
                    };
                    let Some(detail) = detail.as_mapping() else {
                        error(&e.path, "Inventory details must be a mapping".into());
                        continue;
                    };
                    let Some(resources) = field(detail, "resources") else {
                        continue;
                    };
                    let Some(resources) = resources.as_mapping() else {
                        error(&e.path, "Item resource amounts must be a mapping".into());
                        continue;
                    };
                    if row.quantity != 1 {
                        error(
                            &e.path,
                            format!("Per-item resources require quantity one: {}", row.key),
                        );
                    }
                    let Some(mut item) = resolve(&row.item) else {
                        continue;
                    };
                    if item.kind == "container" {
                        let mut underlying = Vec::new();
                        if let Some(value) = item.fields.get("splat_item") {
                            let _ = references(value, &mut underlying);
                        }
                        let Some(definition) = underlying.first().and_then(&resolve) else {
                            continue;
                        };
                        item = definition;
                    }
                    let pools = item
                        .fields
                        .get("splat_resources")
                        .and_then(Value::as_mapping);
                    for (pool, amount) in resources {
                        let definition =
                            pools.and_then(|m| m.get(pool)).and_then(Value::as_mapping);
                        match definition {
                            None => {
                                error(&e.path, format!("Unknown item pool {}.{pool:?}", row.key))
                            }
                            Some(definition) => {
                                let max = field(definition, "max").and_then(Value::as_u64);
                                if amount
                                    .as_u64()
                                    .is_none_or(|amount| max.is_some_and(|max| amount > max))
                                {
                                    error(
                                        &e.path,
                                        format!("Invalid item pool amount {}.{pool:?}", row.key),
                                    );
                                }
                            }
                        }
                    }
                }
            } else {
                error(&e.path, "splat_inventory_details must be a mapping".into());
            }
        }
    }
    // Setup contents may reference another setup; detect cycles across notes.
    fn setup_cycle<'a>(
        entry: &Entry,
        resolve: &impl Fn(&Reference) -> Option<&'a Entry>,
        active: &mut BTreeSet<Uuid>,
        done: &mut BTreeSet<Uuid>,
    ) -> bool {
        if done.contains(&entry.id) {
            return false;
        }
        if !active.insert(entry.id) {
            return true;
        }
        for row in &entry.inventory {
            if let Some(target) = resolve(&row.item)
                && target.kind == "container"
                && setup_cycle(target, resolve, active, done)
            {
                return true;
            }
        }
        active.remove(&entry.id);
        done.insert(entry.id);
        false
    }
    let mut done = BTreeSet::new();
    for entry in entries.iter().filter(|e| e.kind == "container") {
        if setup_cycle(entry, &resolve, &mut BTreeSet::new(), &mut done) {
            error(&entry.path, "Container setup reference cycle".into());
        }
        let mut underlying = Vec::new();
        if let Some(value) = entry.fields.get("splat_item")
            && let Err(message) = references(value, &mut underlying)
        {
            error(&entry.path, message);
        }
        if underlying.len() != 1
            || underlying.first().and_then(&resolve).is_none_or(|e| {
                e.kind != "item"
                    || e.fields
                        .get("splat_item")
                        .and_then(Value::as_mapping)
                        .and_then(|m| field(m, "containment"))
                        .is_none()
            })
        {
            error(
                &entry.path,
                "Container setup must reference one item with containment".into(),
            );
        }
    }
    const KNOWN_FIELDS: &[&str] = &[
        "splat_reading",
        "splat_actions",
        "splat_character",
        "splat_import",
        "splat_conversion",
        "splat_contracts",
        "splat_clauses",
        "splat_attack_options",
        "splat_attack_bindings",
        "splat_stat_policy",
        "splat_budgets",
        "splat_creature",
        "splat_effect",
        "splat_external",
        "splat_effects",
        "splat_encounter",
        "splat_encounter_group",
        "splat_world",
        "splat_forms",
        "splat_health",
        "splat_hit_dice",
        "splat_dndbeyond_ids",
        "splat_id",
        "splat_import_form",
        "splat_import_moves",
        "splat_import_routes",
        "splat_initial",
        "splat_inventory_details",
        "splat_item",
        "splat_key",
        "splat_in_play",
        "splat_kind",
        "splat_languages",
        "splat_limits",
        "splat_members",
        "splat_name",
        "splat_namespace",
        "splat_optional",
        "splat_origin",
        "splat_packages",
        "splat_parameters",
        "splat_party",
        "splat_placement",
        "splat_dndbeyond_campaign_id",
        "splat_dndbeyond_campaign_name",
        "splat_proficiencies",
        "splat_relationships",
        "splat_requires",
        "splat_requires_mechanics",
        "splat_resources",
        "splat_rule",
        "splat_rule_choices",
        "splat_rule_group",
        "splat_run_settings",
        "splat_schema",
        "splat_seed",
        "splat_senses",
        "splat_sequence",
        "splat_sources",
        "splat_spell",
        "splat_stats",
        "splat_strategy",
        "splat_traits",
        "splat_reference",
    ];
    for entry in entries {
        for key in entry.fields.keys().filter_map(Value::as_str) {
            if key.starts_with("splat_") && !KNOWN_FIELDS.contains(&key) {
                report.warnings.push(Diagnostic{path:entry.path.clone(),message:format!("Unknown field {key} preserved; structured editing and execution are unavailable")});
            }
        }
    }
}

/// Replace only named top-level fields; all other bytes, comments and body stay intact.
pub fn patch_fields(
    text: &str,
    changes: &[(&str, Option<serde_yaml_ng::Value>)],
) -> Result<String, String> {
    let prefix = if text.starts_with('\u{feff}') {
        "\u{feff}"
    } else {
        ""
    };
    let raw = text.trim_start_matches('\u{feff}');
    let newline = if raw.starts_with("---\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let start = format!("---{newline}");
    let raw = raw.strip_prefix(&start).ok_or("Missing frontmatter")?;
    let end = format!("{newline}---");
    let index = raw.find(&end).ok_or("Missing frontmatter end")?;
    let front = &raw[..index];
    let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(front).map_err(|e| e.to_string())?;
    let map = value.as_mapping().ok_or("Frontmatter must be a mapping")?;
    let lines: Vec<_> = front.split(newline).collect();
    let mut remove = std::collections::BTreeSet::new();
    let mut replacements = BTreeMap::new();
    let mut appended = Vec::new();
    let mut expected = map.clone();
    for (key, value) in changes {
        if let Some(value) = value {
            expected.insert((*key).into(), value.clone());
        } else {
            expected.remove(*key);
        }
        let encoded = if let Some(value) = value {
            let mut field = Mapping::new();
            field.insert((*key).into(), value.clone());
            serde_yaml_ng::to_string(&field)
                .map_err(|e| e.to_string())?
                .trim_end()
                .replace('\n', newline)
        } else {
            String::new()
        };
        if map.contains_key(*key) {
            let matches: Vec<_> = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| {
                    if line.starts_with([' ', '\t', '#', '-']) {
                        return false;
                    }
                    line.split_once(':').is_some_and(|(raw, _)| {
                        serde_yaml_ng::from_str::<Value>(raw)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .as_deref()
                            == Some(key)
                    })
                })
                .map(|(i, _)| i)
                .collect();
            if matches.len() != 1 {
                return Err(format!(
                    "Cannot safely edit {key}. Use a plain, unquoted top-level field in Markdown first."
                ));
            }
            let start = matches[0];
            if let Some(value) = value
                && !value.is_mapping()
                && !value.is_sequence()
                && map
                    .get(*key)
                    .is_some_and(|v| !v.is_mapping() && !v.is_sequence())
            {
                let line = lines[start];
                let colon = line.find(':').unwrap() + 1;
                let raw = &line[colon..];
                if !raw.trim_start().starts_with(['|', '>']) {
                    let mut quote = None;
                    let mut escaped = false;
                    let mut comment = raw.len();
                    for (at, ch) in raw.char_indices() {
                        if ch == '#'
                            && quote.is_none()
                            && (at == 0 || raw.as_bytes()[at - 1].is_ascii_whitespace())
                        {
                            comment = at;
                            break;
                        }
                        if !escaped && matches!(ch, '\'' | '"') {
                            if quote == Some(ch) {
                                quote = None;
                            } else if quote.is_none() {
                                quote = Some(ch);
                            }
                        }
                        escaped = ch == '\\' && !escaped;
                    }
                    let old = &raw[..comment];
                    let begin = colon + old.len() - old.trim_start().len();
                    let end = colon + old.trim_end().len();
                    let scalar = serde_yaml_ng::to_string(value).map_err(|e| e.to_string())?;
                    if !scalar.trim_end().contains('\n') {
                        let mut updated = line.to_string();
                        let encoded = format!(
                            "{}{}",
                            if raw.is_empty() { " " } else { "" },
                            scalar.trim_end()
                        );
                        updated.replace_range(begin..end.max(begin), &encoded);
                        replacements.insert(start, updated);
                        continue;
                    }
                }
            }
            let mut stop = start + 1;
            while stop < lines.len() {
                let line = lines[stop];
                if !line.is_empty() && !line.starts_with([' ', '\t', '-', '#']) {
                    break;
                }
                // Keep comments and blank lines; removing a changed field's data is intentional.
                if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
                    remove.insert(stop);
                }
                stop += 1;
            }
            remove.insert(start);
            if value.is_some() {
                replacements.insert(start, encoded);
            }
        } else if value.is_some() {
            appended.push(encoded);
        }
    }
    // The first fields replace an empty YAML mapping. Appending to it would
    // leave two mappings in the same property block.
    if front == "{}" && !appended.is_empty() {
        remove.insert(0);
    }
    let mut output = format!("{prefix}{start}");
    for (i, line) in lines.iter().enumerate() {
        if let Some(replacement) = replacements.get(&i) {
            output.push_str(replacement);
            output.push_str(newline);
        } else if !remove.contains(&i) {
            output.push_str(line);
            output.push_str(newline);
        }
    }
    for encoded in appended {
        output.push_str(&encoded);
        output.push_str(newline);
    }
    output.push_str(raw[index + newline.len()..].as_ref());
    let result = output
        .trim_start_matches('\u{feff}')
        .strip_prefix(&start)
        .ok_or("Missing frontmatter")?;
    let end = result.find(&end).ok_or("Missing frontmatter end")?;
    let checked: Mapping = serde_yaml_ng::from_str(&result[..end]).map_err(|e| e.to_string())?;
    if checked != expected {
        return Err("Edit changed another property. The file was kept.".into());
    }
    Ok(output)
}

pub fn read_directory(root: &Path) -> Result<(Vec<Entry>, Vec<Diagnostic>), String> {
    read_folder(root).map(|folder| (folder.entries.clone(), folder.errors.clone()))
}

/// `text` up to the first line that starts with `start`, without that line's newline.
/// The same as `text.split("\n{start}").next()`, but fast in unoptimized builds.
fn before_line<'a>(text: &'a str, start: &str) -> &'a str {
    let mut at = 0;
    while let Some(newline) = text[at..].find('\n') {
        let line = at + newline + 1;
        if text[line..].starts_with(start) {
            return &text[..line - 1];
        }
        at = line;
    }
    text
}

/// Whether a line of `text` starts with `start`, as `text.lines().any(..)` would say.
fn has_line(text: &str, start: &str) -> bool {
    text.starts_with(start) || before_line(text, start).len() != text.len()
}

/// One reading of a folder: its notes, and the text of every Markdown file in it.
/// The same folder read again with the same texts gives the same shared `Folder`.
#[derive(Debug)]
pub struct Folder {
    /// Each Markdown file read, by path in the folder, with its text and whether it has
    /// Splat fields. A file that is not a note can still explain a problem with one.
    texts: Vec<(String, Text, bool)>,
    /// Problems found while walking, before any note was parsed.
    walked: Vec<Diagnostic>,
    by_path: std::collections::HashMap<String, usize>,
    pub entries: Vec<Entry>,
    pub errors: Vec<Diagnostic>,
    /// What was read of each note in `errors` that failed a check after its fields were read
    /// (`Failed::known`), by path. A note in `errors` that is not here is of unknown content.
    broken: std::collections::BTreeMap<String, Entry>,
    /// Which reading this is: a new one each time the folder is parsed, the same while a
    /// reading is reused because no text changed. A cache built from readings compares these,
    /// never addresses, which a freed reading can hand to the next one.
    generation: u64,
    /// What each file in `texts` uses (`uses::of_file`), in the same order. A file whose text
    /// is the same as in the folder's last reading keeps that reading's list unread.
    uses: Vec<Arc<[uses::UseTarget]>>,
    /// The files in `texts` that use each target: the index `users` reads.
    users: std::collections::HashMap<uses::UseTarget, Vec<usize>>,
    /// How many files this reading read for their uses: the files that changed since the last.
    uses_read: usize,
    /// Each entry's place in `entries`, by path (`note`).
    entry_at: std::collections::HashMap<String, usize>,
}

/// A file's text, or for an ordinary note only enough to see that it changed.
/// A vault can hold thousands of ordinary notes that Splat never shows.
#[derive(Debug, PartialEq)]
enum Text {
    Kept(Arc<str>),
    Digest(u64, usize),
}

impl Text {
    fn digest(text: &str) -> Self {
        use std::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        hasher.write(text.as_bytes());
        Self::Digest(hasher.finish(), text.len())
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Kept(text) => Some(text),
            Self::Digest(..) => None,
        }
    }
}

impl Folder {
    /// Which reading this is. See `generation` on the struct.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Markdown files without a usable entry. A file link can still name one of them.
    pub fn other_paths(&self) -> impl Iterator<Item = &str> {
        self.by_path
            .keys()
            .filter(|path| !self.entry_at.contains_key(*path))
            .map(String::as_str)
    }

    /// The notes in `errors` whose facts are known: each is what a valid note with its fields
    /// would be. A caller asks them what it asks a valid note, and blocks what they name.
    pub fn broken(&self) -> impl Iterator<Item = &Entry> {
        self.broken.values()
    }

    /// The broken note at this path, when its facts are known.
    pub fn known(&self, path: &str) -> Option<&Entry> {
        self.broken.get(path)
    }

    /// The problems of files of which nothing is known: such a file may be any note and may
    /// require anything, so it stops every answer that needs all notes.
    pub fn unknown(&self) -> impl Iterator<Item = &Diagnostic> {
        self.errors
            .iter()
            .filter(|error| !self.broken.contains_key(&error.path))
    }

    /// The first file that may require any entry: one of which nothing is known (`unknown`),
    /// or a note whose requirements cannot be read (`uses::UseTarget::Anything`). While one
    /// stands, nothing may drop a choice that a note of the campaign could need.
    pub fn may_require_anything(&self) -> Option<&str> {
        self.unknown()
            .map(|error| error.path.as_str())
            .chain(self.users(&uses::UseTarget::Anything))
            .next()
    }

    /// The paths of the files that use `target` (`uses::of_file`): a note or a plain file.
    pub fn users(&self, target: &uses::UseTarget) -> impl Iterator<Item = &str> {
        self.users
            .get(target)
            .into_iter()
            .flatten()
            .map(|&at| self.texts[at].0.as_str())
    }

    /// The note at this path: a valid entry, or a broken note whose facts are known.
    pub fn note(&self, path: &str) -> Option<&Entry> {
        self.entry_at
            .get(path)
            .map(|&at| &self.entries[at])
            .or_else(|| self.broken.get(path))
    }

    /// How many files this reading read for their uses (tests): one after one file changed.
    pub fn uses_read(&self) -> usize {
        self.uses_read
    }

    /// The text of a note, or of a file with a problem, as this reading saw it.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.texts[*self.by_path.get(path)?].1.as_str()
    }

    /// Share the original bytes with a reader that keeps this note after the folder load.
    pub fn shared_text(&self, path: &str) -> Option<Arc<str>> {
        match &self.texts[*self.by_path.get(path)?].1 {
            Text::Kept(text) => Some(Arc::clone(text)),
            Text::Digest(..) => None,
        }
    }
}

/// A file can vanish between listing and reading, because a save replaces it through a
/// temporary file. That file is simply no longer there, and the load goes on.
fn unless_vanished<T>(result: std::io::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(crate::file_fault::cause(&error)),
    }
}

pub struct WalkFault<'a> {
    pub path: &'a Path,
    pub message: String,
}

type WalkItem<'a> = Result<PathBuf, WalkFault<'a>>;

/// Visit visible files in sorted depth-first order, skipping symbolic links below the root.
/// Returns an error when the root cannot be listed. Sends other errors to `visit`.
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
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        {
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

/// What marks a Markdown file as a Splat note, or the problem with a missing marker.
fn splat_fields(text: &str) -> Result<bool, &'static str> {
    let text = text.trim_start_matches('\u{feff}');
    // Most notes have no CR. Replacing still copies and scans every byte.
    let text = if text.as_bytes().contains(&b'\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    if let Some(frontmatter) = text.strip_prefix("---\n") {
        let frontmatter = before_line(frontmatter, "---");
        if has_line(frontmatter, "splat_") {
            return Ok(true);
        }
        if ["schema:", "id:", "kind:"]
            .iter()
            .all(|key| has_line(frontmatter, key))
        {
            return Err(
                "Line 2: These fields look like Splat content. Restore their splat_ prefixes.",
            );
        }
    } else if text.trim_start().starts_with("splat_") {
        return Err("Line 1: Splat fields need an opening --- line.");
    }
    Ok(false)
}

/// Whether a file is a note: its extension is `md`, in any case (`Harbor.MD`). The one rule for
/// every scan of a campaign or a package and for the stamp walk that follows their changes
/// (`world::stamps`), so a file a scan reads is a file the walk stamps.
pub fn is_note_file(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// How a folder's reading takes a Markdown file: as a Splat note (its properties have a
/// `splat_` line), or not, with the problems it names in the file. The one rule for a whole
/// folder ([`read_folder`]) and for one changed file.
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

/// [`read_directory`], shared: later reads of unchanged notes return the same `Folder`.
pub fn read_folder(root: &Path) -> Result<Arc<Folder>, String> {
    #[cfg(any(test, feature = "test-support"))]
    work::walk_folder();
    // Pages name some folders by their canonical path. Both names share one reading.
    let key = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    // Pages often read the same folder at the same time. The later ones wait and reuse it.
    let reading = read_cache::reading(&key);
    let _reading = reading
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut texts = Vec::new();
    let mut walked = Vec::new();
    let previous = read_cache::last(&key);
    let mut links = Vec::new();
    let relative = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    walk_files(root, &mut |file| {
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
        let fields = splat_fields(&text);
        if let Err(message) = fields {
            report(WalkFault {
                path: &path,
                message: message.into(),
            });
        }
        let name = relative(&path);
        // A repair needs a faulty file's full text too. An unchanged
        // entry's body can still borrow the previous bytes. Keep one copy.
        let old = previous
            .as_ref()
            .and_then(|p| p.by_path.get(&name).map(|&at| &p.texts[at].1));
        let (kept, same) = if fields == Ok(false) {
            let digest = Text::digest(&text);
            let same = Some(&digest) == old;
            (digest, same)
        } else if let Some(Text::Kept(source)) = old
            && source.as_ref() == text
        {
            (Text::Kept(Arc::clone(source)), true)
        } else {
            (Text::Kept(Arc::from(text.as_str())), false)
        };
        let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
        links.push((!same).then(|| uses::of_file(&text, folder, None)));
        texts.push((name, kept, fields == Ok(true)));
    })
    .map_err(crate::file_fault::on_read(root))?;
    if let Some(found) = read_cache::find(&key, &texts, &walked) {
        return Ok(found);
    }
    // The walk compared the full text. Reuse only valid notes whose
    // fields cannot change with their neighbours. A broken note needs
    // its diagnostic again, even when we know some of its fields.
    let reusable = |path: &str| {
        let folder = previous.as_ref()?;
        let entry = &folder.entries[*folder.entry_at.get(path)?];
        (!list_formats::resolves_fields(entry)).then_some(entry)
    };
    let files: Vec<_> = texts
        .iter()
        .zip(&links)
        .filter_map(|((path, text, note), links)| match (text, note) {
            (Text::Kept(text), true) => {
                let kept = if links.is_none() {
                    reusable(path)
                } else {
                    None
                };
                Some((path, text, kept))
            }
            _ => None,
        })
        .collect();
    let fields = fields::FieldPool::default();
    // Small folders are often already being read on a worker. Avoid a round
    // trip through the shared pool for a handful of notes. Keep traversal order.
    let parse = |(path, text, kept): &(&String, &Arc<str>, Option<&Entry>)| {
        #[cfg(feature = "test-support")]
        work::entry_work(work::EntryWork::Compare);
        if let Some(entry) = *kept {
            return Ok(entry.clone());
        }
        #[cfg(not(feature = "test-support"))]
        {
            let source = SharedText::from(Arc::clone(text));
            Entry::read_text(path, text, Some(&source))
        }
        #[cfg(feature = "test-support")]
        {
            Entry::read_cached(path, text, &fields)
        }
    };
    let parsed: Vec<_> = if files.iter().filter(|f| f.2.is_none()).nth(31).is_none() {
        files.iter().map(parse).collect()
    } else {
        files.par_iter().map(parse).collect()
    };
    let mut entries = Vec::new();
    let mut errors = walked.clone();
    let mut known = Vec::new();
    for (result, (path, _, _)) in parsed.into_iter().zip(&files) {
        match result {
            Ok(entry) => entries.push(entry),
            Err(failed) => {
                errors.push(Diagnostic {
                    path: (*path).clone(),
                    message: failed.message,
                });
                known.extend(failed.known.map(|entry| *entry));
            }
        }
    }
    let by_path: std::collections::HashMap<_, _> = texts
        .iter()
        .enumerate()
        .map(|(at, (path, _, _))| (path.clone(), at))
        .collect();
    let readable = formats::Readable::new(&entries);
    // A broken note is known only when it names what it requires by id (`Entry::whole`): it
    // needs no link resolved, so its reading costs nothing per readable note.
    for entry in &mut entries {
        let source = texts[by_path[&entry.path]].1.as_str().unwrap_or_default();
        list_formats::resolve(entry, &readable, source);
    }
    drop(readable);
    let broken: std::collections::BTreeMap<String, Entry> = known
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    // Each file's uses: a changed note adds its reference fields to its links; an unchanged
    // file keeps the last reading's list. Then the index by target.
    let notes: std::collections::HashMap<&str, &Entry> = entries
        .iter()
        .chain(broken.values())
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut uses_read = 0;
    let file_uses: Vec<Arc<[uses::UseTarget]>> = texts
        .iter()
        .zip(links)
        .map(|((path, _, splat), links)| match links {
            Some(mut links) => {
                uses_read += 1;
                if let Some(entry) = notes.get(path.as_str()) {
                    let fields = uses::of_file("", "", Some(entry));
                    links.extend(fields);
                    links.sort_unstable();
                    links.dedup();
                } else if *splat {
                    // A Splat note of which nothing is known may require anything.
                    links.push(uses::UseTarget::Anything);
                }
                Arc::from(links)
            }
            None => {
                let previous = previous.as_deref().expect("a kept list has a last reading");
                previous.uses[previous.by_path[path]].clone()
            }
        })
        .collect();
    drop(notes);
    for entry in &mut entries {
        // Even a no-op mutable borrow would copy the shared entry.
        if !entry.fields.is_packed() {
            entry.fields.pack(&fields, false);
        }
    }
    let entry_at = entries
        .iter()
        .enumerate()
        .map(|(at, entry)| (entry.path.clone(), at))
        .collect();
    let mut users: std::collections::HashMap<uses::UseTarget, Vec<usize>> =
        std::collections::HashMap::new();
    for (at, targets) in file_uses.iter().enumerate() {
        for target in targets.iter() {
            users.entry(target.clone()).or_default().push(at);
        }
    }
    static READINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let folder = Arc::new(Folder {
        texts,
        walked,
        by_path,
        entries,
        errors,
        broken,
        generation: READINGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        uses: file_uses,
        users,
        uses_read,
        entry_at,
    });
    read_cache::keep(key, folder.clone());
    Ok(folder)
}

/// Several pages read the same folders. Parsing is most of the work, so the last result
/// for each folder is kept. It is reused only when every Markdown file's text is the same.
mod read_cache {
    use super::{Diagnostic, Folder, Text};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    pub(super) type Key = PathBuf;

    /// Enough for every package and campaign in use; tests make many temporary folders.
    const LIMIT: usize = 64;

    static CACHE: Mutex<Option<HashMap<Key, Arc<Folder>>>> = Mutex::new(None);
    static READING: Mutex<Option<HashMap<Key, Arc<Mutex<()>>>>> = Mutex::new(None);

    /// The lock held while one folder is read. Parsing never reads another folder.
    pub(super) fn reading(key: &Key) -> Arc<Mutex<()>> {
        let mut locks = READING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let locks = locks.get_or_insert_with(HashMap::new);
        if locks.len() >= LIMIT && !locks.contains_key(key) {
            // A lock still held elsewhere stays shared through its Arc.
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        locks.entry(key.clone()).or_default().clone()
    }

    /// The folder's last reading, whatever its texts.
    pub(super) fn last(key: &Key) -> Option<Arc<Folder>> {
        CACHE.lock().ok()?.as_ref()?.get(key).cloned()
    }

    pub(super) fn find(
        key: &Key,
        texts: &[(String, Text, bool)],
        walked: &[Diagnostic],
    ) -> Option<Arc<Folder>> {
        let found = CACHE.lock().ok()?.as_ref()?.get(key)?.clone();
        (found.texts.as_slice() == texts && found.walked.as_slice() == walked).then_some(found)
    }

    pub(super) fn keep(key: Key, folder: Arc<Folder>) {
        if let Ok(mut cache) = CACHE.lock() {
            let cache = cache.get_or_insert_with(HashMap::new);
            if cache.len() >= LIMIT
                && !cache.contains_key(&key)
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, folder)| folder.generation)
                    .map(|(key, _)| key.clone())
            {
                cache.remove(&oldest);
            }
            cache.insert(key, folder);
        }
    }
}
