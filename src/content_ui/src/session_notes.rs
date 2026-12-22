//! The campaign's session folder, its notes and their links.
use crate::content_workspace::CampaignDocument;
use crate::note_editor::comments::Commented;
use crate::persistence::Campaign;
use serde_yaml_ng::Value;
use splat::content::Entry;
use splat_campaign::campaign::StorageFolder;
pub use splat_campaign::note::split_note;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const FOLDER_FIELD: &str = "splat_session_storage";
pub const DEFAULT_FOLDER: &str = "Sessions";
pub const TEMPLATES: &str = "Templates";
pub const RECORDINGS: &str = "Recordings";

pub fn folder_setting(campaign: &Campaign) -> Result<String, String> {
    let document = CampaignDocument::load(campaign)?;
    let entry = Entry::parse(&document.path, &document.text)?;
    directory(&entry)
}

fn directory(entry: &Entry) -> Result<String, String> {
    let field = entry.fields.get(FOLDER_FIELD);
    let name = field.and_then(|field| field.get("directory"));
    let name = name.map_or(Some(DEFAULT_FOLDER), Value::as_str);
    Ok(name.ok_or("The session folder must be text.")?.to_owned())
}

pub fn resolve(campaign: &Campaign, name: &str) -> Result<PathBuf, String> {
    campaign.storage_folder(name, StorageFolder::Sessions)
}

pub fn folder(campaign: &Campaign) -> Result<PathBuf, String> {
    folder_typed(campaign).map_err(String::from)
}

pub fn folder_typed(campaign: &Campaign) -> Result<PathBuf, FolderFault> {
    folder_of(&CampaignDocument::load(campaign)?)
}

pub(crate) fn folder_of(document: &CampaignDocument) -> Result<PathBuf, FolderFault> {
    let entry = Entry::parse(&document.path, &document.text)?;
    let path = resolve(&document.campaign, &directory(&entry)?)?;
    if entry.fields.contains_key(FOLDER_FIELD) && !path.is_dir() {
        return Err(FolderFault::Missing(path));
    }
    Ok(path)
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub id: Uuid,
    pub number: u32,
    pub title: String,
    pub date: String,
    pub path: PathBuf,
    pub also: Vec<PathBuf>,
}

impl Note {
    pub fn label(&self) -> String {
        match self.title.trim() {
            "" => format!("Session {}", self.number),
            title => format!("Session {}: {title}", self.number),
        }
    }

    pub fn link(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
}

pub fn properties_yaml(text: &str) -> Option<&str> {
    let front = split_note(text)?.0.trim_start_matches('\u{feff}');
    Some(
        front
            .trim_end()
            .strip_suffix("---")?
            .trim_start_matches("---"),
    )
}

pub fn parse_note(path: &Path, text: &str) -> Option<Note> {
    let value: Value = serde_yaml_ng::from_str(properties_yaml(text)?).ok()?;
    let id = Uuid::parse_str(value.get("session_id")?.as_str()?).ok()?;
    let text_of = |name: &str| match value.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let number = value.get("session_number").and_then(Value::as_u64);
    Some(Note {
        id,
        number: number.and_then(|n| n.try_into().ok()).unwrap_or(0),
        title: text_of("session_title"),
        date: text_of("session_date"),
        path: path.to_owned(),
        also: Vec::new(),
    })
}

pub fn unreadable_note(path: &Path, text: &str) -> bool {
    text.lines().any(|line| line.starts_with("session_id:")) && parse_note(path, text).is_none()
}

pub fn unread(path: &Path) -> bool {
    fs::read_to_string(path).map_or(true, |text| unreadable_note(path, &text))
}

pub fn list_notes(folder: &Path) -> Vec<Note> {
    let notes = note_paths(folder)
        .into_iter()
        .filter_map(|path| parse_note(&path, &fs::read_to_string(&path).ok()?))
        .collect();
    order_notes(folder, notes, &known_notes(folder))
}

/// Newest first. The files that claim one session are one note, at the path that `known` gives
/// it, else at the shortest: a sync conflict's copy never wins.
pub fn order_notes(
    folder: &Path,
    mut notes: Vec<Note>,
    known: &BTreeMap<Uuid, PathBuf>,
) -> Vec<Note> {
    notes.sort_by_key(|note| {
        (
            known
                .get(&note.id)
                .is_none_or(|path| folder.join(path) != note.path),
            note.path.as_os_str().len(),
            note.path.clone(),
        )
    });
    let mut unique: BTreeMap<Uuid, Note> = BTreeMap::new();
    for note in notes {
        match unique.get_mut(&note.id) {
            Some(kept) => kept.also.push(note.path),
            None => _ = unique.insert(note.id, note),
        }
    }
    let mut notes: Vec<_> = unique.into_values().collect();
    notes.sort_by(|a, b| (b.number, &b.date, &a.path).cmp(&(a.number, &a.date, &b.path)));
    notes
}

pub fn note_paths(folder: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        let name = file.file_name();
        if name.to_string_lossy().starts_with('.') || name == TEMPLATES || name == RECORDINGS {
            continue;
        }
        let kind = file.file_type();
        if kind.as_ref().is_ok_and(|kind| kind.is_dir()) {
            paths.extend(note_paths(&path));
        } else if kind.is_ok_and(|kind| kind.is_file()) && splat::content::is_note_file(&path) {
            paths.push(path);
        }
    }
    paths
}

pub const NOTE_PATHS: &str = splat_campaign::file_batch::owned::NOTE_PATHS;

pub fn known_notes(folder: &Path) -> BTreeMap<Uuid, PathBuf> {
    fs::read(folder.join(NOTE_PATHS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn file_safe(text: &str) -> String {
    text.chars()
        .filter(|&c| !r##"/\:*?"<>|#^[]"##.contains(c))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn plain_links(text: &str) -> String {
    splat::content::uses::map_link_words(text, |inner| {
        inner.rsplit('|').next().unwrap_or(inner).trim()
    })
}

/// Replace line `at`, or take it out with `None`, only while it still holds `line`.
pub fn change_line(body: &str, at: usize, line: &str, new: Option<&str>) -> Option<String> {
    let mut lines = body.split_inclusive('\n');
    let start: usize = lines.by_ref().take(at).map(str::len).sum();
    let old = lines.next()?;
    if old.trim_end_matches(['\n', '\r']) != line {
        return None;
    }
    let len = new.map_or(old.len(), |_| line.len());
    let mut out = body.to_owned();
    out.replace_range(start..start + len, new.unwrap_or_default());
    Some(out)
}

pub fn task_mark(line: &str, start: usize, comments: &Commented) -> Option<std::ops::Range<usize>> {
    let (at, _) = line
        .match_indices('[')
        .find(|(at, _)| !comments.holds(start + at))?;
    let mark = line.get(at..at + 3)?;
    matches!(mark, "[ ]" | "[x]" | "[X]").then(|| start + at + 1..start + at + 2)
}

pub fn ticked(line: &str, done: bool) -> String {
    let mut out = line.to_owned();
    if let Some(mark) = task_mark(line, 0, &Commented::of(line)) {
        out.replace_range(mark, if done { "x" } else { " " });
    }
    out
}

use crate::design::outcome::{self, Fault, Sentence, Severity};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderFault {
    Missing(PathBuf),
    CannotRead(String),
    NotSaved(String),
    NoteNotSaved,
    FilesCame,
    FilesChanged,
    FilesGone,
}

impl From<String> for FolderFault {
    fn from(error: String) -> Self {
        Self::CannotRead(error)
    }
}

impl From<FolderFault> for String {
    fn from(fault: FolderFault) -> Self {
        outcome::fault_words(&fault).as_str().to_owned()
    }
}

impl Fault for FolderFault {
    fn severity(&self) -> Severity {
        match self {
            Self::CannotRead(_) => Severity::CannotRead,
            Self::NotSaved(_) | Self::NoteNotSaved => Severity::NotSaved,
            _ => Severity::NeedsFixing,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Missing(folder) => crate::sentence!(
                "Splat cannot find the session folder {}. It may have been moved or renamed.",
                folder.display()
            ),
            Self::CannotRead(words) | Self::NotSaved(words) => notice_sentence(words),
            Self::NoteNotSaved => crate::sentence!(
                "Not changed. Your file could not be saved. Choose what to do with it first."
            ),
            Self::FilesCame => crate::sentence!(
                "Not changed. The current folder now keeps session files. Choose to move them or not."
            ),
            Self::FilesChanged => crate::sentence!(
                "Not changed. The files in the current folder changed. Check the new counts, then choose again."
            ),
            Self::FilesGone => crate::sentence!(
                "Not changed. The current folder has no files now. Use Save session folder."
            ),
        }
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "an error of the system or of a file keeps its own words"
)]
pub fn notice_sentence(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Something went wrong."))
}

pub fn each_linked_name(text: &str) -> Vec<String> {
    each_link(text).into_iter().map(|(name, _)| name).collect()
}

pub fn each_link(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    splat::content::uses::link_spans(text, "[[")
        .filter_map(|(range, inner)| {
            let name = inner.split('|').next().unwrap_or(inner).trim();
            (!name.is_empty() && !name.starts_with("Timeline#")).then(|| (name.to_owned(), range))
        })
        .collect()
}

pub fn linked_names(text: &str) -> Vec<String> {
    let mut names = each_linked_name(text);
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|name| seen.insert(splat_content::content::links::fold(name)));
    names
}
