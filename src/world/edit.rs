//! The text of a World note between its fields and its title, and the words of its values.
use super::{link_name, picked_link, reference};
use crate::{
    lookup::{ContentIndex, Item},
    session_notes as sessions,
};
use serde_yaml_ng::Value;
use splat::content::Entry;

pub(super) fn saved(name: &str, path: &str) -> String {
    format!("Saved “{name}” in {path}.")
}
pub const STATUS_HINT: &str = "E.g. alive";

pub fn editable(item: &Item, index: &ContentIndex) -> bool {
    item.entry.kind == "world"
        && item.is_private()
        && !index.duplicate_world.contains_key(&item.entry.path)
}

pub fn editable_text(item: &Item, index: &ContentIndex) -> bool {
    editable(item, index)
        || (item.is_world_note()
            && item.is_campaign_file()
            && crate::library::note_path_rule(&item.entry.path).is_none())
}

pub fn split_text<'a>(file: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let (front, body) =
        sessions::split_note(file).unwrap_or(("", file.trim_start_matches('\u{feff}')));
    let entry = if front.contains("splat_name") {
        Entry::parse("note.md", file).ok()
    } else {
        None
    };
    let name = entry.as_ref().map_or(name, |entry| entry.name.as_str());
    let text = editor_body(body, name);
    Some((&file[..file.len() - text.len()], text))
}

pub fn editor_body<'a>(body: &'a str, name: &str) -> &'a str {
    let mut text = body.trim_start_matches(['\r', '\n']);
    let end = text.find('\n').map_or(text.len(), |at| at + 1);
    if text[..end]
        .trim_end()
        .strip_prefix("# ")
        .is_some_and(|title| title.trim().eq_ignore_ascii_case(name.trim()))
    {
        text = text[end..].trim_start_matches(['\r', '\n']);
    }
    text
}

pub(super) fn value_target(index: &ContentIndex, value: &Value) -> Option<usize> {
    index
        .world_value_target(value)
        .or_else(|| reference(value).and_then(|reference| index.position_of(&reference)))
}

pub(super) fn value_name(index: &ContentIndex, value: &Value, label: &str) -> String {
    value_target(index, value)
        .map(|at| index.items[at].entry.name.clone())
        .unwrap_or_else(|| {
            if super::empty_optional(value) {
                "not set".into()
            } else {
                link_name(value, label)
            }
        })
}

pub(super) fn stored_value(index: &ContentIndex, mut value: Value) -> Value {
    if let Value::Mapping(fields) = &mut value {
        fields.remove("link");
    }
    reference(&value)
        .and_then(|r| index.position_of(&r))
        .map(|at| picked_link(index, at, false))
        .unwrap_or(value)
}
