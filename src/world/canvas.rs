//! Canvas file discovery and the file references a World rename can update.
//! The board itself owns layout, placement and editing.
use super::file_fault::{FileFault, read_note};
use crate::link_rename::PlannedEdits;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const FOLDER: &str = "Canvases";

/// Discover only names here. A broken canvas can still have its own tab.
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

/// The same checked writes and exact Undo as for Markdown links. A broken
/// canvas stays untouched and appears by name in the rename's report.
pub(super) fn plan(root: &Path, from: &str, to: &str, id: Uuid, edits: &mut PlannedEdits) {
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
            let after = retarget(&before, from, to, id)?;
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
    #[serde(rename = "splatNoteId")]
    note_id: Option<Uuid>,
}

/// Borrow the original JSON spans so a rename changes only the path bytes,
/// including in file nodes with a subpath. Keep all foreign data verbatim.
fn retarget(text: &str, from: &str, to: &str, id: Uuid) -> Result<Option<String>, String> {
    let board: Canvas<'_> =
        serde_json::from_str(text).map_err(|error| format!("Cannot read the canvas. {error}"))?;
    let mut out = String::new();
    let mut copied = 0;
    for node in board.nodes {
        if node.kind != "file" || node.note_id.is_some_and(|note| note != id) {
            continue;
        }
        let Some(raw) = node.file.map(RawValue::get) else {
            continue;
        };
        if !serde_json::from_str::<String>(raw).is_ok_and(|path| path == from) {
            continue;
        }
        // RawValue borrows its entire token directly from text, quotes included.
        let start = raw.as_ptr() as usize - text.as_ptr() as usize;
        out.push_str(&text[copied..start]);
        out.push_str(&serde_json::to_string(to).map_err(|error| error.to_string())?);
        copied = start + raw.len();
    }
    if copied == 0 {
        return Ok(None);
    }
    out.push_str(&text[copied..]);
    Ok(Some(out))
}
