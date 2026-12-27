//! Schema-2 notes: their flat properties, model edits, and the writer. Loading never writes files.
use super::{
    DataFence, Entry, Mapping, Value,
    layout::{Field, Flag, FlagKind},
    links::{Inside, LinkText, fold},
    patch_fields, yaml,
};
use super::{Yaml, list_formats, stat_blocks};
use std::collections::HashMap;
use uuid::Uuid;

// Declare each key once. Copies, link checks and edits need the same reference shapes
// as the reader and writer. Stat block and aliases predate the usual property spelling.
macro_rules! world_properties {
    (single: $($single:literal),+; many: $($many:literal),+; text: $($text:literal),+;) => {
        pub const WORLD_REFERENCES: [&str; ["creature", $($single),+].len()] =
            ["creature", $($single),+];
        pub const WORLD_LISTS: &[&str] = &[$($many),+];

        pub const WORLD_FIELDS: &[(&str, &str)] = &[
            ("type", "splat_type"),
            ("status", "splat_status"),
            ("creature", "splat_stat_block"),
            $(($single, concat!("splat_", $single)),)+
            $(($many, concat!("splat_", $many)),)+
            $(($text, concat!("splat_", $text)),)+
            ("relationships", "splat_relationships"),
            ("aliases", "aliases"),
        ];
    };
}

world_properties! {
    single: "in", "home", "controlled_by", "leader", "related_storyline", "quest_giver",
        "parent_storyline";
    many: "part_of", "connected_locations", "allies", "rivals", "territory", "participants",
        "caused_by", "involved_parties", "relevant_locations";
    text: "when", "until", "occupation", "species", "pronouns", "disposition", "role", "image",
        "visibility", "category", "population", "government", "environment", "outcome", "priority",
        "reward";
}

fn bare_link(value: &Value) -> Option<Value> {
    let [inner] = value.as_sequence()?.as_slice() else {
        return None;
    };
    let [Value::String(name)] = inner.as_sequence()?.as_slice() else {
        return None;
    };
    Some(format!("[[{name}]]").into())
}

fn text_list(value: &Value) -> bool {
    value.is_null()
        || value.is_string()
        || value
            .as_sequence()
            .is_some_and(|a| a.iter().all(Value::is_string))
}

fn world_value(key: &str, mut value: Value) -> Option<Value> {
    if key == "type" {
        return value
            .as_str()
            .filter(|s| type_word(s))
            .map(|s| s.to_lowercase().into());
    }
    let links = WORLD_LISTS.contains(&key);
    let single = WORLD_REFERENCES.contains(&key);
    if (single || links)
        && let Some(link) = bare_link(&value)
    {
        value = link;
    }
    if links || matches!(key, "aliases" | "relationships") {
        if links && let Value::Sequence(items) = &mut value {
            for item in items {
                if let Some(link) = bare_link(item) {
                    *item = link;
                }
            }
        }
        return text_list(&value).then(|| match value {
            Value::String(_) => Value::Sequence(vec![value]),
            Value::Null => Value::Sequence(Vec::new()),
            list => list,
        });
    }
    (value.is_string() || value.is_null()).then_some(value)
}

fn world_field(key: &str) -> Field {
    match key {
        "status" => Field::Status,
        "when" => Field::When,
        "until" => Field::Until,
        "part_of" => Field::PartOf,
        "tags" => Field::Tags,
        _ => WORLD_FIELDS
            .iter()
            .position(|(name, _)| *name == key)
            .map_or(Field::Other, Field::World),
    }
}

pub fn unread_world<'a>(entry: &'a Entry, key: &str) -> Option<&'a Flag> {
    if entry.flags.is_empty() {
        return None;
    }
    let kind = FlagKind::Unread(world_field(key));
    entry.flags.iter().find(|flag| flag.kind == kind)
}

fn world_fault(key: &'static str, line: usize, text: &str) -> Flag {
    let (shown, line) = unread_value(text, line);
    let label = layout_label(key);
    let help = match key {
        "type" => "Use one short word, such as npc or faction.",
        "status" => "Use a short word, such as alive.",
        "creature" => "Use one creature name or link.",
        "home" | "in" => "Use one place name or link.",
        "part_of" => "Write each group as a link, such as [[Arena Guild]].",
        "when" => "Use words such as 120 years ago.",
        "until" => "Use words such as 90 years ago.",
        "aliases" => "Use a list of names.",
        "tags" => "Use a list of tags.",
        "relationships" => "Use a list of named links, such as Mentor of [[Mara]].",
        _ if WORLD_REFERENCES.contains(&key) => "Use one note name or link.",
        _ if WORLD_LISTS.contains(&key) => "Use a list of note names or links.",
        _ => "Use text. Put numbers in quotes.",
    };
    Flag::unread(world_field(key), line, &label, &shown, help)
}

/// The name of a property on the page of a note of this type, from its key in the file.
pub fn property_label(key: &str, kind: &str) -> String {
    let mut fields = WORLD_FIELDS
        .iter()
        .chain(&[("name", "splat_name"), ("tags", "tags")]);
    let Some((field, _)) = fields.find(|(_, file)| *file == key) else {
        return key.to_owned();
    };
    own_label(field, kind).map_or_else(|| layout_label(field), str::to_owned)
}

/// The name that a type of note gives to a property.
pub fn own_label(field: &str, kind: &str) -> Option<&'static str> {
    Some(match (kind, field) {
        ("storyline", "status") => "Party status",
        ("npc", "image") => "Portrait",
        ("location", "image") => "Map",
        ("organization", "image") => "Emblem",
        ("npc", "part_of") => "Member of",
        (_, "in") => "Place",
        _ => return None,
    })
}

fn layout_label(key: &str) -> String {
    match key {
        "creature" => "Stat block".into(),
        "home" => "Home base".into(),
        "role" => "Role in organization".into(),
        "disposition" => "Disposition toward party".into(),
        _ => super::layout::cause_words(&key.replace('_', " ")),
    }
}

/// Whether a note can keep this word as its type.
pub fn type_word(word: &str) -> bool {
    word.len() <= 40
        && word.starts_with(|c: char| c.is_alphabetic())
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
}

pub fn flat_reference(value: &Value) -> Value {
    if let Some(link) = value["link"].as_str() {
        let terms = ["id", "key"]
            .iter()
            .filter_map(|key| value[*key].as_str().map(|v| format!("{key}={v}")))
            .collect::<Vec<_>>();
        if !terms.is_empty() {
            return format!("{link} %% splat {} %%", terms.join(" ")).into();
        }
    }
    value
        .get("key")
        .or_else(|| value.get("id"))
        .or_else(|| value.get("link"))
        .unwrap_or(value)
        .clone()
}

pub(super) fn model_reference(value: Value) -> Value {
    if let Some(raw) = value.as_str() {
        if let Some((link, _)) = raw.split_once(" %% splat ") {
            let mut fields = Mapping::new();
            for key in ["id", "key"] {
                if let Some(value) = list_formats::machine(raw, key) {
                    fields.insert(key.into(), value.into());
                }
            }
            if !fields.is_empty() {
                fields.insert("link".into(), link.into());
                return fields.into();
            }
        }
        if super::resource_key(raw) {
            return Value::Mapping([("key".into(), value)].into_iter().collect());
        }
        if Uuid::parse_str(raw).is_ok() {
            return Value::Mapping([("id".into(), value)].into_iter().collect());
        }
    }
    value
}

pub(super) fn model_references(fields: &mut Mapping) {
    // Not an edit in place: `remove` puts the last field where the origin was, and `insert`
    // puts the origin last. The writer lays out marked data in field order, so this order is
    // part of its output.
    if let Some(value) = fields.remove("splat_origin") {
        fields.insert("splat_origin".into(), model_reference(value));
    }
    if let Some(Value::Sequence(values)) = fields.get_mut("splat_requires") {
        for value in values {
            *value = model_reference(std::mem::take(value));
        }
    }
    if let Some(world) = fields.mapping_mut("splat_world") {
        for key in WORLD_REFERENCES {
            if let Some(value) = world.get_mut(key) {
                *value = model_reference(std::mem::take(value));
            }
        }
    }
}

pub(crate) fn quoted(value: &str) -> String {
    let words: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("“{words}”")
}

pub const SHORT_VALUE: usize = 40;

pub(crate) fn quoted_short(value: &str) -> Option<String> {
    const END: usize = 12;
    let chars: Vec<char> = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.len() <= SHORT_VALUE {
        return None;
    }
    let start: String = chars[..END].iter().collect();
    let end: String = chars[chars.len() - END..].iter().collect();
    Some(format!("“{}…{}”", start.trim_end(), end.trim_start()))
}

fn unread_value(text: &str, key_line: usize) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let shown = |raw: &str| {
        let raw = raw.trim();
        let comment = yaml::comments(raw).first().map_or(0, |at| at.len());
        raw[..raw.len() - comment].trim_end().to_owned()
    };
    let on_key = lines
        .get(key_line.saturating_sub(1))
        .and_then(|line| line.split_once(':'))
        .map(|(_, value)| shown(value))
        .unwrap_or_default();
    if !on_key.is_empty() {
        return (on_key, key_line);
    }
    lines
        .iter()
        .enumerate()
        .skip(key_line)
        // The closing `---` starts with `-` too. The note's text after it is never a value.
        .take_while(|(_, line)| {
            line.trim() != "---"
                && (line.trim().is_empty() || line.starts_with([' ', '\t', '-', '#']))
        })
        .filter_map(|(at, line)| Some((at + 1, shown(line.trim_start().strip_prefix('-')?))))
        .find(|(_, item)| {
            serde_yaml_ng::from_str::<Value>(item).is_ok_and(|value| {
                // `- [[Name]]` reads as a list in a list, and the reader accepts it.
                !value.is_string() && bare_link(&value).is_none()
            })
        })
        .map_or((on_key, key_line), |(line, item)| (item, line))
}

pub const WEIGH_FOR_CHARACTERS: &str = "splat_weigh_for_characters";
pub const WEIGH_FOR_LEVEL: &str = "splat_weigh_for_level";
pub const WEIGH_FOR_MOST: (u64, u64) = (10, 20);
pub const DNDBEYOND_CAMPAIGN_ID: &str = "splat_dndbeyond_campaign_id";
pub const DNDBEYOND_CAMPAIGN_NAME: &str = "splat_dndbeyond_campaign_name";

/// Read both numbers together. No properties means the fallback party is off.
pub fn fallback_party(fields: &super::Fields) -> Result<Option<(u64, u64)>, String> {
    if !fields.contains_key(WEIGH_FOR_CHARACTERS) && !fields.contains_key(WEIGH_FOR_LEVEL) {
        return Ok(None);
    }
    let number = |key: &str, most: u64| {
        let value = fields.get(key);
        if let Some(n) = value.and_then(Value::as_u64)
            && (1..=most).contains(&n)
        {
            return Ok(n);
        }
        let why = if value.is_none() {
            "missing"
        } else {
            "invalid"
        };
        Err(format!(
            "“{key}” is {why}. Use a whole number from 1 to {most}."
        ))
    };
    let count = number(WEIGH_FOR_CHARACTERS, WEIGH_FOR_MOST.0);
    let level = number(WEIGH_FOR_LEVEL, WEIGH_FOR_MOST.1);
    let problem = match (count, level) {
        (Ok(count), Ok(level)) => return Ok(Some((count, level))),
        (Err(a), Err(b)) => format!("{a} {b}"),
        (Err(why), _) | (_, Err(why)) => why,
    };
    Err(format!("Splat ignored the fallback party. {problem}"))
}

/// A campaign setting and the spelling Splat reads for it.
pub(super) fn campaign_setting_key(key: &str) -> Option<&str> {
    match key {
        WEIGH_FOR_CHARACTERS
        | WEIGH_FOR_LEVEL
        | DNDBEYOND_CAMPAIGN_ID
        | DNDBEYOND_CAMPAIGN_NAME => Some(key),
        _ => campaign_folder_key(key),
    }
}

fn campaign_folder_key(key: &str) -> Option<&str> {
    match key {
        "splat_run_storage" => Some("splat_run_folder"),
        "splat_session_storage" => Some("splat_session_folder"),
        "splat_run_folder"
        | "splat_session_folder"
        | "splat_encounter_folder"
        | "splat_group_folder" => Some(key),
        _ => None,
    }
}

/// The YAML reader drops line numbers. Number each possible setting in a
/// temporary copy, then let YAML decide which are keys and which are examples.
fn numbered_settings(yaml: &str, first: usize) -> Option<Value> {
    const BREAKS: [char; 9] = [' ', '\t', '\'', '"', ':', '{', '[', ',', '@'];
    let mut numbered = String::with_capacity(yaml.len());
    for (at, row) in yaml.split_inclusive('\n').enumerate() {
        for word in row.split_inclusive(BREAKS) {
            let key = word.trim_end_matches(BREAKS);
            if campaign_setting_key(key).is_some() {
                numbered.push_str(&format!("{}@", at + first));
            }
            numbered.push_str(word);
        }
    }
    if numbered.len() == yaml.len() {
        return None;
    }
    serde_yaml_ng::from_str(&numbered).ok()
}

fn numbered_key(key: &Value) -> Option<(usize, &str)> {
    let (line, key) = key.as_str()?.split_once('@')?;
    Some((line.parse().ok()?, key))
}

fn folder_warning(key: &Value, nested: bool) -> Option<Flag> {
    let (line, key) = numbered_key(key)?;
    let expected = campaign_folder_key(key)?;
    let why = if key != expected {
        format!("Splat did not read “{key}”. Use “{expected}” at the same level as “splat_name”.")
    } else if nested {
        format!("Splat ignores “{key}” here. Write it at the same level as “splat_name”.")
    } else {
        return None;
    };
    Some(Flag::new(line, why))
}

pub(super) const PAYLOAD: &str = "splat_payload";

fn duplicate_setting_line(text: &str, root: &Value, name: &str) -> Option<usize> {
    campaign_setting_key(name)?;
    let line = |mapping: &Value| {
        mapping.as_mapping()?.keys().find_map(|key| {
            let (at, key) = numbered_key(key)?;
            (key == name).then_some(at)
        })
    };
    if let Some(at) = line(&root[PAYLOAD]) {
        return Some(at);
    }
    let fence = DataFence::find(text, PAYLOAD).ok()??;
    let first = text[..fence.lines.start].lines().count() + 1;
    line(&numbered_settings(&fence.code, first)?)
}

enum FolderLevel {
    Root,
    Payload,
    Nested,
}

fn misplaced_folders(value: &Value, level: FolderLevel, flags: &mut Vec<Flag>) {
    use FolderLevel::*;
    for (key, value) in value.as_mapping().into_iter().flatten() {
        flags.extend(folder_warning(key, matches!(level, Nested)));
        // Only the root payload contributes fields to the campaign.
        let next = match (&level, key.as_str()) {
            (Root, Some(PAYLOAD)) => Payload,
            _ => Nested,
        };
        misplaced_folders(value, next, flags);
    }
    for row in value.as_sequence().into_iter().flatten() {
        misplaced_folders(row, Nested, flags);
    }
}

pub fn read(text: &str, fields: &mut Mapping) -> Vec<Flag> {
    let mut flags = Vec::new();
    let settings = match fields.field("splat_kind").as_str() {
        Some("campaign") => {
            crate::properties_yaml(text).and_then(|yaml| numbered_settings(yaml, 2))
        }
        _ => None,
    };
    if let Some(root) = &settings {
        misplaced_folders(root, FolderLevel::Root, &mut flags);
    }
    if let Some(Value::Mapping(payload)) = fields.remove(PAYLOAD) {
        for (key, value) in payload {
            if fields.contains_key(&key) {
                // A YAML key is usually text; any other key keeps its YAML form.
                let name = key
                    .as_str()
                    .map_or_else(|| yaml::words(&key).unwrap_or_default(), str::to_owned);
                let line = settings
                    .as_ref()
                    .and_then(|root| duplicate_setting_line(text, root, &name));
                flags.push(Flag::new(
                    line.unwrap_or(1),
                    format!(
                        "Duplicate payload field {}; front matter used",
                        quoted(&name)
                    ),
                ));
            } else {
                fields.insert(key, value);
            }
        }
    }
    let line = |key: &str| {
        let at = text
            .lines()
            .position(|line| super::line_key(line).as_deref() == Some(key));
        at.map_or(1, |at| at + 1)
    };
    list_formats::read(text, fields, &mut flags);
    let kind = fields.field("splat_kind").as_str().unwrap_or("").to_owned();
    if matches!(
        kind.as_str(),
        "rule" | "effect" | "sequence" | "strategy" | "seed" | "rule_group"
    ) {
        fields
            .entry(Value::from(format!("splat_{kind}")))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
    }
    for key in REFERENCE_FIELDS {
        let Some(value) = fields.get_mut(key) else {
            continue;
        };
        if key != "splat_origin" && value.is_string() {
            *value = Value::Sequence(vec![std::mem::take(value)]);
        }
        let valid = match key {
            "splat_origin" => value.is_string() || value.is_null(),
            _ => value
                .as_sequence()
                .is_some_and(|a| a.iter().all(Value::is_string)),
        };
        if !valid {
            fields.remove(key);
            let kind = if key == "splat_requires" {
                FlagKind::Unread(Field::Requires)
            } else {
                FlagKind::Plain
            };
            flags.push(Flag::of(kind, line(key), format!("{key}: value not read")));
        }
    }
    if kind == "world" {
        if !fields.contains_key("splat_type") {
            flags.push(Flag::new(
                line("splat_type"),
                "splat_type: value not set".into(),
            ));
        }
        if fields.remove("splat_world").is_some() {
            flags.push(Flag::new(line("splat_world"), "Unused data ignored".into()));
        }
        let mut world = Mapping::new();
        let mut unread = |key, flat: &str| flags.push(world_fault(key, line(flat), text));
        // Tags and the older Obsidian spellings remain top-level properties.
        for (key, old) in [("tags", "tag"), ("aliases", "alias")] {
            let flat = if fields.contains_key(key) { key } else { old };
            if flat != "aliases" && fields.get(flat).is_some_and(|value| !text_list(value)) {
                unread(key, flat);
            }
        }
        for &(key, flat) in WORLD_FIELDS {
            if let Some(value) = fields.remove(flat) {
                match world_value(key, value) {
                    Some(value) => {
                        world.insert(key.into(), value);
                    }
                    None => unread(key, flat),
                }
            }
        }
        fields.insert("splat_world".into(), Value::Mapping(world));
    }
    if let Some(pages) = fields.remove("splat_pages") {
        let reference = fields
            .entry(Value::String("splat_reference".into()))
            .or_insert(Value::Mapping(Mapping::new()));
        if let Some(reference) = reference.as_mapping_mut() {
            match expand_pages(&pages) {
                Some(pages) => {
                    reference.insert("pages".into(), pages);
                }
                None => flags.push(Flag::new(
                    line("splat_pages"),
                    "splat_pages: use page numbers or ranges".into(),
                )),
            }
        }
    }
    model_references(fields);
    if stat_blocks::owns(&kind, fields.contains_key("splat_character")) {
        stat_blocks::read_tables(&kind, text, fields, &mut flags);
    }
    if kind == "creature" && !fields.contains_key("splat_character") {
        stat_blocks::normalize_plain_stats(fields);
    }
    flags
}

fn expand_pages(value: &Value) -> Option<Value> {
    if value
        .as_sequence()
        .is_some_and(|values| values.iter().all(|v| v.as_u64().is_some()))
    {
        return Some(value.clone());
    }
    let mut pages = Vec::new();
    for term in value.as_str()?.split(',') {
        let (start, end) = term
            .trim()
            .split_once('-')
            .map_or((term.trim(), term.trim()), |(a, b)| (a.trim(), b.trim()));
        let start = start.parse::<u64>().ok()?;
        let end = end.parse::<u64>().ok()?;
        if start > end || end - start > 10000 {
            return None;
        }
        pages.extend((start..=end).map(Value::from));
    }
    Some(Value::Sequence(pages))
}

fn set_field(fields: &mut Mapping, key: &str, value: Option<&Value>) {
    match value {
        Some(value) => fields.insert(key.into(), value.clone()),
        None => fields.remove(key),
    };
}

pub(super) fn changed(original: &Entry, changes: &[(&str, Option<Value>)]) -> Mapping {
    let mut fields = (*original.fields).clone();
    for (key, value) in changes {
        set_field(&mut fields, key, value.as_ref());
    }
    fields
}

fn changed_payload(
    text: &str,
    key: &str,
    value: Option<&Value>,
) -> Result<Option<(DataFence, Value)>, String> {
    Ok(DataFence::find(text, PAYLOAD)?.and_then(|fence| {
        let mut data = serde_yaml_ng::from_str::<Mapping>(&fence.code).ok()?;
        data.get(key)?;
        set_field(&mut data, key, value);
        Some((fence, Value::Mapping(data)))
    }))
}

/// A setting promoted from the payload belongs there until a root property overrides it.
pub(super) fn patch_campaign_setting(
    text: &mut String,
    key: &str,
    value: Option<&Value>,
) -> Result<(), String> {
    let mut fields = super::front(text)?.fields;
    if fields.contains_key(key) {
        *text = patch_fields(text, &[(key, value.cloned())])?;
    } else if let Some(Value::Mapping(mut data)) = fields.remove(PAYLOAD)
        && data.contains_key(key)
    {
        set_field(&mut data, key, value);
        *text = patch_fields(text, &[(PAYLOAD, Some(Value::Mapping(data)))])?;
    } else if let Some((fence, data)) = changed_payload(text, key, value)? {
        fence.edit(text, PAYLOAD, &data)?;
    } else {
        return Err(format!(
            "Cannot find {key} to change it. The file was kept."
        ));
    }
    Ok(())
}

/// Change only the requested lines. Preserve even the original line endings around
/// them, and check the complete model, including fields outside the edited block.
pub fn patch_lines(
    original: &Entry,
    text: &str,
    lines: std::ops::Range<usize>,
    insert: &str,
    change: (&str, Option<Value>),
) -> Result<String, String> {
    let mut source = text.split_inclusive('\n');
    let mut take = |n| source.by_ref().take(n).map(str::len).sum::<usize>();
    let start = take(lines.start);
    let end = start + take(lines.len());
    let mut written = text.to_owned();
    let new = if text.contains("\r\n") {
        insert.replace('\n', "\r\n")
    } else {
        insert.to_owned()
    };
    written.replace_range(start..end, &new);
    let after = Entry::parse(&original.path, &written)?;
    if *after.fields != changed(original, &[change]) {
        return Err("Splat could not keep the other fields. The file is unchanged.".into());
    }
    Ok(written)
}

/// Adds the last `new` rows of `value` below a list with one row on each line. The other rows stay
/// as they are. None for a list in another form.
pub fn add_rows(
    original: &Entry,
    text: &str,
    new: usize,
    (key, value): (&str, &Value),
) -> Option<Result<String, String>> {
    let rows = value.as_sequence()?;
    let lines: Vec<_> = text.lines().collect();
    let list = super::list_lines(&lines, key)?;
    let mut own = lines[list.clone()].iter();
    let first = own.find(|line| line.trim_start().starts_with("- "))?;
    let indent = &first[..first.len() - first.trim_start().len()];
    let new = rows[rows.len() - new..].iter().map(yaml::words);
    let insert = new.map(|row| Some(format!("{indent}- {}", row.ok()?)));
    let (insert, end) = (insert.collect::<Option<String>>()?, list.end);
    let change = (key, Some(value.clone()));
    Some(patch_lines(original, text, end..end, &insert, change))
}

pub fn patch_model(text: &str, changes: &[(&str, Option<Value>)]) -> Result<String, String> {
    let text = crate::normalise_line_endings(text);
    let original = Entry::parse("note.md", &text)?;
    if list_formats::resolves_fields(&original) {
        return list_formats::patch_parsed(&text, original, changes);
    }
    let roots = if stat_blocks::owns(
        &original.kind,
        original.fields.contains_key("splat_character"),
    ) {
        stat_blocks::roots(&original.kind)
    } else {
        &[]
    };
    let mut expected = changed(&original, changes);
    // Facts and their import fingerprint must change together. Read back the complete edit.
    let edit_table = changes.iter().any(|(key, _)| roots.contains(key));
    let mut after = text.into_owned();
    if edit_table {
        after = stat_blocks::patch(&original, after, &mut expected)?;
    }
    for (key, value) in changes {
        if roots.contains(key) {
            continue;
        }
        if *key == "splat_world"
            && let Some(world) = value.as_ref().and_then(Value::as_mapping)
        {
            let old = original.fields.field("splat_world");
            after = patch_fields(&after, &world_changes(old, world))?;
            continue;
        }
        let payload = changed_payload(&after, key, value.as_ref())?;
        if let Some(fence) = DataFence::find(&after, key)? {
            let value = value
                .as_ref()
                .ok_or("Cannot remove a required data fence")?;
            fence.edit(&mut after, key, value)?;
        } else if let Some((fence, data)) = payload {
            fence.edit(&mut after, key, &data)?;
        } else {
            let flat = value.as_ref().map(flatten);
            if key.starts_with("splat_")
                && let Some(data) = flat.as_ref().filter(|v| v.is_mapping())
            {
                after = patch_fence(&patch_fields(&after, &[(*key, None)])?, key, data)?;
                continue;
            }
            after = patch_fields(&after, &[(*key, flat)])?;
        }
    }
    let checked = Entry::parse("note.md", &after)?;
    // A repair of individual cells may leave other flagged cells for the DM.
    let table_only = edit_table && changes.iter().all(|(key, _)| roots.contains(key));
    let new_flag = |flag: &Flag| !original.flags.iter().any(|old| old.message == flag.message);
    if *checked.fields != expected || (!table_only && checked.flags.iter().any(new_flag)) {
        return Err("Edit changed another value. The file was kept.".into());
    }
    Ok(after)
}

pub(super) fn patch_fence(text: &str, key: &str, value: &Value) -> Result<String, String> {
    let mut after = text.to_owned();
    if let Some(fence) = DataFence::find(text, key)? {
        fence.edit(&mut after, key, value)?;
    } else {
        let encoded = yaml::words(value)?;
        after.push_str(&format!(
            "\n## Splat data\n\n<!-- splat:yaml path={key} -->\n\n```yaml\n{encoded}```\n"
        ));
        after = folded_data(&after);
    }
    Ok(after)
}

/// The other names of an entry. The blanks at the ends of an alias are no part of it, and a blank
/// alias is no name.
pub fn aliases(entry: &Entry) -> Vec<&str> {
    entry
        .fields
        .get("splat_world")
        .and_then(|world| world.get("aliases"))
        .or_else(|| entry.fields.get("aliases"))
        .or_else(|| entry.fields.get("alias"))
        .into_iter()
        .flat_map(one_or_many)
        .map(str::trim)
        .filter(|alias| !alias.is_empty())
        .collect()
}

pub fn one_or_many(value: &Value) -> Vec<&str> {
    match value {
        Value::String(one) => vec![one.as_str()],
        Value::Sequence(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Readable {
    entries: Vec<Entry>,
    by_file: HashMap<String, Vec<usize>>,
    by_key: HashMap<String, Vec<usize>>,
    by_id: HashMap<Uuid, Vec<usize>>,
    by_name: HashMap<String, Vec<usize>>,
}

impl Readable {
    pub fn new<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Self {
        let entries: Vec<Entry> = entries.into_iter().cloned().collect();
        let mut index = Self::default();
        fn add(map: &mut HashMap<String, Vec<usize>>, key: String, at: usize) {
            let list = map.entry(key).or_default();
            if list.last() != Some(&at) {
                list.push(at);
            }
        }
        for (at, entry) in entries.iter().enumerate() {
            add(
                &mut index.by_file,
                fold(entry.path.trim_end_matches(".md")),
                at,
            );
            if let Some(stem) = std::path::Path::new(&entry.path).file_stem() {
                add(&mut index.by_file, fold(&stem.to_string_lossy()), at);
            }
            if let Some(key) = entry.key.as_deref() {
                index.by_key.entry(key.to_owned()).or_default().push(at);
            }
            index.by_id.entry(entry.id).or_default().push(at);
            // An old name kept as an alias still resolves (lead exception, round 28 row 144).
            add(&mut index.by_name, fold(&entry.name), at);
            for alias in aliases(entry) {
                add(&mut index.by_name, fold(alias), at);
            }
        }
        index.entries = entries;
        index
    }

    fn found(
        &self,
        map: &HashMap<String, Vec<usize>>,
        name: &str,
        keep: &impl Fn(&Entry) -> bool,
    ) -> Vec<&Entry> {
        let Some(places) = map.get(&fold(name)) else {
            return vec![];
        };
        places
            .iter()
            .map(|&i| &self.entries[i])
            .filter(|e| keep(e))
            .collect()
    }

    /// The one package that has this name, as far as Splat can read the packages.
    pub fn package(&self, raw: &str) -> Option<Uuid> {
        self.resolve(raw, |entry| entry.kind == "package").ok()
    }

    /// A package has this name, or more than one.
    pub fn is_package(&self, raw: &str) -> bool {
        let mut packages = self.entries.iter().filter(|entry| entry.kind == "package");
        packages.any(|package| self.can_mean(raw, package.id))
    }

    /// This package has the name. Another one can have it too.
    pub fn can_mean(&self, raw: &str, id: Uuid) -> bool {
        let own = |entry: &Entry| entry.kind == "package" && entry.id == id;
        self.resolve(raw, own).is_ok()
    }

    /// The words of a link, or the name itself.
    pub fn bare(mut raw: &str) -> &str {
        while let Some(target) = Self::link_target(raw) {
            raw = target;
        }
        raw
    }

    pub fn entry(&self, id: Uuid) -> Option<&Entry> {
        let at = *self.by_id.get(&id)?.first()?;
        Some(&self.entries[at])
    }

    pub fn named(&self, name: &str, keep: impl Fn(&Entry) -> bool) -> Vec<&Entry> {
        self.found(&self.by_name, name, &keep)
    }

    /// The entries whose file, name or alias is `lower`.
    pub fn files_named(&self, lower: &str) -> Vec<&Entry> {
        let maps = [&self.by_file, &self.by_name].into_iter();
        let mut found: Vec<usize> = maps
            .filter_map(|map| map.get(lower))
            .flatten()
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|at| &self.entries[at]).collect()
    }

    fn link_target(raw: &str) -> Option<&str> {
        let link = LinkText::of(Inside::whole(raw)?.target);
        Some(link.name.trim_end_matches(".md"))
    }

    fn identities(&self, raw: &str) -> impl Iterator<Item = usize> + '_ {
        let id = Uuid::parse_str(raw).ok().and_then(|id| self.by_id.get(&id));
        self.by_key
            .get(raw)
            .into_iter()
            .chain(id)
            .flatten()
            .copied()
    }

    pub fn first_copy_target(&self, mut raw: &str) -> Option<usize> {
        let mut first = None;
        while let Some(target) = Self::link_target(raw) {
            if let Some(&i) = self.by_file.get(&fold(target)).and_then(|v| v.first()) {
                first = Some(first.map_or(i, |n: usize| n.min(i)));
            }
            raw = target;
        }
        first
            .into_iter()
            .chain(self.identities(raw))
            .chain(
                self.by_name
                    .get(&fold(raw))
                    .and_then(|v| v.first())
                    .copied(),
            )
            .min()
    }

    pub fn resolve(&self, mut raw: &str, keep: impl Fn(&Entry) -> bool) -> Result<Uuid, String> {
        loop {
            let target = Self::link_target(raw);
            let matches = if let Some(target) = target {
                self.found(&self.by_file, target, &keep)
            } else {
                for at in self.identities(raw) {
                    let entry = &self.entries[at];
                    if keep(entry) {
                        return Ok(entry.id);
                    }
                }
                self.named(raw, &keep)
            };
            match matches.as_slice() {
                [entry] => return Ok(entry.id),
                [] => raw = target.ok_or_else(|| format!("Requirement {raw} not found"))?,
                many => {
                    return Err(format!(
                        "Requirement {raw} matches {} entries; use a link",
                        many.len()
                    ));
                }
            }
        }
    }
}

pub(super) fn folded_data(text: &str) -> String {
    let Some(at) = text.find("\n## Splat data") else {
        return text.into();
    };
    let title_end = text[at + 1..].find('\n').map_or(text.len(), |n| at + 1 + n);
    let section_end = text[title_end..]
        .find("\n## ")
        .map_or(text.len(), |n| title_end + n);
    let Some(close) = text[title_end..section_end].rfind("\n```") else {
        return text.into();
    };
    let end = title_end + close + "\n```".len();
    let title = if text[at + 4..title_end].trim().contains("from D&D Beyond") {
        "Splat data (from D&D Beyond; do not edit)"
    } else {
        "Splat data (edit in Splat)"
    };
    let mut folded = format!("\n> [!note]- {title}\n");
    for line in text[title_end..end].trim_matches('\n').lines() {
        folded.push_str("> ");
        folded.push_str(line);
        folded.push('\n');
    }
    format!("{}{folded}{}", &text[..at], &text[end..])
}

pub(super) fn note(
    fields: &Mapping,
    changes: Vec<(&str, Option<Value>)>,
    body: &str,
) -> Result<String, String> {
    let mut front = Mapping::new();
    front.insert("splat_schema".into(), 2.into());
    for (key, value) in fields {
        if key != "splat_schema" {
            front.insert(key.clone(), value.clone());
        }
    }
    for (key, value) in changes {
        match value {
            Some(value) => front.insert(key.into(), value),
            None => front.shift_remove(key),
        };
    }
    let front = yaml::words(&front)?;
    Ok(format!("---\n{front}---\n{body}"))
}

const REFERENCE_FIELDS: [&str; 3] = ["splat_origin", "splat_sources", "splat_requires"];

fn world_changes(old: &Value, world: &Mapping) -> Vec<(&'static str, Option<Value>)> {
    WORLD_FIELDS
        .iter()
        .filter_map(|&(key, flat)| {
            let value = world.get(key);
            (value != old.get(key)).then(|| (flat, value.map(flat_reference)))
        })
        .collect()
}
fn flatten(value: &Value) -> Value {
    match value {
        Value::Sequence(values) => Value::Sequence(values.iter().map(flat_reference).collect()),
        _ => flat_reference(value),
    }
}
fn world_properties(fields: &Mapping) -> Result<Vec<(&'static str, Option<Value>)>, String> {
    let Some(world) = fields.field("splat_world").as_mapping() else {
        return Ok(Vec::new());
    };
    if world.keys().any(|key| {
        !WORLD_FIELDS
            .iter()
            .any(|(old, _)| key.as_str() == Some(old))
    }) {
        return Err("Unknown World properties need review before writing.".into());
    }
    let mut changes = vec![("splat_world", None)];
    changes.extend(world_changes(&Value::Null, world));
    Ok(changes)
}

fn reference_properties(fields: &Mapping) -> Result<Vec<(&'static str, Option<Value>)>, String> {
    let mut changes = Vec::new();
    for key in REFERENCE_FIELDS {
        let Some(value) = fields.get(key) else {
            continue;
        };
        let flat = flatten(value);
        if flat.is_mapping()
            || flat
                .as_sequence()
                .is_some_and(|values| values.iter().any(|v| !v.is_string()))
        {
            return Err(format!("{key} needs a readable reference."));
        }
        changes.push((key, Some(flat)));
    }
    Ok(changes)
}

fn fence(path: &str, value: &impl serde::Serialize) -> Result<String, String> {
    Ok(format!(
        "\n<!-- splat:yaml path={path} -->\n\n```yaml\n{}```\n",
        yaml::words(value)?
    ))
}

pub fn write(path: &str, fields: &Mapping, body: &str) -> Result<String, String> {
    let body = crate::normalise_line_endings(body);
    let entry = super::model::entry(path, &body, fields)?;
    let kind = entry.kind.as_str();
    if list_formats::resolves_fields(&entry) {
        return list_formats::write(&entry, fields, &body);
    }
    let character = entry.fields.contains_key("splat_character");
    // The stat table holds the data of these roots. Marked data holds what the table cannot.
    let stats = stat_blocks::owns(kind, character)
        .then(|| stat_blocks::section_and_extras(&entry.fields, kind))
        .transpose()?;
    let table_roots = match stats {
        Some(_) => stat_blocks::roots(kind),
        None => &[],
    };
    let mut changes: Vec<_> = table_roots.iter().map(|root| (*root, None)).collect();
    changes.extend(world_properties(&entry.fields)?);
    changes.extend(reference_properties(&entry.fields)?);
    // Data that a property cannot show moves out of the properties: a linked character's
    // into one payload, any other note's into one fence for each field.
    let mut fences = String::new();
    let mut payload = Mapping::new();
    for (key, value) in entry.fields.iter() {
        let Some(key) = key.as_str().filter(|key| key.starts_with("splat_")) else {
            continue;
        };
        if table_roots.contains(&key) || key == "splat_world" || REFERENCE_FIELDS.contains(&key) {
            continue;
        }
        let nested = value.is_mapping()
            || value
                .as_sequence()
                .is_some_and(|a| a.iter().any(|v| v.is_mapping() || v.is_sequence()));
        let sheet_data = character && !super::IDENTITY_FIELDS.contains(&key);
        if !(nested || sheet_data) || !fields.contains_key(key) {
            continue;
        }
        changes.push((key, None));
        if character {
            payload.insert(key.into(), value.clone());
        } else if value.as_mapping().is_some_and(Mapping::is_empty)
            && key == format!("splat_{kind}")
        {
            // An empty mapping for the note's own kind is not written.
        } else if key == "splat_reference"
            && let Some(mut reference) = value.as_mapping().cloned()
        {
            // The pages are a property.
            reference.remove("pages");
            fences.push_str(&fence(key, &reference)?);
        } else {
            fences.push_str(&fence(key, value)?);
        }
    }
    let mut body = body.into_owned();
    if let Some((section, extras)) = &stats {
        for (key, value) in extras {
            fences.push_str(&fence(key, value)?);
        }
        body = stat_blocks::without_marked_stats(&body, kind);
        if kind == "creature" {
            body = stat_blocks::fold_printed_stats(&body);
        }
        body = stat_blocks::insert_section(&body, section, kind);
    }
    if character {
        fences.push_str(&fence(PAYLOAD, &payload)?);
    }
    if let Some(pages) = entry
        .fields
        .field("splat_reference")
        .as_mapping()
        .and_then(|reference| reference.get("pages"))
    {
        changes.push(("splat_pages", Some(pages.clone())));
    }
    if !fences.is_empty() {
        // A party member made by hand (its `splat_party` mark) is edited in Splat.
        let title = if character && !entry.fields.contains_key("splat_party") {
            "Splat data (from D&D Beyond; do not edit)"
        } else {
            "Splat data"
        };
        body.push_str(&format!("\n## {title}\n"));
        body.push_str(&fences);
    }
    let after = folded_data(&note(fields, changes, &body)?);
    let checked = Entry::parse(path, &after)?;
    let mut read_back = (*checked.fields).clone();
    read_back.remove("splat_schema");
    let blocking_flag = checked
        .flags
        .iter()
        .any(|flag| flag.kind != FlagKind::PrintedValueUsed);
    if *entry.fields != read_back || blocking_flag {
        return Err("The written note does not read back to the same values.".into());
    }
    Ok(after)
}

pub fn fixture(path: &str, fields: &str, body: &str) -> Result<String, String> {
    write(
        path,
        &serde_yaml_ng::from_str(fields).map_err(|e| e.to_string())?,
        body,
    )
}
