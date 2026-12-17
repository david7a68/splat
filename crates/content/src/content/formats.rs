//! Schema-2 notes: their flat properties, model edits, and the writer. Loading never writes files.
use super::{
    Entry, Mapping, Value,
    layout::{Field, Flag, FlagKind},
    links::fold,
    patch_fields,
};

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

/// A hand-written, unquoted `[[Name]]` reads as two nested YAML lists. Never take just
/// the first name from a larger list.
fn bare_link(value: &Value) -> Option<Value> {
    let [inner] = value.as_sequence()?.as_slice() else {
        return None;
    };
    let [Value::String(name)] = inner.as_sequence()?.as_slice() else {
        return None;
    };
    Some(format!("[[{name}]]").into())
}

/// One Obsidian list property may also be a single text value, or empty.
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

/// The parser's warning for this property. A fault on another field leaves it editable.
pub fn unread_world<'a>(entry: &'a Entry, key: &str) -> Option<&'a Flag> {
    if entry.flags.is_empty() {
        return None;
    }
    let kind = FlagKind::Unread(world_field(key));
    entry.flags.iter().find(|flag| flag.kind == kind)
}

/// The name and correction for a property the reader could not use.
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

fn layout_label(key: &str) -> String {
    match key {
        "creature" => "Stat block".into(),
        "home" => "Home base".into(),
        "role" => "Role in organization".into(),
        "disposition" => "Disposition toward party".into(),
        _ => super::layout::cause_words(&key.replace('_', " ")),
    }
}

/// A World type can be a built-in name or the DM's own words.
fn type_word(word: &str) -> bool {
    word.len() <= 40
        && word.starts_with(|c: char| c.is_alphabetic())
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
}

pub fn flat_reference(value: &Value) -> Value {
    if let Some(link) = value.get("link").and_then(Value::as_str) {
        let terms = ["id", "key"]
            .iter()
            .filter_map(|key| {
                value
                    .get(*key)
                    .and_then(Value::as_str)
                    .map(|v| format!("{key}={v}"))
            })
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
                if let Some(value) = super::list_formats::machine(raw, key) {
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
        if uuid::Uuid::parse_str(raw).is_ok() {
            return Value::Mapping([("id".into(), value)].into_iter().collect());
        }
    }
    value
}

/// Give each reference in `fields` its model form. The reader and the writer share this.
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
    if let Some(world) = fields
        .get_mut("splat_world")
        .and_then(Value::as_mapping_mut)
    {
        for key in WORLD_REFERENCES {
            if let Some(value) = world.get_mut(key) {
                *value = model_reference(std::mem::take(value));
            }
        }
    }
}

/// A value the reader could not read, as UI words name it: in curly quotation marks, on one
/// line. A control character, such as a tab, reads as a space.
pub(crate) fn quoted(value: &str) -> String {
    let words: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("“{words}”")
}

/// The longest unread value a warning quotes whole, in characters.
pub const SHORT_VALUE: usize = 40;

/// `quoted`, cut to its first and last words around `…` when the value is longer than
/// [`SHORT_VALUE`] characters. None when the whole value fits.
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

/// The text of a value that was not read, without its comment, and its line. A list written
/// below its key names its first item that is not text; the key's line names the rest.
fn unread_value(text: &str, key_line: usize) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let shown = |raw: &str| {
        let raw = raw.trim();
        let parsed = serde_yaml_ng::from_str::<Value>(raw).ok();
        // A comment starts at ` #` outside quotes: cutting there reads as the same value.
        raw.match_indices(" #")
            .map(|(at, _)| raw[..at].trim_end())
            .find(|cut| parsed.is_some() && serde_yaml_ng::from_str::<Value>(cut).ok() == parsed)
            .unwrap_or(if raw.starts_with('#') { "" } else { raw })
            .to_owned()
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

pub fn read(text: &str, fields: &mut Mapping) -> Vec<Flag> {
    let mut flags = Vec::new();
    if let Some(Value::Mapping(payload)) = fields.remove("splat_payload") {
        for (key, value) in payload {
            if fields.contains_key(&key) {
                // A YAML key is usually text; any other key keeps its YAML form.
                let name = key.as_str().map_or_else(
                    || serde_yaml_ng::to_string(&key).unwrap_or_default(),
                    str::to_owned,
                );
                flags.push(Flag::new(
                    1,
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
    let flag = |flags: &mut Vec<Flag>, key: &str, message: &str| {
        let line = text
            .lines()
            .position(|line| {
                !line.starts_with([' ', '\t'])
                    && line.split_once(':').is_some_and(|(raw, _)| {
                        serde_yaml_ng::from_str::<Value>(raw)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .as_deref()
                            == Some(key)
                    })
            })
            .map_or(1, |at| at + 1);
        flags.push(Flag::new(line, message.into()));
    };
    {
        super::list_formats::read(text, fields, &mut flags);
        let kind = fields
            .get("splat_kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if [
            "rule",
            "effect",
            "sequence",
            "strategy",
            "seed",
            "rule_group",
        ]
        .contains(&kind.as_str())
        {
            fields
                .entry(Value::from(format!("splat_{kind}")))
                .or_insert_with(|| Value::Mapping(Mapping::new()));
        }
        for key in ["splat_origin", "splat_sources", "splat_requires"] {
            // One text reads as a list of one, as Obsidian shows a text property.
            if key != "splat_origin"
                && let Some(value) = fields.get_mut(key)
                && value.is_string()
            {
                *value = Value::Sequence(vec![std::mem::take(value)]);
            }
            let invalid = fields.get(key).is_some_and(|value| {
                if key == "splat_origin" {
                    !value.is_string() && !value.is_null()
                } else {
                    !value
                        .as_sequence()
                        .is_some_and(|values| values.iter().all(Value::is_string))
                }
            });
            if invalid {
                fields.remove(key);
                flag(&mut flags, key, &format!("{key}: value not read"));
                // What the note requires is then unknown, not nothing (`required_references`).
                if key == "splat_requires"
                    && let Some(last) = flags.last_mut()
                {
                    last.kind = FlagKind::Unread(Field::Requires);
                }
            }
        }
        if fields.get("splat_kind").and_then(Value::as_str) == Some("world") {
            if !fields.contains_key("splat_type") {
                flag(&mut flags, "splat_type", "splat_type: value not set");
            }
            if fields.remove("splat_world").is_some() {
                flag(&mut flags, "splat_world", "Unused data ignored");
            }
            let mut world = Mapping::new();
            let mut unread = |key, flat| {
                flag(&mut flags, flat, "");
                let last = flags.last_mut().unwrap();
                *last = world_fault(key, last.line, text);
            };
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
                    None => flag(
                        &mut flags,
                        "splat_pages",
                        "splat_pages: use page numbers or ranges",
                    ),
                }
            }
        }
    }
    model_references(fields);
    let kind = fields
        .get("splat_kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if super::stat_blocks::owns(&kind, fields.contains_key("splat_character")) {
        super::stat_blocks::read_tables(&kind, text, fields, &mut flags);
    }
    if kind == "creature" && !fields.contains_key("splat_character") {
        super::stat_blocks::normalize_plain_stats(fields);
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

/// Patch canonical fields in their original flat property or marked end fence.
/// This is for model-based copy and repair code. It never renders the note body.
pub fn patch_model(text: &str, changes: &[(&str, Option<Value>)]) -> Result<String, String> {
    let original = Entry::parse("note.md", text)?;
    if super::stat_blocks::owns(
        &original.kind,
        original.fields.contains_key("splat_character"),
    ) && changes
        .iter()
        .any(|(key, _)| super::stat_blocks::data_roots(&original.kind).contains(key))
    {
        let table_changes: Vec<_> = changes
            .iter()
            .filter(|(key, _)| super::stat_blocks::data_roots(&original.kind).contains(key))
            .cloned()
            .collect();
        let after = super::stat_blocks::patch(text, &table_changes)?;
        let others: Vec<_> = changes
            .iter()
            .filter(|(key, _)| !super::stat_blocks::data_roots(&original.kind).contains(key))
            .cloned()
            .collect();
        return if others.is_empty() {
            Ok(after)
        } else {
            patch_model(&after, &others)
        };
    }
    if ["campaign", "encounter_group", "encounter"].contains(&original.kind.as_str()) {
        return super::list_formats::patch(text, changes);
    }
    let mut after = text.to_owned();
    for (key, value) in changes {
        if *key == "splat_world"
            && let Some(world) = value.as_ref().and_then(Value::as_mapping)
        {
            let changes: Vec<_> = WORLD_FIELDS
                .iter()
                .filter_map(|(old, flat)| {
                    let previous = original
                        .fields
                        .get("splat_world")
                        .and_then(|world| world.get(*old));
                    (previous != world.get(*old))
                        .then(|| (*flat, world.get(*old).map(flat_reference)))
                })
                .collect();
            after = patch_fields(&after, &changes)?;
            continue;
        }
        let direct = format!("<!-- splat:yaml path={key} -->");
        if *key == "splat_import_moves" && value.is_none() && after.contains(&direct) {
            remove_moves(&mut after, &direct)?;
            continue;
        }
        let payload = "<!-- splat:yaml path=splat_payload -->";
        let direct = fence_value(&after, &direct)?;
        let payload = fence_value(&after, payload)?.filter(|range| {
            serde_yaml_ng::from_str::<Mapping>(&fence_text(&after[range.clone()]))
                .is_ok_and(|payload| payload.contains_key(*key))
        });
        let marked = direct
            .map(|range| (range, false))
            .or_else(|| payload.map(|range| (range, true)));
        if let Some((range, in_payload)) = marked {
            let (start, stop) = (range.start, range.end);
            let encoded = if in_payload {
                let mut payload: Mapping =
                    serde_yaml_ng::from_str(&fence_text(&after[start..stop]))
                        .map_err(|e| e.to_string())?;
                if let Some(value) = value {
                    payload.insert((*key).into(), value.clone());
                } else {
                    payload.remove(*key);
                }
                serde_yaml_ng::to_string(&payload).map_err(|e| e.to_string())?
            } else {
                serde_yaml_ng::to_string(
                    value
                        .as_ref()
                        .ok_or("Cannot remove a required data fence")?,
                )
                .map_err(|e| e.to_string())?
            };
            let encoded = if after[start..stop].starts_with('>') {
                encoded
                    .lines()
                    .map(|line| format!("> {line}\n"))
                    .collect::<String>()
            } else {
                encoded
            };
            let encoded = if after.contains("\r\n") {
                encoded.replace('\n', "\r\n")
            } else {
                encoded
            };
            after.replace_range(start..stop, &encoded);
        } else {
            let flat = value.as_ref().map(|value| {
                if let Value::Sequence(values) = value {
                    Value::Sequence(values.iter().map(flat_reference).collect())
                } else {
                    flat_reference(value)
                }
            });
            if key.starts_with("splat_") && flat.as_ref().is_some_and(Value::is_mapping) {
                let newline = if after.contains("\r\n") { "\r\n" } else { "\n" };
                let encoded =
                    serde_yaml_ng::to_string(flat.as_ref().unwrap()).map_err(|e| e.to_string())?;
                after = patch_fields(&after, &[(*key, None)])?;
                after.push_str(&format!("\n## Splat data\n\n<!-- splat:yaml path={key} -->\n\n```yaml\n{encoded}```\n").replace('\n', newline));
                after = folded_data(&after);
                continue;
            }
            after = patch_fields(&after, &[(*key, flat)])?;
        }
    }
    let mut expected = (*original.fields).clone();
    for (key, value) in changes {
        if let Some(value) = value {
            expected.insert((*key).into(), value.clone());
        } else {
            expected.remove(*key);
        }
    }
    let checked = Entry::parse("note.md", &after)?;
    if *checked.fields != expected || !checked.flags.is_empty() {
        return Err("Edit changed another value. The file was kept.".into());
    }
    Ok(after)
}

/// Replace non-printing data while retaining the surrounding note and fence.
pub(super) fn patch_fence(text: &str, key: &str, value: &Value) -> Result<String, String> {
    let marker = format!("<!-- splat:yaml path={key} -->");
    let encoded = serde_yaml_ng::to_string(value).map_err(|e| e.to_string())?;
    let mut after = text.to_owned();
    if let Some(range) = fence_value(text, &marker)? {
        let encoded = if text[range.clone()].starts_with('>') {
            encoded
                .lines()
                .map(|line| format!("> {line}\n"))
                .collect::<String>()
        } else {
            encoded
        };
        after.replace_range(range, &encoded);
    } else {
        after.push_str(&format!(
            "\n## Splat data\n\n{marker}\n\n```yaml\n{encoded}```\n"
        ));
        after = folded_data(&after);
    }
    Ok(after)
}

/// Only the optional move journal can disappear. Remove its marked block, never
/// surrounding prose or another field in the same callout.
fn remove_moves(text: &mut String, marker: &str) -> Result<(), String> {
    let at = text.find(marker).ok_or("Missing moves marker")?;
    let mut start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &text[start..at];
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !matches!(prefix, "" | "> ") || text.matches(marker).count() != 1 {
        return Err("Cannot identify the moves block. The file was kept.".into());
    }
    // Use the reader's code block boundary. A longer closing fence, or trailing
    // spaces on it, must never take the next paragraph with it.
    use pulldown_cmark::{Event, Tag};
    let block = super::markdown::source_events(&text[start..])
        .find_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_))).then_some(range)
        })
        .ok_or("Missing moves block")?;
    let before = &text[at + marker.len()..start + block.start];
    if !before
        .lines()
        .all(|line| line.trim().trim_start_matches('>').trim().is_empty())
    {
        return Err("Unexpected text before the moves block. The file was kept.".into());
    }
    let mut end = start + block.end;
    end += if text[end..].starts_with("\r\n") {
        2
    } else {
        usize::from(text[end..].starts_with('\n'))
    };
    // A block appended by patch_model has its own folded heading and blank line.
    let heading = format!("{newline}> [!note]- Splat data (edit in Splat){newline}");
    if prefix == "> " && text[..start].ends_with(&heading) && text[end..].starts_with(newline) {
        start -= heading.len();
        end += newline.len();
    }
    text.replace_range(start..end, "");
    Ok(())
}

fn fence_value(text: &str, marker: &str) -> Result<Option<std::ops::Range<usize>>, String> {
    let Some(at) = text.find(marker).map(|at| at + marker.len()) else {
        return Ok(None);
    };
    let open = text[at..].find("```yaml").ok_or("Missing data fence")? + at + "```yaml".len();
    let start = text[open..].find('\n').ok_or("Missing data line")? + open + 1;
    let stop = ["\n```", "\n> ```"]
        .into_iter()
        .filter_map(|close| text[start..].find(close))
        .min()
        .ok_or("Missing fence end")?
        + start
        + 1;
    Ok(Some(start..stop))
}

/// The other names an entry answers to: a World note's `aliases`, or the top-level `aliases`
/// (Obsidian's property, or its older `alias`) of any other entry, such as a plain note or a
/// built-in rule's old name after a rename. Obsidian takes one name or a list (`one_or_many`).
pub fn aliases(entry: &Entry) -> Vec<&str> {
    entry
        .fields
        .get("splat_world")
        .and_then(|world| world.get("aliases"))
        .or_else(|| entry.fields.get("aliases"))
        .or_else(|| entry.fields.get("alias"))
        .map(one_or_many)
        .unwrap_or_default()
}

/// The words of a property that Obsidian lets hold one value or a list of them (`aliases`,
/// `tags`): `aliases: Champion` is one name, as `aliases: [Champion]` is. Other values hold none.
pub fn one_or_many(value: &Value) -> Vec<&str> {
    match value {
        Value::String(one) => vec![one.as_str()],
        Value::Sequence(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many entries the [`Readable`] indexes and answers visited on this thread (tests).
    pub static READABLE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg_attr(not(any(test, feature = "test-support")), allow(unused_variables))]
fn visited(entries: usize) {
    #[cfg(any(test, feature = "test-support"))]
    READABLE_VISITS.with(|count| count.set(count.get() + entries));
}

/// The entries a readable requirement or link can name, indexed once (a load makes one for all
/// of its notes and keeps it), so each answer reads only the entries that match: by path and
/// file name (a `[[link]]`), by key, by id, and by name or alias. Names compare without regard
/// to ASCII case. It holds its own handles to the entries (`Entry` is shared), so an owner such
/// as the catalogue keeps one beside its entries; nothing builds one to answer a single question.
#[derive(Clone, Debug, Default)]
pub struct Readable {
    entries: Vec<Entry>,
    by_file: std::collections::HashMap<String, Vec<usize>>,
    by_key: std::collections::HashMap<String, Vec<usize>>,
    by_id: std::collections::HashMap<uuid::Uuid, Vec<usize>>,
    by_name: std::collections::HashMap<String, Vec<usize>>,
}

impl Readable {
    pub fn new<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Self {
        let entries: Vec<Entry> = entries.into_iter().cloned().collect();
        visited(entries.len());
        let mut index = Self::default();
        fn add(map: &mut std::collections::HashMap<String, Vec<usize>>, key: String, at: usize) {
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

    /// The entries in `map` under `name` (in any case, by the one fold) that `keep` keeps, each
    /// once.
    fn found(
        &self,
        map: &std::collections::HashMap<String, Vec<usize>>,
        name: &str,
        keep: &impl Fn(&Entry) -> bool,
    ) -> Vec<&Entry> {
        let mut places: Vec<usize> = map
            .get(&fold(name))
            .into_iter()
            .flatten()
            .copied()
            .collect();
        places.sort_unstable();
        places.dedup();
        visited(places.len());
        places
            .into_iter()
            .map(|at| &self.entries[at])
            .filter(|entry| keep(entry))
            .collect()
    }

    /// The entry with this id, when one was indexed.
    pub fn entry(&self, id: uuid::Uuid) -> Option<&Entry> {
        let at = *self.by_id.get(&id)?.first()?;
        visited(1);
        Some(&self.entries[at])
    }

    /// The entries that `keep` keeps with this name or alias, in any case.
    pub fn named(&self, name: &str, keep: impl Fn(&Entry) -> bool) -> Vec<&Entry> {
        self.found(&self.by_name, name, &keep)
    }

    /// The one entry that `keep` keeps which `raw` names: a `[[link]]` by path or file name
    /// (else its words, read as below), else a key, an id, or a name or alias that one entry
    /// has. An ambiguous name resolves to nothing.
    pub fn resolve(&self, raw: &str, keep: impl Fn(&Entry) -> bool) -> Result<uuid::Uuid, String> {
        self.resolve_kept(raw, &keep)
    }

    fn link_target(raw: &str) -> Option<&str> {
        let link = raw.strip_prefix("[[")?.strip_suffix("]]")?;
        Some(
            link.split(['|', '#'])
                .next()?
                .trim()
                .trim_end_matches(".md"),
        )
    }

    /// Copying a folder used to apply one redirect per entry in order. Keep
    /// the first match across all spellings, including names shared by two
    /// files. Ordinary editing still rejects ambiguous names in `resolve`.
    pub fn first_copy_target(&self, mut raw: &str) -> Option<usize> {
        let mut first = None;
        while let Some(target) = Self::link_target(raw) {
            first = first
                .into_iter()
                .chain(
                    self.by_file
                        .get(&fold(target))
                        .and_then(|v| v.first())
                        .copied(),
                )
                .min();
            raw = target;
        }
        [
            first.as_ref(),
            self.by_key.get(raw).and_then(|v| v.first()),
            uuid::Uuid::parse_str(raw)
                .ok()
                .and_then(|id| self.by_id.get(&id)?.first()),
            self.by_name.get(&fold(raw)).and_then(|v| v.first()),
        ]
        .into_iter()
        .flatten()
        .copied()
        .min()
    }

    fn resolve_kept(
        &self,
        raw: &str,
        keep: &impl Fn(&Entry) -> bool,
    ) -> Result<uuid::Uuid, String> {
        let ambiguous =
            |many: usize| format!("Requirement {raw} matches {many} entries; use a link");
        if let Some(target) = Self::link_target(raw) {
            return match self.found(&self.by_file, target, keep).as_slice() {
                [entry] => Ok(entry.id),
                [] => self.resolve_kept(target, keep),
                many => Err(ambiguous(many.len())),
            };
        }
        if let Some(entry) = self
            .by_key
            .get(raw)
            .into_iter()
            .flatten()
            .map(|&at| &self.entries[at])
            .inspect(|_| visited(1))
            .find(|entry| keep(entry))
        {
            return Ok(entry.id);
        }
        if let Ok(id) = uuid::Uuid::parse_str(raw)
            && self
                .by_id
                .get(&id)
                .into_iter()
                .flatten()
                .inspect(|_| visited(1))
                .any(|&at| keep(&self.entries[at]))
        {
            return Ok(id);
        }
        match self.named(raw, keep).as_slice() {
            [entry] => Ok(entry.id),
            [] => Err(format!("Requirement {raw} not found")),
            many => Err(ambiguous(many.len())),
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
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut folded = format!("{newline}> [!note]- {title}{newline}");
    for line in text[title_end..end].trim_matches(['\n', '\r']).lines() {
        folded.push_str("> ");
        folded.push_str(line.trim_end_matches('\r'));
        folded.push_str(newline);
    }
    format!(
        "{}{folded}{}",
        text[..at].strip_suffix('\r').unwrap_or(&text[..at]),
        &text[end..]
    )
}

fn fence_text(raw: &str) -> String {
    raw.lines()
        .map(|line| {
            line.strip_prefix("> ")
                .or_else(|| line.strip_prefix('>'))
                .unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text of a note: its `fields` with `changes` as the properties, then its `body`.
/// A changed property keeps its place. A new one goes to the end.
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
    let front = serde_yaml_ng::to_string(&front).map_err(|e| e.to_string())?;
    Ok(format!("---\n{front}---\n{body}"))
}

/// The properties that hold a reference, or a list of references, as readable text.
const REFERENCE_FIELDS: [&str; 3] = ["splat_origin", "splat_sources", "splat_requires"];

/// The flat properties that replace a World note's `splat_world`.
fn world_properties(fields: &Mapping) -> Result<Vec<(&'static str, Option<Value>)>, String> {
    let Some(world) = fields.get("splat_world").and_then(Value::as_mapping) else {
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
    for &(old, flat) in WORLD_FIELDS {
        if let Some(value) = world.get(old) {
            changes.push((flat, Some(flat_reference(value))));
        }
    }
    Ok(changes)
}

/// Each reference property of `fields`, with its references as readable text.
fn reference_properties(fields: &Mapping) -> Result<Vec<(&'static str, Option<Value>)>, String> {
    let mut changes = Vec::new();
    for key in REFERENCE_FIELDS {
        let Some(value) = fields.get(key) else {
            continue;
        };
        let flat = match value {
            Value::Sequence(values) => Value::Sequence(values.iter().map(flat_reference).collect()),
            _ => flat_reference(value),
        };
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

/// Marked data for the end of a note: `value` in a YAML fence that names its `path`.
fn fence(path: &str, value: &impl serde::Serialize) -> Result<String, String> {
    Ok(format!(
        "\n<!-- splat:yaml path={path} -->\n\n```yaml\n{}```\n",
        serde_yaml_ng::to_string(value).map_err(|e| e.to_string())?
    ))
}

/// Write a schema-2 note from its model: `fields`, and the `body` below the properties, which can
/// also hold marked data. The written note must read back to the same model, or nothing is returned.
pub fn write(path: &str, fields: &Mapping, body: &str) -> Result<String, String> {
    let entry = super::model::entry(path, body, fields)?;
    let kind = entry.kind.as_str();
    if ["campaign", "encounter_group", "encounter"].contains(&kind) {
        return super::list_formats::write(&entry, fields, body);
    }
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let character = entry.fields.contains_key("splat_character");
    // The stat table holds the data of these roots. Marked data holds what the table cannot.
    let stats = super::stat_blocks::owns(kind, character)
        .then(|| super::stat_blocks::section_and_extras(&entry.fields, kind))
        .transpose()?;
    let table_roots = match stats {
        Some(_) => super::stat_blocks::data_roots(kind),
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
        let sheet_data = character
            && ![
                "splat_schema",
                "splat_id",
                "splat_kind",
                "splat_key",
                "splat_name",
            ]
            .contains(&key);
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
    let mut body = body.to_owned();
    if let Some((section, extras)) = &stats {
        for (key, value) in extras {
            fences.push_str(&fence(key, value)?);
        }
        body = super::stat_blocks::without_marked_stats(&body, kind);
        if kind == "creature" {
            body = super::stat_blocks::fold_printed_stats(&body);
        }
        body = super::stat_blocks::insert_section(&body, section, kind);
    }
    if character {
        fences.push_str(&fence("splat_payload", &payload)?);
    }
    if let Some(pages) = entry
        .fields
        .get("splat_reference")
        .and_then(Value::as_mapping)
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
        body.push_str(&format!("{newline}## {title}{newline}"));
        body.push_str(&fences.replace('\n', newline));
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

/// Write a note from `fields` given as YAML, and the body below the properties.
/// Tests and seeded example data use this.
pub fn fixture(path: &str, fields: &str, body: &str) -> Result<String, String> {
    write(
        path,
        &serde_yaml_ng::from_str(fields).map_err(|e| e.to_string())?,
        body,
    )
}
