//! Small, lossless edits to one key in `splat_world`. Unsupported YAML stays untouched.
use serde_yaml_ng::Value;
use splat::content::{Entry, formats};

/// Whether an edit left each comment of the front matter. A rewritten list holds its values only.
fn keeps_comments(before: &str, after: &str) -> bool {
    let front = crate::session_notes::split_note(before).map_or("", |(front, _)| front);
    let mut comments = front.lines().filter_map(|line| match line.find(" #") {
        Some(at) => Some(&line[at..]),
        None => line.starts_with('#').then_some(line),
    });
    comments.all(|comment| after.contains(comment))
}

/// Adds the old name of a renamed note to its aliases.
pub(super) fn keep_alias(text: &str, old: &str) -> Result<String, String> {
    use super::properties::Properties;
    const UNSAFE: &str = "Check the aliases in Obsidian before keeping the old name.";
    let text = &*splat_content::normalise_line_endings(text);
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
    let names = Value::Sequence(names);
    let next = if split.is_some() {
        splat::content::patch_fields(text, &[(key, Some(names.clone()))]).map_err(|_| UNSAFE)?
    } else {
        let name = serde_json::to_string(old).map_err(|e| e.to_string())?;
        let body = text.trim_start_matches('\u{feff}');
        let bom = &text[..text.len() - body.len()];
        format!("{bom}---\n{key}: [{name}]\n---\n{body}")
    };
    fields.insert(key.into(), names);
    let (front, _) = crate::session_notes::split_note(&next).ok_or(UNSAFE)?;
    if Properties::read(Some(front)) != Properties::Read(fields) || !keeps_comments(text, &next) {
        return Err(UNSAFE.into());
    }
    Ok(next)
}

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

pub fn patch(text: &str, key: &str, value: Value) -> Result<String, String> {
    let text = &*splat_content::normalise_line_endings(text);
    let entry = Entry::parse("World.md", text)?;
    if let Some(reason) = super::details::unread(&entry, key) {
        return Err(reason);
    }
    let (flat, top) = property(&entry, key)?;
    let shadows = match flat {
        "tags" => entry.fields.contains_key("tag"),
        "aliases" => entry.fields.contains_key("alias"),
        _ => false,
    };
    let stored = (shadows || !value.as_sequence().is_some_and(Vec::is_empty))
        .then(|| formats::flat_reference(&value));
    let output = splat::content::patch_fields(text, &[(flat, stored)])?;
    if !keeps_comments(text, &output) {
        return Err("This value has a comment in its file. Edit it in Obsidian.".into());
    }
    let checked = Entry::parse("World.md", &output)?;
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
