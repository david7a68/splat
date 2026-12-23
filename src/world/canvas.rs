//! Canvas file discovery and the cards and links that a World rename can update.
use super::file_fault::{FileFault, read_note};
use crate::link_rename::{PlannedEdits, Renames};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const FOLDER: &str = "Canvases";

pub fn list(root: &Path) -> Result<Vec<String>, String> {
    let folder = root.join(FOLDER);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(FileFault::read(&folder, &error).message()),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| FileFault::read(&folder, &error).message())?;
        if let Some(name) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".canvas"))
            && !name.is_empty()
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

pub fn path(root: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(root.join(relative(name)?))
}

pub(crate) fn relative(name: &str) -> Result<String, String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return Err("Choose a canvas name without a folder.".into());
    }
    Ok(format!("{FOLDER}/{name}.canvas"))
}

pub(super) fn plan(
    root: &Path,
    (from, to, id): (&str, &str, Uuid),
    renames: Renames<'_>,
    edits: &mut PlannedEdits,
) {
    let names = match list(root) {
        Ok(names) => names,
        Err(why) => {
            edits.include(root, FOLDER.into(), Err(why));
            return;
        }
    };
    for name in names {
        let path = match relative(&name) {
            Ok(path) => path,
            Err(why) => {
                edits.include(root, format!("{name}.canvas"), Err(why));
                continue;
            }
        };
        let edit = read_note(root, &path).and_then(|before| {
            let card = |file: &str| (file == from).then(|| to.to_owned());
            let after = relinked(&before, id, &card, &|words| renames.changed(&path, words))?;
            Ok(after.map(|after| (before, after)))
        });
        edits.include(root, path, edit);
    }
}

#[derive(Deserialize)]
struct Canvas<'a> {
    #[serde(default, borrow)]
    nodes: Vec<Node<'a>>,
}

#[derive(Deserialize)]
struct Node<'a> {
    #[serde(rename = "type")]
    kind: String,
    #[serde(borrow)]
    file: Option<&'a RawValue>,
    #[serde(borrow)]
    text: Option<&'a RawValue>,
    #[serde(
        default,
        rename = "splatNoteId",
        deserialize_with = "crate::canvas::optional"
    )]
    note_id: Option<Uuid>,
}

/// What a word of a card becomes, when it changes.
type Becomes<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The canvas with other files in the cards of the note and other links in the text cards.
fn relinked(
    text: &str,
    id: Uuid,
    card: Becomes<'_>,
    words: Becomes<'_>,
) -> Result<Option<String>, String> {
    let board: Canvas<'_> =
        serde_json::from_str(text).map_err(|error| format!("Cannot read the canvas. {error}"))?;
    let mut out = String::new();
    let mut copied = 0;
    for node in board.nodes {
        let (raw, becomes) = match node.kind.as_str() {
            "file" if node.note_id.is_none_or(|note| note == id) => (node.file, card),
            "text" => (node.text, words),
            _ => continue,
        };
        let Some(raw) = raw.map(RawValue::get) else {
            continue;
        };
        let held = serde_json::from_str::<String>(raw).ok();
        let Some(new) = held.and_then(|held| becomes(&held)) else {
            continue;
        };
        let start = raw.as_ptr() as usize - text.as_ptr() as usize;
        out.push_str(&text[copied..start]);
        out.push_str(&serde_json::to_string(&new).map_err(|error| error.to_string())?);
        copied = start + raw.len();
    }
    if copied == 0 {
        return Ok(None);
    }
    out.push_str(&text[copied..]);
    Ok(Some(out))
}
