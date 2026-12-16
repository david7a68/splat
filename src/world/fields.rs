//! Small, lossless edits to one key in `splat_world`. Unsupported YAML stays untouched.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use serde_yaml_ng::Value;
use splat::content::{Entry, formats};

/// Rename can add an Obsidian alias to either a plain note or a typed note.
/// Preserve the property's spelling and every other property as written.
pub(super) fn keep_alias(text: &str, old: &str) -> Result<String, String> {
    use super::properties::Properties;
    const UNSAFE: &str = "Check the aliases in Obsidian before keeping the old name.";
    let split = crate::session_notes::split_note(text);
    let mut fields = match Properties::read(split.map(|(front, _)| front)) {
        Properties::Read(map) => map,
        Properties::None => Default::default(),
        Properties::Unread { .. } => return Err(UNSAFE.into()),
    };
    let key = if fields.contains_key("alias") && !fields.contains_key("aliases") {
        "alias"
    } else {
        "aliases"
    };
    let mut names = match fields.get(key) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(name)) => vec![Value::String(name.clone())],
        Some(Value::Sequence(names)) if names.iter().all(Value::is_string) => names.clone(),
        _ => return Err(UNSAFE.into()),
    };
    if names
        .iter()
        .filter_map(Value::as_str)
        .any(|name| splat::content::links::same_name(name, old))
    {
        return Ok(text.to_owned());
    }
    names.push(Value::String(old.to_owned()));
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let name = serde_json::to_string(old).map_err(|e| e.to_string())?;
    let next = if let Some((front, _)) = split {
        if let Some(previous) = fields.get(key).and_then(Value::as_sequence)
            && !previous.is_empty()
        {
            patch_list(text, key, previous, &names)?.ok_or(UNSAFE)?
        } else if let Some(current) = fields.get(key) {
            // Keep the original scalar, including its quoting and comment.
            // A later parse checks the complete mapping before we accept it.
            let raw = front
                .split_inclusive('\n')
                .find_map(|line| {
                    let (field, value) = line.split_once(':')?;
                    (field.trim_end() == key).then_some(value)
                })
                .ok_or(UNSAFE)?;
            let start = raw.as_ptr() as usize - text.as_ptr() as usize;
            let end = start + raw.len();
            let updated = if current.is_string() {
                format!("{newline}- {}- {name}{newline}", raw.trim_start())
            } else {
                let comment = raw.find('#').map_or("", |at| raw[at..].trim_end());
                format!(" [{name}] {comment}{newline}")
            };
            format!("{}{updated}{}", &text[..start], &text[end..])
        } else {
            let start = front.find('\n').ok_or(UNSAFE)? + 1;
            format!(
                "{}{key}: [{name}]{newline}{}",
                &text[..start],
                &text[start..]
            )
        }
    } else {
        let body = text.trim_start_matches('\u{feff}');
        let bom = &text[..text.len() - body.len()];
        format!("{bom}---{newline}{key}: [{name}]{newline}---{newline}{body}")
    };
    fields.insert(key.into(), Value::Sequence(names));
    let (front, _) = crate::session_notes::split_note(&next).ok_or(UNSAFE)?;
    if Properties::read(Some(front)) != Properties::Read(fields) {
        return Err(UNSAFE.into());
    }
    Ok(next)
}

/// Obsidian also reads `tag` and `alias`. Keep the spelling a hand-written note uses.
fn property(entry: &Entry, key: &str) -> Result<(&'static str, bool), String> {
    let world = entry
        .fields
        .get("splat_world")
        .ok_or("Missing World properties")?;
    let flat = match key {
        "tags" if !entry.fields.contains_key("tags") && entry.fields.contains_key("tag") => "tag",
        "tags" => "tags",
        "aliases" if world.get("aliases").is_none() && entry.fields.contains_key("alias") => {
            "alias"
        }
        _ => {
            formats::WORLD_FIELDS
                .iter()
                .find(|(old, _)| *old == key)
                .ok_or("Unknown World field")?
                .1
        }
    };
    Ok((flat, matches!(flat, "tag" | "tags" | "alias")))
}

fn refused(entry: &Entry, key: &str) -> Option<String> {
    // The status editor also repairs an unread status.
    if key == "status" {
        return None;
    }
    formats::unread_world(entry, key).map(|flag| super::copy_words(flag.short_message()))
}

pub fn patch(text: &str, key: &str, value: Value) -> Result<String, String> {
    let entry = Entry::parse("World.md", text)?;
    if let Some(reason) = refused(&entry, key) {
        return Err(reason);
    }
    let (flat, top) = property(&entry, key)?;
    // An empty list removes its property, unless that would reveal an older spelling.
    let shadows = match flat {
        "tags" => entry.fields.contains_key("tag"),
        "aliases" => entry.fields.contains_key("alias"),
        _ => false,
    };
    let stored = (shadows || !value.as_sequence().is_some_and(Vec::is_empty))
        .then(|| formats::flat_reference(&value));
    let previous = if top {
        entry.fields.get(flat)
    } else {
        entry.fields["splat_world"].get(key)
    };
    let output = if let Some(items) = stored.as_ref().and_then(Value::as_sequence)
        && let Some(previous) = previous.and_then(Value::as_sequence)
        && !previous.is_empty()
        && !items.is_empty()
        && let Some(patched) = patch_list(text, flat, previous, items)?
    {
        patched
    } else {
        splat::content::patch_fields(text, &[(flat, stored)])?
    };
    let checked = Entry::parse("World.md", &output)?;
    if let Some(reason) = refused(&checked, key) {
        return Err(reason);
    }
    let mut expected = (*entry.fields).clone();
    let (fields, name, after) = if top {
        (&mut expected, flat, checked.fields.get(flat))
    } else {
        let fields = expected
            .get_mut("splat_world")
            .and_then(Value::as_mapping_mut)
            .ok_or("Missing World properties")?;
        (fields, key, checked.fields["splat_world"].get(key))
    };
    match after {
        Some(value) => fields.insert(name.into(), value.clone()),
        None => fields.remove(name),
    };
    if *checked.fields != expected {
        return Err("Edit changed another World value".into());
    }
    Ok(output)
}

/// A Part of list the note reader could not read: the line of the value it names, and the
/// reader's own message, which quotes that value and says how to write it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Unread {
    pub line: usize,
    /// The reader's sentence, with a long value cut around `…` (round 25 FD4).
    pub reason: String,
    /// The same sentence with the value whole, for the warning's hover and accessible name.
    pub whole: String,
}

/// Identify the list by its parser flag, even when the bad value is on a later line.
pub fn unread_groups(entry: &Entry) -> Option<Unread> {
    formats::unread_world(entry, "part_of").map(|flag| Unread {
        line: flag.line,
        reason: super::copy_words(flag.short_message()),
        whole: super::copy_words(&flag.message),
    })
}

/// Retain the source spelling of each kept value, including aliases, quotes and comments.
fn patch_list(
    text: &str,
    flat: &str,
    previous: &[Value],
    items: &[Value],
) -> Result<Option<String>, String> {
    const UNSAFE: &str = "This list could not be edited safely. Edit it in Obsidian.";
    let (_, body) = crate::session_notes::split_note(text).ok_or("Missing front matter")?;
    let front_end = text.len() - body.len();
    let mut offset = 0;
    let mut start = None;
    let mut stop = front_end;
    for line in text[..front_end].split_inclusive('\n') {
        if start.is_none() {
            if line.split_once(':').is_some_and(|(key, _)| {
                serde_yaml_ng::from_str::<String>(key).is_ok_and(|key| key == flat)
            }) {
                start = Some(offset);
            }
        } else if (!line.trim().is_empty() && !line.starts_with([' ', '\t', '-', '#']))
            || line.trim() == "---"
        {
            stop = offset;
            break;
        }
        offset += line.len();
    }
    let Some(start) = start else { return Ok(None) };
    let raw = &text[start..stop];
    let map: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(raw).map_err(|e| e.to_string())?;
    let Some(raw_previous) = map.get(flat).and_then(Value::as_sequence) else {
        return Ok(None);
    };
    // A single, unquoted [[Name]] is one scalar written using YAML list syntax.
    if matches!(raw_previous.as_slice(), [Value::Sequence(inner)] if matches!(inner.as_slice(), [Value::String(_)]))
    {
        return Ok(None);
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let colon = raw.find(':').unwrap() + 1;
    let mut value_start = colon;
    loop {
        value_start += raw[value_start..].len() - raw[value_start..].trim_start().len();
        if raw[value_start..].starts_with('#')
            && let Some(end) = raw[value_start..].find('\n')
        {
            value_start += end + 1;
        } else {
            break;
        }
    }
    let mut encoded = Vec::new();
    let mut expected_items = Vec::new();
    let mut positions = std::collections::HashMap::<_, Vec<_>>::new();
    for (at, value) in previous.iter().enumerate().rev() {
        positions
            .entry(value.as_str().ok_or(UNSAFE)?)
            .or_default()
            .push(at);
    }
    let (prefix, originals, suffix, flow) = if raw[value_start..].starts_with('[') {
        // List values are strings. Commas and ] inside quotes are part of the string.
        let mut quote = None;
        let mut escaped = false;
        let mut comment = false;
        let mut begin = value_start + 1;
        let mut pieces = Vec::new();
        let mut end = None;
        for (at, ch) in raw.char_indices().filter(|(at, _)| *at > value_start) {
            if comment {
                if ch == '\n' {
                    comment = false;
                } else {
                    continue;
                }
            }
            if ch == '#' && quote.is_none() && raw.as_bytes()[at - 1].is_ascii_whitespace() {
                comment = true;
                continue;
            }
            if !escaped && matches!(ch, '\'' | '"') {
                if quote == Some(ch) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(ch);
                }
            }
            if quote.is_none() && matches!(ch, ',' | ']') {
                pieces.push(&raw[begin..at]);
                begin = at + 1;
                if ch == ']' {
                    end = Some(at);
                    break;
                }
            }
            escaped = ch == '\\' && quote == Some('"') && !escaped;
        }
        let end = end.ok_or(UNSAFE)?;
        (&raw[..value_start + 1], pieces, &raw[end..], true)
    } else {
        let mut starts = Vec::new();
        let mut at = 0;
        let mut indent = None;
        for line in raw.split_inclusive('\n') {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            if line[spaces..].starts_with("- ") && indent.is_none_or(|indent| spaces == indent) {
                indent = Some(spaces);
                starts.push(at);
            }
            at += line.len();
        }
        let Some(first) = starts.first().copied() else {
            return Err(UNSAFE.into());
        };
        // A standalone comment after the list can describe the next property.
        // Keep it outside the last item's span, including when that item is removed.
        let mut data_end = raw.len();
        for line in raw.split_inclusive('\n').rev() {
            if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
                break;
            }
            data_end -= line.len();
        }
        let pieces = starts
            .iter()
            .enumerate()
            .map(|(i, at)| &raw[*at..starts.get(i + 1).copied().unwrap_or(data_end)])
            .collect();
        (&raw[..first], pieces, &raw[data_end..], false)
    };
    if originals.len() != previous.len() {
        return Err(UNSAFE.into());
    }
    for item in items {
        let words = item.as_str().ok_or(UNSAFE)?;
        if let Some(at) = positions.get_mut(words).and_then(Vec::pop) {
            expected_items.push(raw_previous[at].clone());
            encoded.push(originals[at].to_owned());
        } else {
            expected_items.push(item.clone());
            encoded.push(if flow {
                // A comma or closing bracket in a name must stay inside the scalar.
                format!(
                    " {}",
                    serde_json::to_string(words).map_err(|e| e.to_string())?
                )
            } else {
                let scalar = serde_yaml_ng::to_string(item).map_err(|e| e.to_string())?;
                format!(
                    "{}- {}{newline}",
                    originals[0].split('-').next().unwrap_or(""),
                    scalar.trim_end().replace('\n', &format!("{newline}  "))
                )
            });
        }
    }
    let replacement = format!(
        "{prefix}{}{suffix}",
        encoded.join(if flow { "," } else { "" })
    );
    // A comment between items cannot safely be assigned to either one.
    let comment = |line: &&str| line.trim_start().starts_with('#');
    if !raw
        .lines()
        .filter(comment)
        .eq(replacement.lines().filter(comment))
    {
        return Err(UNSAFE.into());
    }
    let mut expected = map;
    expected.insert(flat.into(), Value::Sequence(expected_items));
    let checked: serde_yaml_ng::Mapping =
        serde_yaml_ng::from_str(&replacement).map_err(|e| e.to_string())?;
    if checked != expected {
        return Err(UNSAFE.into());
    }
    Ok(Some(format!(
        "{}{replacement}{}",
        &text[..start],
        &text[stop..]
    )))
}
