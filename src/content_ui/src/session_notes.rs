//! The campaign's session folder, its notes and their links.
use crate::content_workspace::{CampaignDocument, CampaignReadError};
use crate::note_draft::headings::headings;
use crate::note_editor::comments::Commented;
use crate::persistence::Campaign;
use serde_yaml_ng::Value;
pub use splat::content::uses::plain_links;
use splat::content::{
    Entry,
    links::{Inside, title_line},
};
use splat_campaign::campaign::StorageFolder;
pub use splat_campaign::campaign::{CampaignFiles, CampaignFolders};
use splat_content::file_fault::FileFault;
pub use splat_content::{properties_yaml, split_note};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const WHAT_HAPPENED: &str = "What happened";
pub const FOLDER_FIELD: &str = "splat_session_folder";
pub const DEFAULT_FOLDER: &str = "Sessions";
pub const TEMPLATES: &str = "Templates";
pub const RECORDINGS: &str = "Recordings";

pub fn parts_of(text: &str) -> Vec<(String, String)> {
    let is_time =
        |time: &str| time.len() == 8 && time.as_bytes()[2] == b':' && time.as_bytes()[5] == b':';
    let found = headings(text);
    let starts: Vec<(usize, &str)> = found
        .iter()
        .filter(|heading| heading.level == 2)
        .map(|heading| (heading.lines.start, &text[heading.text.clone()]))
        .filter(|(_, time)| is_time(time))
        .collect();
    if starts.is_empty() {
        return vec![(String::new(), text.to_owned())];
    }
    starts
        .iter()
        .enumerate()
        .map(|(at, (start, time))| {
            let from = if at == 0 { 0 } else { *start };
            let to = starts.get(at + 1).map_or(text.len(), |next| next.0);
            ((*time).to_owned(), text[from..to].to_owned())
        })
        .collect()
}

pub fn body_of(text: &str) -> &str {
    split_note(text).map_or(text, |(_, body)| body)
}

pub fn folder_setting(campaign: &Campaign) -> Result<String, String> {
    let document = CampaignDocument::load(campaign)?;
    FolderSetting::read(&document)?.name().map(str::to_owned)
}

/// The exact field behind a folder edit, including an omitted or mistyped value.
#[derive(Clone, PartialEq)]
pub struct FolderSetting(Option<Value>);

impl FolderSetting {
    pub fn read(document: &CampaignDocument) -> Result<Self, String> {
        let entry = Entry::parse(&document.path, &document.text)?;
        Ok(Self(entry.fields.get(FOLDER_FIELD).cloned()))
    }

    pub fn selected(name: &str) -> Self {
        Self(Some(name.trim().into()))
    }

    pub fn name(&self) -> Result<&str, String> {
        self.0
            .as_ref()
            .map_or(Some(DEFAULT_FOLDER), Value::as_str)
            .ok_or_else(|| "The session folder must be text.".to_owned())
    }

    pub fn choice(&self, campaign: &Campaign) -> Result<FolderChoice, String> {
        match &self.0 {
            Some(_) => resolve(campaign, self.name()?).map(FolderChoice::Selected),
            None => Ok(FolderChoice::Default),
        }
    }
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

pub fn folder_of(document: &CampaignDocument) -> Result<PathBuf, FolderFault> {
    FolderChoice::of(document)?.0.current(&document.campaign)
}

/// Keep the choice when a drive is offline. A later scan only needs to check that path.
#[derive(Clone, Default)]
pub enum FolderChoice {
    #[default]
    Default,
    Selected(PathBuf),
    Unreadable(String),
}

impl FolderChoice {
    /// The saved words still belong in the field while the selected folder is offline.
    pub fn of(document: &CampaignDocument) -> Result<(Self, String), String> {
        let saved = FolderSetting::read(document)?;
        Ok((saved.choice(&document.campaign)?, saved.name()?.to_owned()))
    }

    pub(crate) fn for_templates(
        document: &Result<CampaignDocument, CampaignReadError>,
        before: Option<&Self>,
    ) -> Self {
        match document {
            // A missing settings file cannot cancel a folder that the DM chose.
            Err(CampaignReadError::Absent) if matches!(before, None | Some(Self::Default)) => {
                Self::Default
            }
            Ok(doc) => Self::of(doc)
                .map(|(choice, _)| choice)
                .unwrap_or_else(|why| Self::Unreadable(format!("{}: {why}", doc.path))),
            Err(why) => Self::Unreadable(why.message().to_owned()),
        }
    }

    pub fn current(&self, campaign: &Campaign) -> Result<PathBuf, FolderFault> {
        match self {
            Self::Default => resolve(campaign, DEFAULT_FOLDER).map_err(Into::into),
            Self::Selected(path) if path.is_dir() => Ok(path.clone()),
            Self::Selected(path) => Err(FolderFault::Missing(path.clone())),
            Self::Unreadable(why) => Err(FolderFault::CannotRead(why.clone())),
        }
    }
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

/// Dates do not appear beside every name, so they cannot distinguish the files.
pub fn repeated_labels(notes: &[Note]) -> HashSet<Uuid> {
    let mut first = HashMap::with_capacity(notes.len());
    let mut shared = HashSet::new();
    for note in notes {
        if let Some(other) = first.insert(note.label(), note.id) {
            shared.extend([other, note.id]);
        }
    }
    shared
}

pub fn relative_note_path(path: &Path, root: Option<&Path>) -> String {
    let short = root.and_then(|root| path.strip_prefix(root).ok());
    short.unwrap_or(path).display().to_string()
}

impl Note {
    pub fn label_in(&self, folder: Option<&Path>, shared: bool) -> String {
        let label = self.label();
        if shared {
            format!("{label} ({})", relative_note_path(&self.path, folder))
        } else {
            label
        }
    }

    pub fn label(&self) -> String {
        match self.title.trim() {
            "" => format!("Session {}", self.number),
            title => format!("Session {}: {title}", self.number),
        }
    }

    pub fn is_title_line(&self, line: &str) -> bool {
        (!self.title.trim().is_empty() && title_line(line, &self.title))
            || title_line(line, &self.label())
    }

    pub fn link(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
}

/// The absence of a property matters when a note becomes a session. Only a
/// missing property may take its value from the file name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionFields {
    id: Option<String>,
    pub number: Option<u32>,
    pub title: Option<String>,
    pub date: Option<String>,
}

impl SessionFields {
    pub fn read(text: &str) -> Self {
        let Some(value) =
            properties_yaml(text).and_then(|yaml| serde_yaml_ng::from_str::<Value>(yaml).ok())
        else {
            return Self::default();
        };
        let text_of = |name: &str| {
            value.get(name).map(|value| match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => String::new(),
            })
        };
        Self {
            id: value
                .get("session_id")
                .map(|id| id.as_str().unwrap_or_default().to_owned()),
            number: value
                .get("session_number")
                .map(|n| n.as_u64().and_then(|n| n.try_into().ok()).unwrap_or(0)),
            title: text_of("session_title"),
            date: text_of("session_date"),
        }
    }

    pub fn note(&self, path: &Path) -> Option<Note> {
        Some(Note {
            id: Uuid::parse_str(self.id.as_deref()?).ok()?,
            number: self.number.unwrap_or(0),
            title: self.title.clone().unwrap_or_default(),
            date: self.date.clone().unwrap_or_default(),
            path: path.to_owned(),
            also: Vec::new(),
        })
    }

    pub fn claims_session(&self, text: &str) -> bool {
        self.id.is_some() || text.lines().any(|line| line.starts_with("session_id:"))
    }
}

pub fn parse_note(path: &Path, text: &str) -> Option<Note> {
    SessionFields::read(text).note(path)
}

pub fn unreadable_note(path: &Path, text: &str) -> bool {
    let fields = SessionFields::read(text);
    fields.claims_session(text) && fields.note(path).is_none()
}

pub fn list_notes(folder: &Path) -> Vec<Note> {
    notes_in(folder, None)
}

pub fn notes_in(folder: &Path, campaign: Option<CampaignFiles>) -> Vec<Note> {
    let mut notes = Vec::new();
    each_note_path(folder, &mut CampaignFolders::new(campaign), &mut |found| {
        let note = |path: PathBuf| parse_note(&path, &fs::read_to_string(&path).ok()?);
        notes.extend(found.ok().and_then(note));
    });
    order_notes(folder, notes, &known_notes(folder))
}

/// The file of a session folder that claims the id, also when Splat cannot read its other fields.
pub fn holder(folder: &Path, campaign: CampaignFiles, id: Uuid) -> Result<Option<PathBuf>, String> {
    let (mut holder, mut fault) = (None, None);
    let mut folders = CampaignFolders::new(Some(campaign));
    let refused = each_note_path(folder, &mut folders, &mut |found| {
        let read = found.and_then(|path| match fs::read_to_string(&path) {
            Ok(text) => Ok((path, text)),
            Err(why) => Err((path, why)),
        });
        match read {
            Ok((path, text)) if splat::content::claimed_id(&text) == Some(id) => {
                holder = Some(path)
            }
            Ok(_) => {}
            Err((path, why)) => fault = Some(FileFault::read(&path, &why).message()),
        }
    });
    match (holder, refused.or(fault)) {
        (None, Some(why)) => Err(why),
        (holder, _) => Ok(holder),
    }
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

/// Hidden files, templates and recordings are outside the session note scan.
pub fn note_entry(name: &std::ffi::OsStr) -> bool {
    !name.to_string_lossy().starts_with('.') && name != TEMPLATES && name != RECORDINGS
}

/// Gives each note file of a session folder, and each folder in it that cannot be read.
/// Return a refusal for the requested folder itself. A separate campaign below it is skipped.
pub fn each_note_path(
    folder: &Path,
    folders: &mut CampaignFolders,
    found: &mut dyn FnMut(Result<PathBuf, (PathBuf, std::io::Error)>),
) -> Option<String> {
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(error) => {
            found(Err((folder.to_owned(), error)));
            return None;
        }
    };
    // Preserve directory errors, then check once before reading or grouping notes.
    if let Err(why) = folders.check_folder(folder) {
        return Some(why);
    }
    for file in files.flatten() {
        let path = file.path();
        if !note_entry(&file.file_name()) {
            continue;
        }
        let kind = file.file_type();
        if kind.as_ref().is_ok_and(|kind| kind.is_dir()) {
            each_note_path(&path, folders, found);
        } else if kind.is_ok_and(|kind| kind.is_file()) && splat::content::is_note_file(&path) {
            found(Ok(path));
        }
    }
    None
}

pub const NOTE_PATHS: &str = splat_campaign::file_batch::owned::NOTE_PATHS;

pub fn known_notes(folder: &Path) -> BTreeMap<Uuid, PathBuf> {
    fs::read(folder.join(NOTE_PATHS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub const FORBIDDEN_IN_FILE: &str = r##"/\:*?"<>|#^[]"##;

pub fn file_safe(text: &str) -> String {
    text.chars()
        .filter(|&c| !FORBIDDEN_IN_FILE.contains(c))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Replace line `at`, only while it still holds `line`.
pub fn change_line(body: &str, at: usize, line: &str, new: &str) -> Option<String> {
    let mut lines = body.split_inclusive('\n');
    let start: usize = lines.by_ref().take(at).map(str::len).sum();
    let old = lines.next()?;
    if old.trim_end_matches(['\n', '\r']) != line {
        return None;
    }
    let mut out = body.to_owned();
    out.replace_range(start..start + line.len(), new);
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderFault {
    Missing(PathBuf),
    CannotRead(String),
    NotSaved(String),
}

impl From<String> for FolderFault {
    fn from(error: String) -> Self {
        Self::CannotRead(error)
    }
}

impl From<FolderFault> for String {
    fn from(fault: FolderFault) -> Self {
        match fault {
            FolderFault::Missing(folder) => format!(
                "Splat cannot find the session folder {}. It may have been moved or renamed.",
                folder.display()
            ),
            FolderFault::CannotRead(words) | FolderFault::NotSaved(words) => words,
        }
    }
}

pub fn each_linked_name(text: &str) -> Vec<String> {
    each_link(text).into_iter().map(|(name, _)| name).collect()
}

pub fn each_link(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    splat::content::uses::link_spans(text, "[[")
        .filter_map(|(range, inner)| {
            let name = Inside::of(inner).target.trim();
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
