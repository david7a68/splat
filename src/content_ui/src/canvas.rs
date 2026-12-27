//! The lossless Canvas document and the checks World makes before removing a note.
use crate::world::canvas::{list, relative};
use serde::Deserialize;
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
use splat_campaign::file_batch::{Change, FileAct, Print};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Weak},
};
use uuid::Uuid;

/// Bad optional metadata stays in the source and does not prevent reading the card.
pub fn optional<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

type Fields = BTreeMap<String, Box<RawValue>>;

fn fields(bytes: &[u8]) -> serde_json::Result<Fields> {
    // Collecting straight into a map would discard all but the last copy of a field.
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = Fields;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a canvas object")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut fields = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if fields.contains_key(&key) {
                    return Err(serde::de::Error::custom(format!(
                        "Duplicate field “{key}”."
                    )));
                }
                fields.insert(key, map.next_value()?);
            }
            Ok(fields)
        }
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let fields = serde::Deserializer::deserialize_map(&mut reader, Unique)?;
    reader.end()?;
    Ok(fields)
}

#[derive(Clone)]
pub struct Item {
    value: Value,
    raw: Box<RawValue>,
}

impl std::ops::Deref for Item {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.value
    }
}

impl Item {
    pub fn new(value: Value) -> Self {
        Self {
            raw: to_raw_value(&value).expect("JSON value"),
            value,
        }
    }

    fn read(raw: Box<RawValue>) -> serde_json::Result<Self> {
        let mut value = serde_json::Map::new();
        for (key, field) in fields(raw.get().as_bytes())? {
            value.insert(key, serde_json::from_str(field.get())?);
        }
        Ok(Self {
            value: Value::Object(value),
            raw,
        })
    }

    // Keep the source of fields that a move, label or reconnect did not change.
    pub fn edit(&mut self, change: impl FnOnce(&mut Value)) {
        let mut value = self.value.clone();
        change(&mut value);
        let mut raw = fields(self.raw.get().as_bytes()).expect("a parsed item");
        raw.retain(|key, _| value.get(key).is_some());
        for (key, field) in value.as_object().expect("an item") {
            if self.value.get(key) != Some(field) {
                raw.insert(key.clone(), to_raw_value(field).expect("JSON value"));
            }
        }
        self.raw = to_raw_value(&raw).expect("JSON fields");
        self.value = value;
    }
}

#[derive(Clone, Default)]
pub struct Document {
    pub nodes: Vec<Item>,
    pub edges: Vec<Item>,
    extra: Fields,
}

impl Document {
    fn parse(path: &str, text: &str) -> Result<Self, String> {
        Self::read(text.as_bytes()).map_err(|error| format!("Cannot read {path}. {error}"))
    }

    pub fn read(bytes: &[u8]) -> serde_json::Result<Self> {
        let mut extra = fields(bytes)?;
        let mut items = |key: &str| -> serde_json::Result<Vec<Item>> {
            let Some(array) = extra.remove(key) else {
                return Ok(Vec::new());
            };
            let raw: Vec<Box<RawValue>> = serde_json::from_str(array.get())?;
            raw.into_iter().map(Item::read).collect()
        };
        Ok(Self {
            nodes: items("nodes")?,
            edges: items("edges")?,
            extra,
        })
    }

    pub fn text(&self) -> Result<String, String> {
        let mut fields = self.extra.clone();
        for (key, items) in [("nodes", &self.nodes), ("edges", &self.edges)] {
            let raw: Vec<_> = items.iter().map(|item| &item.raw).collect();
            fields.insert(key.into(), to_raw_value(&raw).expect("JSON items"));
        }
        serde_json::to_string_pretty(&fields)
            .map(|text| text + "\n")
            .map_err(|error| format!("Cannot save the canvas. {error}"))
    }
}

/// A card's act, while its canvas can undo it: its bytes are the whole canvas, twice.
#[derive(Clone)]
pub struct Placement(Weak<FileAct>);

impl Placement {
    pub fn new(act: &Arc<FileAct>) -> Self {
        Self(Arc::downgrade(act))
    }

    pub fn current(&self) -> Option<Arc<FileAct>> {
        // A later move can have been undone. check_cards compares the path and
        // all the bytes before taking the placement back with its note.
        self.0.upgrade()
    }
}

pub(crate) fn stamps(root: &Path) -> Result<Vec<(String, crate::world::Stamp)>, String> {
    list(root)?
        .into_iter()
        .map(|name| {
            let path = relative(&name)?;
            let stamp = crate::world::Stamp::at(&root.join(&path))
                .ok_or_else(|| format!("Cannot check {path}. The note stays."))?;
            Ok((path, stamp))
        })
        .collect()
}

/// Broken JSON can still contain intact file names. Decode each string with the
/// JSON reader so escaped separators and Unicode count too. A broken string or
/// a stray escape leaves the reference uncertain, so keep the note.
pub(crate) fn may_reference(
    mut text: &str,
    file: Option<&str>,
    id: Uuid,
    linked: impl Fn(&str) -> bool,
) -> bool {
    loop {
        let (plain, rest) = text.split_at(text.find('"').unwrap_or(text.len()));
        if file.is_some_and(|file| plain.contains(file))
            || plain.contains('\\')
            || plain
                .split(['{', '}', '[', ']', ':', ','])
                .any(|part| Uuid::parse_str(part.trim()).ok() == Some(id))
        {
            return true;
        }
        if rest.is_empty() {
            return false;
        }
        let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let Some(Ok(value)) = strings.next() else {
            return true;
        };
        if file.is_some_and(|file| value == file)
            || Uuid::parse_str(&value).ok() == Some(id)
            || linked(&value)
        {
            return true;
        }
        text = &rest[strings.byte_offset()..];
    }
}

/// Check each file the batch will write, including one restored by Undo.
/// This also works before the campaign index is ready.
pub fn check_changes((id, root): (Uuid, &Path), files: &[Change]) -> Result<(), String> {
    let mut paths = Vec::with_capacity(files.len());
    for file in files {
        let path = file
            .path
            .strip_prefix(root)
            .map_err(|_| format!("{} is outside the campaign folder.", file.path.display()))?;
        paths.push(path);
    }
    splat::content::check_campaign_files(root, id, paths.into_iter())
}

/// A conversion also holds the Markdown file, in the opposite order after Undo.
pub fn board_changes(act: &FileAct) -> impl Iterator<Item = &Change> {
    act.files()
        .iter()
        .filter(|f| !splat::content::is_note_file(&f.path))
}

/// A second reference blocks deletion. Only the single, unchanged placement
/// added with this note may go back in the same batch as the note.
pub(crate) fn check_removal(
    root: &Path,
    target: &crate::world::files::Target,
    boards: &[(String, crate::world::Stamp)],
    original: Option<Arc<FileAct>>,
) -> Result<Option<Change>, String> {
    check_cards(root, target.id, Some(target), original, boards)
}

/// Restoring a plain file retires its typed ID. A path-only card still opens it.
pub(crate) fn check_retired_id(root: &Path, id: Uuid) -> Result<(), String> {
    check_cards(root, id, None, None, &stamps(root)?).map(|_| ())
}

fn check_cards(
    root: &Path,
    id: Uuid,
    target: Option<&crate::world::files::Target>,
    original: Option<Arc<FileAct>>,
    boards: &[(String, crate::world::Stamp)],
) -> Result<Option<Change>, String> {
    let uses = |node: &Value| {
        let typed = Uuid::deserialize(&node["splatNoteId"]).ok();
        let by_id = typed == Some(id);
        node["type"] == "file"
            && match target {
                Some(t) => node["file"] == t.path && (typed.is_none() || by_id),
                None => by_id,
            }
    };
    let mut restore = None;
    for (path, _) in boards {
        let bytes = crate::world::file_fault::read_note(root, path)?;
        let linked = |words: &str| target.is_some_and(|t| t.linked_in_body(path, words));
        let document = match Document::parse(path, &bytes) {
            Ok(document) => document,
            Err(_) if !may_reference(&bytes, target.map(|t| t.path.as_str()), id, linked) => {
                continue;
            }
            Err(why) => return Err(why),
        };
        // Text cards survive even when Undo takes back its own file card.
        let text =
            |node: &Item| node["type"] == "text" && node["text"].as_str().is_some_and(linked);
        if document.nodes.iter().any(text) {
            return Err(format!("{path} links to this note. Remove the link first."));
        }
        let count = document.nodes.iter().filter(|node| uses(node)).count();
        if count == 0 {
            continue;
        }
        if count == 1
            && let Some(act) = &original
            && let Some(added) = board_changes(act).next()
            && added.path == root.join(path)
            && added.after.as_deref().map(Print::of) == Some(Print::of(bytes.as_bytes()))
        {
            restore = Some(Change {
                path: added.path.clone(),
                before: Some(bytes.into_bytes()),
                after: added.before.clone(),
            });
        } else {
            return Err(format!("{path} uses this note. Remove its card first."));
        }
    }
    Ok(restore)
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_campaign::file_batch::outside;

    #[test]
    fn unreadable_boards_keep_notes_they_might_reference() {
        let root = tempfile::tempdir().unwrap();
        let path = crate::world::canvas::path(root.path(), "Bridge").unwrap();
        let entry = crate::world::note_entry("Places/Élan.md", "Élan", String::new());
        let id = entry.id;
        let target = crate::world::files::Target::for_links(&entry);
        let check = |text: &str| {
            outside::create(&path, text).unwrap();
            let boards = stamps(root.path()).unwrap();
            check_removal(root.path(), &target, &boards, None)
        };
        let by_id = format!(r#"{{"nodes":[{{"splatNoteId":"{id}"}}"#);
        for (kind, text) in [
            (
                "escaped path",
                r#"{"nodes":[{"file":"Places\/\u00c9lan.md"}"#,
            ),
            ("note ID", by_id.as_str()),
            ("unfinished string", r#"{"nodes":[{"file":"Places\/\u00"#),
            ("unquoted path", r#"{"nodes":[{"file":Places/Élan.md}"#),
        ] {
            assert!(
                check(text).is_err_and(|why| why.contains("Bridge.canvas")),
                "{kind} on an unreadable board must keep the note"
            );
        }
        assert!(
            matches!(
                check(r#"{"nodes":[{"file":"Places\/\u00c9tang.md"}"#),
                Ok(None)
            ),
            "an unrelated broken board must allow removal"
        );
        outside::write(&path, &by_id).unwrap();
        assert!(
            check_retired_id(root.path(), id).is_err_and(|why| why.contains("Bridge.canvas")),
            "an unreadable card still needs its assigned identity"
        );
        // Restoring a plain file keeps its path and the links that use it.
        outside::write(
            &path,
            r#"{"nodes":[{"file":"Places\/\u00c9lan.md","label":""}"#,
        )
        .unwrap();
        assert!(
            check_retired_id(root.path(), id).is_ok(),
            "a path and an empty label do not depend on the assigned identity"
        );
    }
}
