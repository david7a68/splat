//! Canvas file discovery, and the cards and links that change when a World note moves or goes.
use super::file_fault::{FileFault, read_note};
use crate::link_rename::{Asked, PlannedEdits, Renames, Shows, To};
use serde::Deserialize;
use serde_json::value::{RawValue, to_raw_value};
use splat::content::links::{same_name, with_edits};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(crate) const FOLDER: &str = "Canvases";
const EXTENSION: &str = ".canvas";

/// Offer only a link that the editor reads back with the same name.
pub fn link(name: &str, shown: Option<&str>) -> Option<String> {
    let shown = shown.unwrap_or(name);
    let target = format!("{name}{EXTENSION}");
    let link = format!("[[{target}|{shown}]]");
    let whole =
        !name.contains('#') && crate::note_editor::parsed_link(&link)? == (target, shown.into());
    whole.then_some(link)
}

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
            .and_then(|s| s.strip_suffix(EXTENSION))
            && !name.is_empty()
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// How a link leads to the file of a canvas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Leads {
    ByPath,
    /// By the name of the file, which a canvas in another folder can have too.
    ByName,
}

/// Whether a link leads to the canvas in `file`, as Obsidian finds it. `placed`: the path that the
/// link counts to from the folder of its note.
pub(crate) fn leads(file: &str, path: &str, placed: Option<&str>) -> Option<Leads> {
    let name = file.rsplit('/').next().unwrap_or(file);
    if same_name(path, file) || placed.is_some_and(|placed| same_name(placed, file)) {
        return Some(Leads::ByPath);
    }
    same_name(path, name).then_some(Leads::ByName)
}

/// The canvas that a link leads to. The case of letters decides only between two files.
pub(crate) fn linked<'a>(
    canvases: &'a [String],
    path: &str,
    placed: Option<&str>,
) -> Option<&'a String> {
    let path = path.trim();
    let own = path.strip_suffix(EXTENSION)?;
    let own = own.rsplit('/').next().unwrap_or(own);
    let found = canvases.iter().filter(|canvas| same_name(canvas, own));
    let found = found
        .filter(|canvas| relative(canvas).is_ok_and(|file| leads(&file, path, placed).is_some()));
    let found: Vec<_> = found.collect();
    let exact = found.iter().find(|canvas| **canvas == own);
    exact.or(found.first()).copied()
}

pub fn path(root: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(root.join(relative(name)?))
}

pub fn relative(name: &str) -> Result<String, String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return Err("Choose a canvas name without a folder.".into());
    }
    Ok(format!("{FOLDER}/{name}{EXTENSION}"))
}

/// `to`: the new file in the cards of the note, or the words of its cards when links become text.
pub(super) fn plan(
    root: &Path,
    (from, to, id): (&str, &str, Uuid),
    renames: Renames<'_>,
    edits: &mut PlannedEdits,
) {
    let names = match list(root) {
        Ok(names) => names,
        Err(why) => {
            edits.keep(FOLDER, why);
            return;
        }
    };
    for name in names {
        let path = match relative(&name) {
            Ok(path) => path,
            Err(why) => {
                edits.keep(&format!("{name}.canvas"), why);
                continue;
            }
        };
        let mut asked = Asked::default();
        let edit = read_note(root, &path).and_then(|before| {
            let mut new = |held: &str, is_file: bool| {
                if is_file {
                    let follows = (held == from).then(|| to.to_owned());
                    return asked.link(To::Card(held.to_owned()), Ok(follows));
                }
                // The words of a card are a body: `---` starts no properties in them.
                let edits = renames.in_body(&path, held, &mut asked);
                (!edits.is_empty()).then(|| with_edits(held, &edits))
            };
            let linked = |words: &str| renames.changed(&path, words).is_some();
            let after = match relinked(&before, id, matches!(renames.shows, Shows::Text), &mut new)
            {
                Err(_) if !crate::canvas::may_reference(&before, Some(from), id, linked) => None,
                after => after?,
            };
            Ok(after.map(|after| (before, after)))
        });
        edits.include(root, path, edit, asked);
    }
}

#[derive(Deserialize)]
struct Canvas<'a> {
    #[serde(default, borrow)]
    nodes: Vec<&'a RawValue>,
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

/// The canvas with other files in the cards of the note and other links in the text cards. `new`
/// gets the file of a card or the words of a text card, and whether it is a file. With `as_text`
/// a card of the note becomes a text card with the new words.
fn relinked(
    text: &str,
    id: Uuid,
    as_text: bool,
    new: &mut dyn FnMut(&str, bool) -> Option<String>,
) -> Result<Option<String>, String> {
    let unread = |error| format!("Cannot read the canvas. {error}");
    let board: Canvas<'_> = serde_json::from_str(text).map_err(unread)?;
    let mut edits = Vec::new();
    for card in board.nodes {
        let node: Node<'_> = serde_json::from_str(card.get()).map_err(unread)?;
        let is_file = node.kind == "file" && node.note_id.is_none_or(|note| note == id);
        let raw = match node.kind.as_str() {
            "file" if is_file => node.file,
            "text" => node.text,
            _ => continue,
        };
        let Some(raw) = raw else {
            continue;
        };
        let held = serde_json::from_str::<String>(raw.get()).ok();
        let new = held.and_then(|held| new(&held, is_file));
        let Some(new) = new else {
            continue;
        };
        let new = to_raw_value(&new).map_err(|error| error.to_string())?;
        let (old, new) = match is_file && as_text {
            true => (card.get(), text_card(card, new)?),
            false => (raw.get(), new.get().to_owned()),
        };
        let start = old.as_ptr() as usize - text.as_ptr() as usize;
        edits.push((start..start + old.len(), new));
    }
    Ok((!edits.is_empty()).then(|| with_edits(text, &edits)))
}

/// The card of a file as a text card. Its ID, place, size and colour stay, and so do its arrows.
fn text_card(card: &RawValue, words: Box<RawValue>) -> Result<String, String> {
    let write = |error: serde_json::Error| error.to_string();
    let mut card: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(card.get()).map_err(write)?;
    card.retain(|key, _| !["file", "subpath", "splatNoteId"].contains(&&**key));
    card.insert("type".into(), to_raw_value("text").map_err(write)?);
    card.insert("text".into(), words);
    serde_json::to_string(&card).map_err(write)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_of_a_file_becomes_a_text_card_in_its_place() {
        let id = Uuid::from_u128(1);
        let other = r#"{ "id":"b", "type":"file", "file":"Ash.md", "x":1 }"#;
        let words = r#"{ "id":"c", "type":"text", "text":"By Hob", "x":1 }"#;
        let board = |card: &str| {
            format!(r#"{{ "nodes":[{card}, {other}, {words}], "edges":[ {{"fromNode":"a"}} ] }}"#)
        };
        let card = format!(
            r#"{{"type":"file","id":"a","x":1.50,"file":"Hob.md","subpath":"Log","splatNoteId":"{id}","color":"4"}}"#
        );
        let mut new = |held: &str, is_file: bool| {
            (is_file && held == "Hob.md").then(|| "Hob, \"the smith\"".to_owned())
        };
        let after = relinked(&board(&card), id, true, &mut new)
            .unwrap()
            .unwrap();
        let text = r#"{"color":"4","id":"a","text":"Hob, \"the smith\"","type":"text","x":1.50}"#;
        assert_eq!(after, board(text));
    }
}
