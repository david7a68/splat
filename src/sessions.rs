//! Session notes and templates, as plain Markdown in the campaign's own folder, so that
//! Obsidian can read and edit them too. A note's frontmatter avoids the `splat_` prefix on
//! purpose: the catalogue treats any such note as a Library entry.
// An act's Undo (`ActUndo`, `NoteUndo`) is `#[must_use]`: no act may drop it with `let _ =`.
#![deny(clippy::let_underscore_must_use)]
use splat_content_ui::file_act::Refusal;
pub use splat_content_ui::file_act::WriteUndo;
/// Where a draft stands against its file, shared with a world entry's text.
pub use splat_content_ui::note_draft::DraftState;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use splat_content_ui::note_draft::FAILING_WRITES;
/// A note's words and their three writes, shared with a world entry's text.
pub use splat_content_ui::note_draft::body as note_body;
use splat_content_ui::note_draft::{
    ActWrite, FileDraft, NoteFile, ReadError, Refused, ReloadUndo, Save, UndoRefused, not_saved,
    replace_owned_io,
};
#[path = "sessions/folder_read.rs"]
pub mod folder_read;
#[path = "sessions/page.rs"]
pub mod page;

/// Each session editor keeps its own caret in the shared draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteView {
    Page,
    Left,
    Panel,
}

use crate::{
    content_workspace::{CampaignDocument, patch_fields},
    persistence::Campaign,
};
use serde_yaml_ng::Value;
use splat::content::{Entry, links};
use splat_content_ui::note_editor::{FreshLine, normalise_line_endings};
// A note's headings are read next to its words (`note_draft::headings`), which keep them per
// revision (`NoteBody::headings`).
pub use splat_content_ui::note_draft::headings::{
    Heading, HeadingKey, Headings, Kind, Section, SharedHeadings, headings,
};
use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// `open_folder_typed` with the fault's words, for the fixtures. The page keeps the fault typed.
#[cfg(any(test, feature = "test-support"))]
pub fn open_folder(campaign: &Campaign) -> Result<PathBuf, String> {
    open_folder_typed(campaign).map_err(String::from)
}

/// `open_folder` with its fault typed: the page shows it in its footer and on its page.
pub(crate) fn open_folder_typed(campaign: &Campaign) -> Result<PathBuf, page::FolderFault> {
    let document = CampaignDocument::load(campaign)?;
    let entry = Entry::parse(&document.path, &document.text)?;
    if !entry.fields.contains_key(FOLDER_FIELD) {
        write_folder(campaign, &folder_setting(campaign)?).map_err(page::FolderFault::NotSaved)
    } else {
        folder_typed(campaign)
    }
}

pub fn save_folder(campaign: &Campaign, name: &str) -> Result<PathBuf, String> {
    write_folder(campaign, name)
}
fn write_folder(campaign: &Campaign, name: &str) -> Result<PathBuf, String> {
    let path = resolve(campaign, name)?;
    fs::create_dir_all(&path).map_err(|error| not_created(&error))?;
    let document = CampaignDocument::load(campaign)?;
    let mut map = serde_yaml_ng::Mapping::new();
    map.insert("directory".into(), Value::String(name.trim().to_owned()));
    let text = splat::content::formats::patch_model(
        &document.text,
        &[(FOLDER_FIELD, Some(Value::Mapping(map)))],
    )?;
    #[allow(
        clippy::disallowed_methods,
        reason = "set the session folder in the campaign manifest"
    )]
    splat_content_ui::file_act::save_entry(
        &campaign.path,
        &document.path,
        document.baseline.as_deref(),
        &text,
    )?;
    Ok(path)
}

use splat_campaign::file_batch;
use splat_campaign::note::first_number;
pub use splat_content_ui::session_notes::*;

/// A choice from the session list. Even a new folder containing the old one is a new scope.
#[derive(Clone, Debug)]
pub struct SessionCopy {
    campaign: Option<Uuid>,
    folder: PathBuf,
    path: PathBuf,
    expected: Uuid,
}

#[allow(
    clippy::disallowed_methods,
    reason = "assign a fresh identity to this session copy"
)]
fn new_identity(
    folder: &Path,
    campaign: Option<Uuid>,
    copy: &SessionCopy,
) -> Result<(Uuid, WriteUndo), String> {
    let path = &copy.path;
    let name = path.strip_prefix(&copy.folder).unwrap_or(path).display();
    // A banner can outlive the folder it came from. A subfolder can also become a link.
    if folder != copy.folder || campaign != copy.campaign {
        return Err(format!(
            "The campaign or session folder changed. Splat left {name} alone."
        ));
    }
    let unread = |error| format!("{name}: {}", not_read(&error));
    let resolve = |path: &Path| path.canonicalize().map_err(unread);
    if folder.as_os_str().is_empty()
        || !path.starts_with(folder)
        || !resolve(path)?.starts_with(resolve(folder)?)
    {
        return Err(format!(
            "{name} is outside the current session folder. Nothing was changed."
        ));
    }
    let before = fs::read_to_string(path).map_err(unread)?;
    if note_identity(path, &before) != Some(copy.expected) {
        return Err(format!(
            "{name} no longer belongs to that session. Nothing was changed."
        ));
    }
    let id = crate::hermetic::new_uuid();
    let after = patch_fields(&before, &[("session_id", Some(id.to_string().into()))])?;
    splat_content_ui::file_act::replace_session(path, &before, &after).map(|undo| (id, undo))
}

pub(crate) fn remember_notes(folder: &Path, notes: &[Note]) -> Result<(), String> {
    let index = file_batch::owned::Owned::NotePaths { sessions: folder };
    let path = index.path();
    let mut known = known_notes(folder);
    for note in notes {
        known.insert(
            note.id,
            note.path
                .strip_prefix(folder)
                .map_err(|e| e.to_string())?
                .into(),
        );
    }
    let text = serde_json::to_string_pretty(&known).map_err(|e| e.to_string())?;
    // A scan that found nothing new writes nothing: an idle campaign's files keep their times.
    if fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    replace_owned_io(index, &text).map_err(|error| not_saved(&error))
}

fn free_path(folder: &Path, stem: &str, extension: &str) -> PathBuf {
    let first = folder.join(format!("{stem}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}).{extension}")))
        .find(|path| !path.exists())
        .expect("a free name")
}

/// What a new note needs, before its template is filled.
pub struct NewNote<'a> {
    pub number: u32,
    pub title: &'a str,
    pub date: &'a str,
    pub campaign: &'a str,
    pub template: &'a str,
}

/// Fill a template's placeholders (`note_template::fill`, with a session's `{{number}}` and
/// `{{campaign}}`). An unknown one stays, in case it belongs to Obsidian.
pub fn fill_template(new: &NewNote<'_>) -> String {
    use splat_content_ui::note_template::{Date, SESSION_TITLE, Values, fill};
    let own = [
        ("number", new.number.to_string()),
        ("campaign", new.campaign.to_owned()),
    ];
    let stamp = crate::hermetic::local_stamp();
    let mut template = new.template.to_owned();
    if new.title.trim().is_empty()
        && let Some(first) = headings(&template).as_slice().first()
    {
        let line = &template[first.lines.clone()];
        if line.trim_end() == SESSION_TITLE {
            let start = first.lines.start + "# Session {{number}}".len();
            template.replace_range(start..first.lines.start + line.trim_end().len(), "");
        }
    }
    fill(
        &template,
        &Values {
            date_words: new.date,
            date: Date::parse(new.date),
            own: &own,
            ..Values::now(new.title, &stamp)
        },
    )
}

/// The heading a template makes for a session.
fn session_heading(number: u32, title: &str) -> String {
    match title.trim() {
        "" => format!("# Session {number}"),
        title => format!("# Session {number}: {title}"),
    }
}

pub fn note_path(folder: &Path, number: u32, title: &str) -> PathBuf {
    let mut stem = format!("Session {number}");
    let title = file_safe(title);
    if !title.is_empty() {
        stem.push_str(" - ");
        stem.push_str(&title);
    }
    free_path(folder, &stem, "md")
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Scans of a session folder by `storage_files`, counted inside the scan.
    static STORAGE_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A scan before a storage move that the system refused, in plain words from the error's kind
/// (round 30 B7e): the file or folder by its name, and the recovery. Never the system's words.
fn scan_fault(path: &Path, error: &std::io::Error) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!(
        "Not moved. {}",
        crate::world::file_fault::FileFault::read(&*name, error).message()
    )
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's refused scan: reading the session folder fails with this system error code.
    pub(crate) static FAILING_SCAN: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// Files owned by session storage. Other campaign notes stay where they are.
pub fn storage_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    #[cfg(any(test, feature = "test-support"))]
    STORAGE_SCANS.with(|scans| scans.set(scans.get() + 1));
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_SCAN.with(std::cell::Cell::get) {
        return Err(scan_fault(folder, &std::io::Error::from_raw_os_error(code)));
    }
    fn files(root: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        if !root.exists() {
            return Ok(());
        }
        for item in fs::read_dir(root).map_err(|error| scan_fault(root, &error))? {
            let item = item.map_err(|error| scan_fault(root, &error))?;
            let path = item.path();
            if item
                .file_type()
                .map_err(|error| scan_fault(&path, &error))?
                .is_symlink()
            {
                return Err(format!(
                    "{} is a link to another file or folder. Move it by hand first.",
                    path.display()
                ));
            }
            if path.is_dir() {
                files(&path, out)?;
            } else {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out: Vec<_> = list_notes(folder)
        .into_iter()
        .flat_map(|note| std::iter::once(note.path).chain(note.also))
        .collect();
    if folder.join("Timeline.md").exists() {
        out.push(folder.join("Timeline.md"));
    }
    if folder.join(NOTE_PATHS).exists() {
        out.push(folder.join(NOTE_PATHS));
    }
    for file in fs::read_dir(folder).map_err(|error| scan_fault(folder, &error))? {
        let path = file.map_err(|error| scan_fault(folder, &error))?.path();
        if splat::content::is_note_file(&path) && !out.contains(&path) {
            let text = fs::read_to_string(&path).map_err(|error| scan_fault(&path, &error))?;
            if text.lines().any(|line| {
                line.starts_with("session_id:") || line.starts_with("timeline_version:")
            }) {
                out.push(path);
            }
        }
    }
    files(&folder.join(TEMPLATES), &mut out)?;
    files(&folder.join(RECORDINGS), &mut out)?;
    Ok(out)
}

/// Copy before changing the manifest; retain the old files if any step fails.
/// The files of a session folder's storage by kind: what a Move files and save would move, or
/// moved. Counted from one listing (`storage_files`), never from the page's own lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StorageCounts {
    pub files: usize,
    pub notes: usize,
    pub templates: usize,
    pub recordings: usize,
}

impl StorageCounts {
    pub fn of(folder: &Path, files: &[PathBuf]) -> Self {
        let templates = folder.join(TEMPLATES);
        let recordings = folder.join(RECORDINGS);
        let kept = [folder.join("Timeline.md"), folder.join(NOTE_PATHS)];
        let count = |holds: &dyn Fn(&PathBuf) -> bool| files.iter().filter(|p| holds(p)).count();
        Self {
            files: files.len(),
            notes: count(&|path| {
                path.parent() == Some(folder)
                    && splat::content::is_note_file(path)
                    && !kept.contains(path)
            }),
            templates: count(&|path| path.starts_with(&templates)),
            recordings: count(&|path| {
                path.starts_with(&recordings) && path.extension().is_some_and(|ext| ext == "wav")
            }),
        }
    }
}

/// Moves the session storage to the folder `name`, and says what it moved: the counts of the
/// files it listed and moved at this act.
pub(crate) fn move_storage(
    campaign: &Campaign,
    name: &str,
) -> Result<(PathBuf, StorageCounts), String> {
    let old = folder(campaign)?;
    let new = resolve(campaign, name)?;
    if old == new {
        return save_folder(campaign, name).map(|folder| (folder, StorageCounts::default()));
    }
    let files = storage_files(&old)?;
    let moved = StorageCounts::of(&old, &files);
    let pairs = files
        .iter()
        .map(|path| {
            let relative = path.strip_prefix(&old).map_err(|_| {
                format!(
                    "Not moved. {} is outside the session folder.",
                    path.display()
                )
            })?;
            Ok((path, new.join(relative)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if let Some((_, target)) = pairs.iter().find(|(_, target)| target.exists()) {
        return Err(format!(
            "Not moved. {} already exists. Choose another folder.",
            target.display()
        ));
    }
    let mut copied = Vec::new();
    let result = (|| {
        for (source, target) in &pairs {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    TransferFault::Refused {
                        source: (*source).clone(),
                        read: false,
                        error,
                    }
                    .words(false)
                })?;
            }
            transfer_file(source, target, false, || {}).map_err(|fault| fault.words(false))?;
            copied.push((*source, target));
        }
        save_folder(campaign, name)
    })();
    if let Err(error) = result {
        // The files that moved go back; one that cannot says where it stays, and the setting
        // keeps the old folder.
        let mut errors = vec![error];
        let mut stranded = false;
        for (source, target) in copied.into_iter().rev() {
            if let Err(fault) = transfer_file(target, source, false, || {}) {
                stranded = true;
                errors.push(fault.words(true));
            }
        }
        if stranded {
            let folder_name = |path: &Path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            errors.push(format!(
                "The session folder is still {}. Move the files named above back into it, or \
                 choose {} again.",
                folder_name(&old),
                folder_name(&new)
            ));
        }
        return Err(errors.join(" "));
    }
    Ok((new, moved))
}

/// Why a file did not move, and where it is now (round 30 B7e): the step that failed, both
/// paths, and the system's error, whose words never reach the DM. [`TransferFault::words`]
/// says where the file is and what the DM does next, in plain words from the error's kind
/// (through the World page's file faults, `world::file_fault`).
#[derive(Debug)]
pub(crate) enum TransferFault {
    /// Refused before anything moved: the file is still at `source`. `read` when reading it
    /// for a copy failed.
    Refused {
        source: PathBuf,
        read: bool,
        error: std::io::Error,
    },
    /// The copy is at `target` and the original could not be removed: it is in both folders.
    BothKept {
        source: PathBuf,
        target: PathBuf,
        error: std::io::Error,
    },
    /// The file moved to `target`, but writing its folder through to the disk failed.
    Moved {
        target: PathBuf,
        error: std::io::Error,
    },
    /// The original changed while it was copied: both files were kept.
    Changed { source: PathBuf, target: PathBuf },
    /// The original is gone (moved or deleted outside Splat after the scan): it is no longer in
    /// its folder, and its place is not known. `copy` is a copy this transfer wrote first.
    Gone {
        source: PathBuf,
        copy: Option<PathBuf>,
    },
}

impl TransferFault {
    /// What happened and where the file is now. `back` for the return of a file that a
    /// refused storage move had already moved.
    pub fn words(&self, back: bool) -> String {
        use crate::world::file_fault::FileFault;
        let name = |path: &Path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let folder = |path: &Path| path.parent().map_or_else(String::new, &name);
        let fault = |read: bool, error: &std::io::Error| {
            let fault = if read {
                FileFault::read("", error)
            } else {
                FileFault::write("", error)
            };
            format!("{}. {}", fault.cause(), fault.recovery())
        };
        let moved = if back { "moved back" } else { "moved" };
        match self {
            Self::Refused {
                source,
                read,
                error,
            } => format!(
                "{} was not {moved}. It is still in {}. {}",
                name(source),
                folder(source),
                fault(*read, error)
            ),
            Self::BothKept {
                source,
                target,
                error,
            } => format!(
                "{} was copied to {} but not removed from {}, so it is in both. {} Then delete \
                 the copy you do not need.",
                name(source),
                folder(target),
                folder(source),
                fault(false, error)
            ),
            Self::Moved { target, error } => format!(
                "{} is now in {}, but Splat could not finish writing that folder. {}",
                name(target),
                folder(target),
                fault(false, error)
            ),
            Self::Changed { source, target } => format!(
                "{} changed during the move. Both files were kept, in {} and {}.",
                source.display(),
                folder(source),
                folder(target)
            ),
            // Only what is known to exist: the original is not where it was, and the copy this
            // transfer wrote, if any.
            Self::Gone { source, copy } => {
                let mut words = format!(
                    "{} was not {moved}: it is no longer in {}. It was moved or deleted outside \
                     Splat.",
                    name(source),
                    folder(source)
                );
                if let Some(copy) = copy {
                    words.push_str(&format!(" A copy is in {}.", folder(copy)));
                }
                words
            }
        }
    }
}

/// Where a test's failing transfer fails.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum FailAt {
    /// Before anything moves.
    Start,
    /// After the file moved, at the folder's sync.
    Sync,
    /// After the copy is written, at the removal of the original.
    Remove,
}

#[cfg(test)]
thread_local! {
    /// A test's failing transfers: the first `n` succeed, then each fails at this step with
    /// this system error code.
    pub(crate) static FAILING_TRANSFERS: std::cell::Cell<Option<(u32, i32, FailAt)>> =
        const { std::cell::Cell::new(None) };
}

/// The test's failure for this transfer at `at`, if it is set there.
#[cfg(test)]
fn failing_transfer(at: &str) -> Option<std::io::Error> {
    let (left, code, step) = FAILING_TRANSFERS.with(std::cell::Cell::get)?;
    let here = matches!(
        (step, at),
        (FailAt::Start, "start") | (FailAt::Sync, "sync") | (FailAt::Remove, "remove")
    );
    if !here {
        return None;
    }
    if left == 0 {
        Some(std::io::Error::from_raw_os_error(code))
    } else {
        FAILING_TRANSFERS.with(|failing| failing.set(Some((left - 1, code, step))));
        None
    }
}

fn transfer_file(
    source: &Path,
    target: &Path,
    force_copy: bool,
    before_delete: impl FnOnce(),
) -> Result<(), TransferFault> {
    let refused = |read: bool| {
        let source = source.to_owned();
        move |error| TransferFault::Refused {
            source,
            read,
            error,
        }
    };
    // A step on the original itself: one that finds it gone does not say where it is.
    let refused_source = |read: bool| {
        let source = source.to_owned();
        move |error: std::io::Error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                TransferFault::Gone { source, copy: None }
            } else {
                TransferFault::Refused {
                    source,
                    read,
                    error,
                }
            }
        }
    };
    let gone_after_copy = || TransferFault::Gone {
        source: source.to_owned(),
        copy: Some(target.to_owned()),
    };
    let moved = || {
        let target = target.to_owned();
        move |error| TransferFault::Moved { target, error }
    };
    #[cfg(test)]
    if let Some(error) = failing_transfer("start") {
        return Err(refused_source(false)(error));
    }
    let gone = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let source_folder = source.parent().ok_or_else(gone).map_err(refused(false))?;
    let target_folder = target.parent().ok_or_else(gone).map_err(refused(false))?;
    let sync = |folder: &Path| {
        #[cfg(test)]
        if let Some(error) = failing_transfer("sync") {
            return Err(error);
        }
        sync_folder_io(folder)
    };
    #[cfg(target_os = "linux")]
    if !force_copy {
        // RENAME_NOREPLACE protects an arriving sync file.
        match file_batch::move_new(source, target) {
            Ok(()) => {
                sync(source_folder).map_err(moved())?;
                sync(target_folder).map_err(moved())?;
                return Ok(());
            }
            Err(error) if error.raw_os_error() != Some(libc::EXDEV) => {
                return Err(refused_source(false)(error));
            }
            Err(_) => {}
        }
    }
    let bytes = fs::read(source).map_err(refused_source(true))?;
    // A new file: it never replaces one at `target`.
    file_batch::create(target, &bytes).map_err(refused(false))?;
    let both = |error| TransferFault::BothKept {
        source: source.to_owned(),
        target: target.to_owned(),
        error,
    };
    sync(target_folder).map_err(both)?;
    before_delete();
    // The one conditional write: the source goes only while it holds the bytes copied
    // (`file_batch`), checked on the very file it removes.
    use splat_campaign::file_batch::{OwnFile, Refusal, Written, remove_read};
    let removed = {
        #[cfg(test)]
        if let Some(error) = failing_transfer("remove") {
            Written::Refused(Refusal::Io(file_batch::Failed::new(
                file_batch::Act::Delete,
            )(error)))
        } else {
            remove_read(source, &bytes).forget_own(OwnFile::Moved)
        }
        #[cfg(not(test))]
        remove_read(source, &bytes).forget_own(OwnFile::Moved)
    };
    match removed {
        Written::Done(()) => {}
        // The source is gone; the folder syncs below report their own fault.
        Written::Unsynced((), error) => return Err(moved()(error)),
        Written::Refused(Refusal::Changed | Refusal::Exists | Refusal::Unreadable(_))
            if !source.exists() =>
        {
            return Err(gone_after_copy());
        }
        Written::Refused(Refusal::Changed | Refusal::Exists | Refusal::Unreadable(_)) => {
            return Err(TransferFault::Changed {
                source: source.to_owned(),
                target: target.to_owned(),
            });
        }
        Written::Refused(Refusal::Io(failed))
            if failed.error.kind() == std::io::ErrorKind::NotFound =>
        {
            return Err(gone_after_copy());
        }
        Written::Refused(Refusal::Io(failed)) => return Err(both(failed.error)),
        Written::NotRestored { kept, error } => {
            return Err(both(std::io::Error::other(
                splat_campaign::file_batch::not_restored_words(source, &kept, &error),
            )));
        }
    }
    sync(source_folder).map_err(moved())?;
    sync(target_folder).map_err(moved())
}

fn require_folder(folder: &Path) -> Result<(), String> {
    if folder.is_dir() {
        Ok(())
    } else {
        Err(format!(
            "Session folder is gone: {}. Edit the session folder before saving.",
            folder.display()
        ))
    }
}

pub fn create_note(folder: &Path, new: &NewNote<'_>) -> Result<Note, String> {
    require_folder(folder)?;
    let id = crate::hermetic::new_uuid();
    let path = note_path(folder, new.number, new.title);
    let mut front = serde_yaml_ng::Mapping::new();
    front.insert("session_id".into(), id.to_string().into());
    front.insert("session_number".into(), u64::from(new.number).into());
    if !new.title.trim().is_empty() {
        front.insert("session_title".into(), new.title.trim().to_owned().into());
    }
    front.insert("session_date".into(), new.date.to_owned().into());
    // A template's own properties stay; the session's are set in them.
    let text = splat_content_ui::note_template::note_from(&fill_template(new), &front, "")?;
    write_new_io(&path, &text).map_err(|error| not_created(&error))?;
    let note = parse_note(&path, &text).ok_or("The new note could not be read back.")?;
    remember_notes(folder, std::slice::from_ref(&note))?;
    Ok(note)
}

/// A new file, never replacing one, with the system error kept, so the caller can say what
/// happened in plain words (`not_created`).
fn write_new_io(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Invalid location."))?;
    file_batch::create(path, text.as_bytes())?;
    sync_folder_io(parent)
}

/// Change a note's title or date, and leave any other property the DM added.
pub fn update_details(
    note: &Note,
    title: &str,
    date: &str,
    number: u32,
    campaign: &str,
) -> Result<Note, String> {
    let text = fs::read_to_string(&note.path).map_err(|error| not_read(&error))?;
    // A body edit can stay. A replacement session or changed details must be seen before
    // they can be edited. The guarded write below also checks for changes after this read.
    if !parse_note(&note.path, &text).is_some_and(|current| {
        current.id == note.id
            && current.number == note.number
            && current.title == note.title
            && current.date == note.date
    }) {
        return Err(NOTE_CHANGED.to_owned());
    }
    let mut patched = patch_fields(
        &text,
        &[
            (
                "session_title",
                (!title.trim().is_empty()).then(|| Value::String(title.trim().to_owned())),
            ),
            ("session_date", Some(Value::String(date.trim().to_owned()))),
            (
                "session_number",
                Some(Value::Number(u64::from(number).into())),
            ),
        ],
    )?;
    // Change only the same template lines that the reader omits. Replace the
    // later range first so the heading can grow or shrink in the same edit.
    if let Some((front, body)) = split_note(&patched)
        && let Some(header) = template_header(body, note, campaign)
    {
        let offset = front.len();
        if let Some(at) = header.date {
            patched.replace_range(offset + at..offset + at + note.date.len(), date.trim());
        }
        let heading = session_heading(number, title);
        patched.replace_range(
            offset + header.heading.start..offset + header.heading.end,
            &heading,
        );
    }
    write_note_over(&note.path, &text, &patched)
        .map_err(|refusal| refusal.unwrap_or_else(|| NOTE_CHANGED.to_owned()))?;
    parse_note(&note.path, &patched).ok_or_else(|| "The note could not be read back.".to_owned())
}

/// The session id a note's text holds, read the way the folder scan reads it.
pub fn note_identity(path: &Path, text: &str) -> Option<Uuid> {
    parse_note(path, text).map(|note| note.id)
}

/// A session note's file written whole while it still holds `expected`, through the one guarded
/// writer (`file_act::write_guarded`). `Err(None)`: the file holds other bytes, and nothing was
/// written; `Err(Some(words))`: the write failed, in plain words.
#[allow(
    clippy::disallowed_methods,
    reason = "save a session note against its baseline"
)]
fn write_note_over(path: &Path, expected: &str, text: &str) -> Result<(), Option<String>> {
    use splat_content_ui::file_act::write_guarded;
    write_guarded(None, path, Some(expected), text)
        .map(|_| ())
        .map_err(Refusal::save_words)
}

/// What a write says when the note changed on disk since Splat read it.
const NOTE_CHANGED: &str = "The note changed on disk. Nothing was written.";

use splat_campaign::file_batch::sync_folder as sync_folder_io;

/// A new session note that could not be written (Create session), in the same plain words.
fn not_created(error: &std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::write("", error);
    file_batch::not_created_because(&fault)
}

/// A note that could not be read before a change to it (Save details), in the same plain words.
fn not_read(error: &std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::read("", error);
    file_batch::not_saved_because(&fault)
}

#[derive(Debug, PartialEq)]
pub struct Template {
    pub name: String,
    /// None for a built-in template, which is read-only until customized.
    pub path: Option<PathBuf>,
    pub body: Result<TemplateText, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemplateText {
    pub source: String,
    pub preview: String,
}

impl TemplateText {
    /// Read headings once, when the folder changes. The form and the new
    /// note use the same rule for choosing an empty section.
    fn new(source: String) -> Self {
        let body = body_of(&source);
        let found = headings(body);
        let start = after_title(&found, |text| text.contains("{{title}}"));
        let prompt = first_prompt(&found, start);
        let mut sections = found.iter().filter(|h| h.lines.start >= start);
        let mut names = sections
            .by_ref()
            .take(3)
            .map(|h| h.words.as_str())
            .collect::<Vec<_>>();
        if sections.next().is_some() {
            names.push("…");
        }
        let mut preview = if names.len() == 1 && prompt.is_some() {
            String::new()
        } else {
            names.join(" · ")
        };
        if !preview.is_empty() {
            preview.push('\n');
        }
        if let Some(heading) = prompt.and_then(|range| found.starting_at(range.start)) {
            preview.push_str(&format!(
                "Start under “{}”",
                found.as_slice()[heading].words
            ));
        } else if body[start..].trim().is_empty() {
            preview.push_str("Start at the end of the note");
        } else {
            preview.push_str("Start at the first line of text");
        }
        Self { source, preview }
    }
}

/// A copy of a template copies its words: counted in tests (layout PR 9b-C), so a frame that
/// copies one shows in `pane::text_work`.
impl Clone for Template {
    fn clone(&self) -> Self {
        crate::design::text_draft::count_copied(
            self.body.as_ref().map_or(0, |text| text.source.len()),
        );
        Self {
            name: self.name.clone(),
            path: self.path.clone(),
            body: self.body.clone(),
        }
    }
}

/// The headings whose lines Carry over takes to the next session as its open threads, in the
/// order it looks for them. Each built-in template holds one of them, so what the DM writes there
/// carries (a test checks every template). `Secrets and clues` is not one: Carry over puts what
/// it carries under the next note's threads heading, where the players' open threads are, and
/// the DM chooses again in each prep which secrets stay.
pub const THREAD_HEADINGS: [&str; 2] = ["Open threads", "Next time"];

pub const BUILT_IN_TEMPLATES: [(&str, &str); 2] = [
    (
        "Standard session",
        "# Session {{number}}: {{title}}\n\n{{date}}, {{campaign}}\n\n## Recap of last time\n\n## Plan for tonight\n\n## Secrets and clues\n\n## What happened\n\n## People and places\n\n## Loot and rewards\n\n## Open threads\n\n",
    ),
    (
        "Short notes",
        "# Session {{number}}: {{title}}\n\n{{date}}\n\n## What happened\n\n## Next time\n\n",
    ),
];

/// World uses the file named after each built-in type.
pub fn world_template(name: &str) -> bool {
    crate::world::BUILTINS
        .iter()
        .any(|kind| kind.label.eq_ignore_ascii_case(name.trim()))
}

/// The campaign's own templates, by name, then the built-in ones it has not replaced.
/// The store is `note_template`'s, which World's new notes read too.
pub fn list_templates(folder: &Path) -> Vec<Template> {
    let mut own: Vec<Template> = splat_content_ui::note_template::stored(folder)
        .into_iter()
        .map(|stored| Template {
            name: stored.name,
            path: Some(stored.path),
            body: stored.body.map(TemplateText::new),
        })
        .collect();
    own.sort_by_key(|template| template.name.to_lowercase());
    for (name, body) in BUILT_IN_TEMPLATES {
        if !own.iter().any(|template| template.name == name) {
            own.push(Template {
                name: name.to_owned(),
                path: None,
                body: Ok(TemplateText::new(body.to_owned())),
            });
        }
    }
    own
}

pub fn create_template(folder: &Path, name: &str, body: &str) -> Result<Template, String> {
    require_folder(folder)?;
    let name = file_safe(name);
    if name.is_empty() {
        return Err("Enter a name for the template.".into());
    }
    let templates = folder.join(TEMPLATES);
    match fs::create_dir(&templates) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(not_created(&error)),
    }
    let path = templates.join(format!("{name}.md"));
    if path.exists() {
        return Err(
            file_batch::Refusal::Exists.explain(&path, file_batch::Action::RestoreTemplate(&name))
        );
    }
    write_new_io(&path, body).map_err(|error| not_created(&error))?;
    Ok(Template {
        name,
        path: Some(path),
        body: Ok(TemplateText::new(body.to_owned())),
    })
}

/// Puts a deleted template back at its own `path` with the exact words it had (an Undo). It
/// never replaces a file: one there now keeps its words, and the Undo says why.
fn restore_template(act: &file_batch::FileAct, name: &str) -> Result<Option<String>, String> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(not_created(&std::io::Error::from_raw_os_error(code)));
    }
    // A template belongs in its existing folder. A missing folder may be offline.
    for folder in act.files().iter().filter_map(|file| file.path.parent()) {
        fs::metadata(folder).map_err(|error| not_created(&error))?;
    }
    act.undo_with(|_, _| file_batch::Action::RestoreTemplate(name))
}

/// A deleted session's file that did not come back from the Trash (`file_batch::take_back`), in
/// words that name it and say what to do.
pub(crate) fn not_put_back(path: &Path, refusal: &file_batch::Refusal) -> String {
    refusal.explain(path, file_batch::Action::RestoreTrash)
}

/// A recording's file name as the DM reads it, with the time written as a time.
pub fn recording_title(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    match stem.split_once(' ') {
        Some((date, time)) => format!("{date} {}", time.replace('-', ":")),
        None => stem,
    }
}

/// One recording of a session, and what later processing has made from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub path: PathBuf,
    pub name: String,
    /// The name as the DM reads it, with the time written as a time.
    pub title: String,
    pub seconds: Option<u64>,
    pub bytes: u64,
    pub transcript: bool,
    pub(crate) audio: crate::processing::AudioPlan,
    pub summary: bool,
    pub marked: bool,
    pub first: bool,
    pub review: bool,
    /// What the DM must know about the result, if anything.
    pub warning: Option<String>,
    /// A retained processing failure, cancellation, or recorder stop.
    pub status: Option<String>,
    /// The events an LLM marked. The DM chooses which go on the timeline.
    pub(crate) markers: Vec<std::sync::Arc<page::Suggestion>>,
}

impl Recording {
    pub fn check_missing(&self) -> bool {
        self.warning
            .as_deref()
            .is_some_and(|warning| warning.contains(crate::processing::NO_CHECK_WARNING))
    }
}

pub fn recordings_folder(folder: &Path, session: Uuid) -> PathBuf {
    folder.join(RECORDINGS).join(session.to_string())
}

/// The newest first. The file name begins with the time it started.
pub fn list_recordings(folder: &Path, session: Uuid) -> Vec<Recording> {
    read_recordings(folder, session).0
}

/// One inaccessible entry need not hide its neighbours. A new session has no directory yet.
fn read_recordings(folder: &Path, session: Uuid) -> (Vec<Recording>, Option<String>) {
    let directory = recordings_folder(folder, session);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Default::default(),
        Err(error) => return recording_entries(&directory, session, std::iter::once(Err(error))),
    };
    recording_entries(
        &directory,
        session,
        entries.map(|entry| entry.map(|file| file.path())),
    )
}

fn recording_entries(
    directory: &Path,
    session: Uuid,
    entries: impl Iterator<Item = std::io::Result<PathBuf>>,
) -> (Vec<Recording>, Option<String>) {
    let fault = |error: std::io::Error| {
        format!(
            "Splat could not list all recordings in {}. {}",
            directory.display(),
            splat_content::file_fault::cause(&error)
        )
    };
    let mut problem = None;
    let paths: std::collections::BTreeSet<PathBuf> = entries
        .filter_map(|entry| entry.map_err(|error| problem = Some(fault(error))).ok())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            crate::recording::EXTENSIONS
                .iter()
                .find_map(|suffix| name.strip_suffix(suffix))
                .map(|stem| path.with_file_name(format!("{stem}.wav")))
        })
        .collect();
    let mut recordings: Vec<Recording> = paths
        .into_iter()
        .map(|path| Recording {
            name: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            title: recording_title(&path),
            seconds: crate::recording::Layout::read(&path)
                .ok()
                .map(|l| l.seconds()),
            bytes: fs::metadata(&path).map_or(0, |metadata| metadata.len()),
            transcript: crate::processing::transcript_path(&path).exists(),
            audio: crate::processing::AudioPlan::read(&path),
            summary: crate::processing::summary_path(&path).exists(),
            marked: crate::processing::marked_path(&path).exists(),
            first: crate::processing::cleaned_path(&path).exists(),
            review: crate::processing::review_path(&path).exists(),
            warning: fs::read_to_string(crate::processing::warning_path(&path)).ok(),
            status: fs::read_to_string(path.with_extension("state.txt")).ok(),
            markers: page::Suggestion::list(&path, session),
            path,
        })
        .collect();
    recordings.sort_by(|a, b| b.name.cmp(&a.name));
    (recordings, problem)
}

/// The recorder numbers collisions with this local date and time before capture and at publication.
fn new_recording_path(folder: &Path, session: Uuid) -> PathBuf {
    let directory = recordings_folder(folder, session);
    directory.join(format!("{}.wav", crate::hermetic::local_stamp()))
}

/// A removal the system refused, in plain words from the error's kind (round 30 B7e): what was
/// not deleted, and the recovery of the World page's file faults. Never the system's words.
pub(crate) fn not_deleted(path: &Path, error: &std::io::Error) -> String {
    format!(
        "Not deleted. {}",
        not_done(path, error, file_batch::Act::Delete)
    )
}

/// A removal the checked write refused, in the words of the act that failed (a read of the
/// file before the removal, or the removal).
pub(crate) fn not_deleted_by(path: &Path, refusal: &file_batch::Refusal) -> String {
    refusal.explain(path, file_batch::Action::Delete(&path_name(path)))
}

/// What the system refused, by its file name: the act, the cause and the recovery.
fn not_done(path: &Path, error: &std::io::Error, act: file_batch::Act) -> String {
    crate::world::file_fault::FileFault::of(act, path_name(path), error).message()
}

fn path_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's refused removals: removing a file that exists fails with this system error code.
    pub(crate) static FAILING_REMOVES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// When set, only the file of this name fails.
    pub(crate) static FAILING_ONLY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A test's refused removal of the file at `path`, when one is set and the file is there.
fn failing_remove(path: &Path) -> Option<std::io::Error> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_REMOVES.with(std::cell::Cell::get)
        && path.exists()
        && FAILING_ONLY.with(|only| {
            only.borrow()
                .as_deref()
                .is_none_or(|only| path.file_name() == Some(std::ffi::OsStr::new(only)))
        })
    {
        return Some(std::io::Error::from_raw_os_error(code));
    }
    let _ = path;
    None
}

/// The files that processing makes from a recording, beside it.
fn made_from(recording: &Path) -> [(&'static str, PathBuf); 6] {
    [
        (
            "raw transcript",
            crate::processing::transcript_path(recording),
        ),
        ("summary", crate::processing::summary_path(recording)),
        (
            "final transcript",
            crate::processing::marked_path(recording),
        ),
        ("first pass", crate::processing::cleaned_path(recording)),
        ("review", crate::processing::review_path(recording)),
        ("warning", crate::processing::warning_path(recording)),
    ]
}

/// A recording and the files made from it, as they were when the DM was asked to delete them.
/// The delete removes only these: the audio by its identity (one `stat`, as a recording can be
/// gigabytes), each made file by the print of its words (small text files, read once at the
/// ask). The dialog holds it until the DM's choice. Splat has no Undo for a recording (it does
/// not keep gigabytes), so the files go to the system Trash, or for good where its disk has none
/// (`bin`, which the dialog's words come from).
#[derive(Clone, Debug)]
pub struct RecordingShown {
    pub path: PathBuf,
    pub bin: file_batch::trash::Bin,
    audio: Option<file_batch::Identity>,
    made: Vec<(&'static str, PathBuf, Option<file_batch::Print>)>,
    status: bool,
}

impl RecordingShown {
    /// Use the same snapshot for the warning and the checked removal.
    pub fn contents(&self) -> String {
        self.audio
            .iter()
            .map(|_| "audio")
            .chain(
                self.made
                    .iter()
                    .filter_map(|(label, _, print)| print.is_some().then_some(*label)),
            )
            .chain(self.status.then_some("recording status"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The recording at `path` and its made files, now.
    pub fn of(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            bin: file_batch::trash::Bin::of(path.parent().unwrap_or(path)),
            audio: file_batch::Identity::of(path).ok(),
            status: path.with_extension("state.txt").is_file(),
            made: made_from(path)
                .into_iter()
                .map(|(label, made)| {
                    let print = fs::read(&made)
                        .ok()
                        .map(|bytes| file_batch::Print::of(&bytes));
                    (label, made, print)
                })
                .collect(),
        }
    }
}

/// Deletes what the DM confirmed deleting (`RecordingShown`) into its `bin`, one file after
/// another, and then removes the recording's state file (Splat's own words). A file that changed
/// on disk since the ask, or that came since, stays; a file that is gone is named. A file the
/// system refuses stops the delete there: the files after it stay. The result names each file
/// by what became of it, so its words say what moved.
pub fn delete_recording(shown: &RecordingShown) -> RecordingDeleted {
    use file_batch::{Refusal, Written};
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let trashed = shown.bin.is_trash();
    let mut result = RecordingDeleted {
        trashed,
        ..RecordingDeleted::default()
    };
    let refused = |path: &Path, error: &std::io::Error| {
        not_done(
            path,
            error,
            if trashed {
                file_batch::Act::Trash
            } else {
                file_batch::Act::Delete
            },
        )
    };
    // The audio first in each list: the DM reads its name first.
    let put = |list: &mut Vec<String>, path: &Path| {
        if path == shown.path {
            list.insert(0, name(path));
        } else {
            list.push(name(path));
        }
    };
    let files: Vec<_> = shown
        .made
        .iter()
        .map(|(_, path, print)| (path, print))
        .chain(std::iter::once((&shown.path, &None)))
        .collect();
    for (at, &(path, print)) in files.iter().enumerate() {
        let stop = |result: &mut RecordingDeleted, words: String| {
            result.stopped = Some(words);
            result.left = files[at + 1..]
                .iter()
                .filter(|(path, _)| path.exists())
                .count();
        };
        if let Some(error) = failing_remove(path) {
            stop(&mut result, refused(path, &error));
            return result;
        }
        let removed = match (print, &shown.audio) {
            (Some(print), _) => file_batch::discard_seen(path, print, &shown.bin),
            (None, Some(audio)) if path == &shown.path => {
                file_batch::discard_identified(path, audio, &shown.bin)
            }
            // Nothing was there at the ask: a file there now is not what the DM chose.
            (None, _) => {
                if path.exists() {
                    put(&mut result.kept, path);
                }
                continue;
            }
        };
        match removed {
            Written::Done(()) | Written::Unsynced((), _) => put(&mut result.gone, path),
            // Changed since the ask: it keeps its words. Gone since the ask: named.
            Written::Refused(Refusal::Changed | Refusal::Exists) if path.exists() => {
                put(&mut result.kept, path);
            }
            Written::Refused(Refusal::Changed | Refusal::Exists) => put(&mut result.missing, path),
            Written::Refused(refusal @ (Refusal::Io(_) | Refusal::Unreadable(_))) => {
                let words = refusal.words(path);
                stop(&mut result, words);
                return result;
            }
            Written::NotRestored { kept, error } => {
                stop(
                    &mut result,
                    file_batch::not_restored_words(path, &kept, &error),
                );
                return result;
            }
        }
    }
    // Splat's own words of why a run stopped (`Owned::RecordingState`).
    let state = file_batch::owned::Owned::RecordingState {
        recording: &shown.path,
    };
    let error = failing_remove(&state.path()).map_or_else(|| file_batch::owned::remove(state), Err);
    if let Err(error) = error {
        result.stopped = Some(not_done(&state.path(), &error, file_batch::Act::Delete));
    }
    result
}

/// What a recording's delete did, file by file: the names of the files that went (to the Trash
/// or for good), that stayed because they changed or came after the ask, and that were gone
/// already; and where it stopped, when the system refused a file. The audio comes first in each.
#[derive(Debug, Default, PartialEq)]
pub struct RecordingDeleted {
    /// The files went to the system Trash (else they were deleted for good).
    pub trashed: bool,
    pub gone: Vec<String>,
    /// Files that changed on disk after the DM chose Delete, or came after it: they stay.
    pub kept: Vec<String>,
    /// Files that the ask showed and that were gone at the delete.
    pub missing: Vec<String>,
    /// The file the delete stopped at, and why, in plain words.
    pub stopped: Option<String>,
    /// The files after the stop that are still there.
    pub left: usize,
}

impl RecordingDeleted {
    /// The result's tone: an error when the delete stopped, a warning when a file stayed.
    pub fn tone(&self) -> crate::design::Tone {
        if self.stopped.is_some() {
            crate::design::Tone::Error
        } else if self.kept.is_empty() && self.missing.is_empty() {
            crate::design::Tone::Success
        } else {
            crate::design::Tone::Warning
        }
    }

    /// Lead with what still needs attention. The file list opens separately.
    pub fn brief(&self) -> String {
        let mut facts = Vec::new();
        if let Some(reason) = &self.stopped {
            facts.push(reason.clone());
            if self.left > 0 {
                facts.push("The other files stay.".to_owned());
            }
        }
        for name in &self.kept {
            let what = if name.ends_with(".summary.md") {
                "summary"
            } else if name.ends_with(".wav") {
                "recording"
            } else {
                "file"
            };
            facts.push(format!("Kept the changed {what} ({name})."));
        }
        for name in &self.missing {
            facts.push(format!("{name} was already missing."));
        }
        let files = crate::design::count(self.gone.len(), "file", "files");
        facts.push(match (self.gone.is_empty(), self.trashed) {
            (true, _) => "Nothing was deleted.".to_owned(),
            (false, true) => format!("Moved {files} to the Trash."),
            (false, false) => format!("Deleted {files} for good."),
        });
        facts.join(" ")
    }

    /// The result in words, built from what became of each file: what went and where, what
    /// stayed and why, and where the delete stopped.
    pub fn words(&self) -> String {
        fn names(list: &[String]) -> String {
            match list {
                [] => String::new(),
                [one] => one.clone(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            }
        }
        let mut words = match (self.gone.is_empty(), self.trashed) {
            (true, _) => "Nothing was deleted.".to_owned(),
            (false, true) => format!("Moved {} to the Trash.", names(&self.gone)),
            (false, false) => format!("Deleted {}.", names(&self.gone)),
        };
        if !self.kept.is_empty() {
            let they = if self.kept.len() == 1 { "it" } else { "they" };
            words.push_str(&format!(
                " Splat kept {}: {they} changed on disk after you chose Delete.",
                names(&self.kept)
            ));
        }
        if !self.missing.is_empty() {
            let is = if self.missing.len() == 1 { "is" } else { "are" };
            words.push_str(&format!(" {} {is} no longer there.", names(&self.missing)));
        }
        if let Some(stopped) = &self.stopped {
            words.push(' ');
            words.push_str(stopped);
            if self.left > 0 {
                words.push_str(" Splat stopped there, so the other files stay.");
            }
        }
        words
    }
}

/// The heading a note's events and summaries belong under, if the note has it.
pub const WHAT_HAPPENED: &str = "What happened";

/// Why lines an act put in a section would not show there: the act writes nothing and says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotShown {
    /// The section's heading.
    pub section: &'static str,
    /// The lines landed in a code block that is not closed.
    pub in_code: bool,
}

/// The last step of every act that puts words in a section (Carry over, each part; a plan
/// line; a scene; `Add rewards`): read the proposed words `body` as the app will and check the
/// exact span the act inserted, `range`. It lies inside the words of the section `section`
/// (`Headings::section` on `body`), and its first byte is not inside a code block that opened
/// before it. A whole code block inside the span is the inserted words' own. `Err` names why the
/// span would not show there.
pub fn inserted_in(body: &str, section: &'static str, range: Range<usize>) -> Result<(), NotShown> {
    let found = headings(body);
    let in_code = found
        .code()
        .iter()
        .any(|code| code.start < range.start && code.contains(&range.start));
    let inside = found
        .section(section)
        .is_some_and(|found| found.words.start <= range.start && range.end <= found.words.end);
    if in_code || !inside {
        return Err(NotShown { section, in_code });
    }
    Ok(())
}

/// The section under the heading `name` (`Section`), if the note has one.
pub fn section(body: &str, name: &str) -> Option<Section> {
    headings(body).section(name)
}

/// Where the Notes panel's part of a session note starts: its `What happened` heading
/// (`section`), else the note's start.
pub fn notes_part_start(body: &str) -> usize {
    section(body, WHAT_HAPPENED).map_or(0, |section| section.heading.start)
}

/// Before the next heading, or at the end of the note without a following heading.
fn what_happened_end(body: &str) -> usize {
    section(body, WHAT_HAPPENED).map_or(body.len(), |section| section.words.end)
}

/// Leave the next heading's line ending in place.
fn line_end(body: &str, next: usize) -> usize {
    next - usize::from(next < body.len())
}

/// Add words to a note where a DM would put them: at the end of its `What happened`
/// section, or at the end of the note.
pub fn insert_in_note(body: &mut String, words: &str) -> usize {
    let end = line_end(body, what_happened_end(body));
    let kept = body[..end].trim_end().len();
    let rest = body[end..].to_owned();
    body.truncate(kept);
    if !body.is_empty() {
        body.push_str("\n\n");
    }
    body.push_str(words.trim());
    let at = body.len();
    body.push('\n');
    body.push_str(&rest);
    at
}

/// Where to type during play.
fn fresh_line_in_note(body: &str) -> FreshLine {
    fresh_line_at(body, what_happened_end(body))
}

/// Write before the heading at `next` or at the end of the note. Reuse blank
/// lines and add any missing breaks with the first words, so Undo removes both.
pub fn fresh_line_at(body: &str, next: usize) -> FreshLine {
    let end = line_end(body, next);
    let words = body[..end].trim_end().len();
    // Trailing spaces can mark a Markdown hard break. Leave them on their line.
    let kept = body[words..end].find('\n').map_or(end, |n| words + n);
    let before = if words == 0 { "" } else { "\n\n" };
    // The next heading's own line ending is outside the section. Keep it.
    let blank = body[kept..end].bytes().take_while(|&b| b == b'\n').count();
    let used = before.len().min(blank);
    FreshLine {
        at: kept + used,
        before: &before[used..],
        then: if end < body.len() && blank == used {
            "\n"
        } else {
            ""
        },
    }
}

/// A template may use just the title as its first heading. Skip that line
/// when choosing a prompt, even if all the sections under it are empty.
fn after_title(found: &Headings<'_>, is_title: impl FnOnce(&str) -> bool) -> usize {
    let body = found.body();
    found
        .iter()
        .next()
        .filter(|h| {
            h.level == 1
                && body[..h.lines.start].trim().is_empty()
                && is_title(&body[h.text.clone()])
        })
        .map_or(0, |h| h.lines.end)
}

fn first_prompt(found: &Headings<'_>, start: usize) -> Option<Range<usize>> {
    let plan = found.section(PLAN).map(|section| section.heading.start);
    empty_sections(found)
        .into_iter()
        .filter(|range| range.start >= start)
        .min_by_key(|range| Some(range.start) != plan)
}

/// Start prep under an empty plan prompt, then try the template's first empty
/// prompt. A custom template may have only prose, or just the session title.
fn new_note_line(found: &Headings<'_>, note: &Note, campaign: &str) -> FreshLine {
    let body = found.body();
    let start = template_header(body, note, campaign).map_or_else(
        || after_title(found, |text| text == note.title.trim()),
        |header| header.content,
    );
    if let Some(prompt) = first_prompt(found, start) {
        return fresh_line_at(body, prompt.end);
    }
    if let Some(line) = found
        .blocks(start..body.len())
        .find(|line| matches!(line.kind, Kind::Words(words) if !words.trim().is_empty()))
    {
        return FreshLine {
            at: line.lines.start,
            before: "",
            then: "",
        };
    }
    fresh_line_at(body, body.len())
}

/// A text's headings (`headings`), one level down, so that it sits inside a section of a note.
/// A setext heading keeps its level: it has no deeper form.
pub fn nested_in_note(text: &str) -> String {
    let mut nested = text.to_owned();
    for heading in headings(text).iter().rev() {
        if text[heading.lines.clone()].starts_with('#') {
            nested.insert(heading.lines.start, '#');
        }
    }
    nested
}

/// The built-in templates start with the session heading. The next nonblank
/// line can be the date on its own or the date followed by the campaign name.
/// Dated prose belongs to the body, even when it starts with the exact date.
struct TemplateHeader {
    heading: Range<usize>,
    date: Option<usize>,
    content: usize,
}

fn template_header(body: &str, note: &Note, campaign: &str) -> Option<TemplateHeader> {
    let heading = session_heading(note.number, &note.title);
    let mut lines = body.split_inclusive('\n').peekable();
    let mut at = 0;
    while let Some(blank) = lines.next_if(|line| line.trim().is_empty()) {
        at += blank.len();
    }
    let title = lines.next_if(|line| line.trim_end() == heading)?;
    let heading = at..at + heading.len();
    at += title.len();
    while let Some(blank) = lines.next_if(|line| line.trim().is_empty()) {
        at += blank.len();
    }
    let date = lines
        .next_if(|line| {
            let line = line.trim_end_matches(['\r', '\n']);
            !note.date.is_empty()
                && (line == note.date
                    || (!campaign.is_empty()
                        && line
                            .strip_prefix(&note.date)
                            .and_then(|suffix| suffix.strip_prefix(", "))
                            == Some(campaign)))
        })
        .map(|line| {
            let start = at;
            at += line.len();
            start
        });
    // Keep the first line's indentation. It can be part of the Markdown.
    at += lines
        .take_while(|line| line.trim().is_empty())
        .map(str::len)
        .sum::<usize>();
    Some(TemplateHeader {
        heading,
        date,
        content: at,
    })
}

/// A note for the Reader, without the heading and date the page already shows above it.
pub fn without_own_heading<'a>(body: &'a str, note: &Note, campaign: &str) -> &'a str {
    template_header(body, note, campaign).map_or(body, |header| &body[header.content..])
}

/// The editor draws whole Markdown blocks. Without a blank after the date,
/// the next line can belong to that same paragraph. Keep both lines visible.
fn editor_body_start(body: &str, note: &Note, campaign: &str) -> usize {
    let Some(header) = template_header(body, note, campaign) else {
        return 0;
    };
    if let Some(date) = header.date
        && body[date..header.content].lines().count() == 1
    {
        return date;
    }
    header.content
}

/// Each empty heading and its following blank lines, in source order.
pub fn empty_sections(found: &Headings<'_>) -> Vec<Range<usize>> {
    let text = found.body();
    let list = found.as_slice();
    // From the last heading up: a heading is empty when only blanks lie between it and the
    // next heading, and the next heading kept is of its level or higher, or there is none. A
    // heading whose only subheading was empty is empty too.
    let mut removed = Vec::new();
    let mut kept_level: Option<u8> = None;
    for at in (0..list.len()).rev() {
        let heading = &list[at];
        let next = list.get(at + 1).map_or(text.len(), |next| next.lines.start);
        let blank = text[heading.lines.end..next].trim().is_empty();
        if blank && kept_level.is_none_or(|level| level <= heading.level) {
            removed.push(heading.lines.start..next);
        } else {
            kept_level = Some(heading.level);
        }
    }
    removed.reverse();
    removed
}

/// A note's headings with something under them, for reading. A template leaves headings the
/// DM never filled, and a page of empty headings hides the few words there are.
pub fn without_empty_sections(text: &str) -> String {
    read_sections(text, |_, _| {})
}

/// Report each retained line's source number and its byte range in the reader.
/// Matching the text again could land on an identical heading omitted here.
fn read_sections(text: &str, mut kept: impl FnMut(usize, Range<usize>)) -> String {
    let found = headings(text);
    let mut cut = empty_sections(&found).into_iter().peekable();
    let mut shown = String::with_capacity(text.len());
    let mut at = 0;
    let mut blank = true;
    for (number, line) in text.split_inclusive('\n').enumerate() {
        let start = at;
        at += line.len();
        while cut.peek().is_some_and(|range| range.end <= start) {
            cut.next();
        }
        let line = line.trim_end_matches(['\n', '\r']);
        let is_blank = line.trim().is_empty();
        // Keep one blank line between the sections on either side of a cut.
        if !is_blank && cut.peek().is_some_and(|range| range.contains(&start)) {
            continue;
        }
        if !(blank && is_blank) {
            let from = shown.len();
            shown.push_str(line);
            kept(number, from..shown.len());
            shown.push('\n');
        }
        blank = is_blank;
    }
    shown.truncate(shown.trim_end().len());
    shown.push('\n');
    shown
}

/// The words under the heading `heading` (`section`), when it has any.
pub fn section_text(body: &str, heading: &str) -> Option<String> {
    headings(body).section_text(heading)
}

/// The heading of a session's plan.
pub const PLAN: &str = "Plan for tonight";

/// The heading of the DM's secrets (the Standard template has it): its words are for the DM
/// only (`shareable_words`).
pub const SECRETS: &str = "Secrets and clues";

/// The note's words that may be shown to players or sent out: the recap the next session shows
/// as `Last time`, and a recording's context for the outside service that reads it. Each section
/// under `Secrets and clues` (`SECRETS`), heading and all, is left out; every such reader takes
/// the note's words from here.
pub fn shareable_words(body: &str) -> std::borrow::Cow<'_, str> {
    let found = headings(body);
    let mut kept = String::new();
    let mut at = 0;
    for section in found.sections(SECRETS) {
        // A secret section inside one already left out is out already.
        if section.heading.start < at {
            continue;
        }
        kept.push_str(&body[at..section.heading.start]);
        at = section.words.end;
    }
    if at == 0 {
        return std::borrow::Cow::Borrowed(body);
    }
    kept.push_str(&body[at..]);
    std::borrow::Cow::Owned(kept)
}

/// Add a line to a note's plan: at the end of its `Plan for tonight` section (`section`), or
/// where other words go.
/// The new words are read back (`shown_in`): when the line would not show in the plan (a code
/// block above it is not closed), `body` is left as it was and the reason comes back.
pub fn insert_in_plan(body: &mut String, words: &str) -> Result<(), NotShown> {
    let (out, at) = put_in_plan(body, words.trim());
    inserted_in(&out, PLAN, at)?;
    *body = out;
    Ok(())
}

/// `line` at the end of the note's plan (`section`); a note with no plan gets the heading at its
/// end, with the line under it. The one way a line goes into the plan (a picker's line, a fight
/// planned, a scene): the words, and where the line is in them.
fn put_in_plan(body: &str, line: &str) -> (String, Range<usize>) {
    match section(body, PLAN) {
        Some(plan) => {
            let mut out = body.to_owned();
            let at = insert_in_section(&mut out, &plan, line);
            (out, at)
        }
        None => {
            let kept = body.trim_end();
            let head = format!(
                "{kept}{}## Plan for tonight\n\n",
                if kept.is_empty() { "" } else { "\n\n" }
            );
            let at = head.len()..head.len() + line.len();
            (format!("{head}{line}\n"), at)
        }
    }
}

/// Add a line at the end of `section`, a section of `body`: after its last line, or under its
/// heading after a blank line.
fn insert_in_section(body: &mut String, section: &Section, words: &str) -> Range<usize> {
    let kept = section.words.start + body[section.words.clone()].trim_end().len();
    let rest = body[section.words.end..].to_owned();
    body.truncate(kept);
    if kept == section.words.start {
        if !body.ends_with('\n') {
            body.push('\n');
        }
        body.push('\n');
    } else {
        body.push('\n');
    }
    let start = body.len();
    body.push_str(words.trim());
    let at = start..body.len();
    body.push('\n');
    if !rest.is_empty() {
        body.push('\n');
    }
    body.push_str(&rest);
    at
}

/// One line of a note's plan, in the note's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanLine {
    /// A task line that starts at the line's start: `- [ ] words` or `- [x] words`.
    Task(TaskLine),
    /// Any other line, by the names it links.
    Links(Vec<String>),
}

/// A task line of the plan. It is a scene when it links no fight and no group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskLine {
    /// The line's number in the note's words, so that an act finds it nearest this place.
    pub at: usize,
    /// The whole line, as the note holds it.
    pub line: String,
    pub done: bool,
    /// The words after the box, as readers show them: a travel check's mark is not among them.
    /// Acts that change the line use `line`.
    pub words: String,
}

impl TaskLine {
    /// The current task's wording in the draft. Keep the checkbox, any block
    /// ID and any comment (including a travel check) outside the selection.
    pub fn edit_in(&self, body: &str) -> Option<Range<usize>> {
        let start = body
            .split_inclusive('\n')
            .take(self.at)
            .map(str::len)
            .sum::<usize>();
        let line = body[start..].lines().next()?;
        if line != self.line {
            return None;
        }
        let (_, words) = task_parts(line)?;
        let mut range = task_range(start, line, words);
        let text = &body[range.clone()];
        if let Some(at) = [text.find("<!--"), text.find("%%")]
            .into_iter()
            .flatten()
            .min()
        {
            range.end = range.start + text[..at].trim_end().len();
        }
        Some(range)
    }
}

fn task_range(start: usize, line: &str, words: &str) -> Range<usize> {
    let at = start + line.trim_end().len() - words.len();
    at..at + task_text(words).len()
}

fn task_text(words: &str) -> &str {
    let end = splat_content_ui::note_draft::headings::block_id_start(words).unwrap_or(words.len());
    words[..end].trim_end()
}

/// Include all indented lines that move with a plan item, even across blanks.
fn item_end(lines: &[&str], at: usize) -> usize {
    let mut end = at + 1;
    for (number, line) in lines.iter().enumerate().skip(at + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        end = number + 1;
    }
    end
}

/// The only task that can own a storyline name, and the words to link now.
pub struct StoryTask {
    pub range: Range<usize>,
    pub owner: String,
}

impl StoryTask {
    pub const NO_TASK: &str = "Put the cursor on an unfinished scene first.";

    pub fn at(found: &Headings<'_>, caret: usize) -> Result<Self, &'static str> {
        let range = thread_at(found, caret).ok_or(Self::NO_TASK)?;
        let start = found.body()[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let owner = story_owners(found.body())
            .into_iter()
            .find_map(|(key, at)| (at == Some(start)).then_some(key))
            .ok_or("Give this scene a unique block ID or change its wording first.")?;
        Ok(Self { range, owner })
    }

    pub fn saved(found: &Headings<'_>, owner: &str) -> Option<Self> {
        let at = story_owners(found.body()).remove(owner).flatten()?;
        Some(Self {
            range: thread_at(found, at)?,
            owner: owner.to_owned(),
        })
    }
}

/// Count even completed or unavailable tasks before checking eligibility. Only
/// a unique block ID follows a rename. Otherwise the whole item, including its
/// substeps, must identify one task. An occurrence can change on a move.
fn story_owners(body: &str) -> std::collections::HashMap<String, Option<usize>> {
    use splat_content_ui::note_draft::headings::block_id_start;
    use std::collections::HashMap;

    fn block_id(line: &str) -> Option<&str> {
        block_id_start(line).map(|i| &line[i..])
    }
    let mut counts = HashMap::new();
    for id in body.lines().map(str::trim_end).filter_map(block_id) {
        *counts.entry(id).or_insert(0) += 1;
    }
    let mut owners = HashMap::new();
    let lines: Vec<_> = body.split('\n').collect();
    let mut start = 0;
    for (at, line) in lines.iter().enumerate() {
        let offset = start;
        start += line.len() + 1;
        let Some((done, _)) = task_parts(line) else {
            continue;
        };
        let owner = if let Some(id) = block_id(line.trim_end()).filter(|id| counts[id] == 1) {
            id.to_owned()
        } else {
            let mut item = lines[at..item_end(&lines, at)].join("\n");
            if done {
                item.replace_range(3..4, " ");
            }
            // Keep the stored first-occurrence key only for unique items.
            format!("0 {}", item.trim_end())
        };
        owners
            .entry(owner)
            .and_modify(|at| *at = None)
            .or_insert(Some(offset));
    }
    owners
}

/// The words of the unchecked task at the caret. Keep the task marker and all
/// surrounding whitespace in the session, so carry-over and completion still work.
fn thread_at(found: &Headings<'_>, caret: usize) -> Option<std::ops::Range<usize>> {
    let body = found.body();
    let before = body.get(..caret)?;
    let start = before.rfind('\n').map_or(0, |p| p + 1);
    let line = body[start..].lines().next()?;
    let (false, words) = task_parts(line)? else {
        return None;
    };
    let block = found.blocks(start..start + line.len()).next()?;
    if !matches!(block.kind, Kind::Words(_))
        || line.contains("%%")
        || splat_content_ui::note_editor::comments::Commented::of(body).holds(start)
    {
        return None;
    }
    let range = task_range(start, line, words);
    (!range.is_empty()).then_some(range)
}

/// A line's box and words, when it is a task line that starts at the line's start.
fn task_parts(line: &str) -> Option<(bool, &str)> {
    let rest = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))?;
    let (done, words) = if let Some(words) = rest.strip_prefix("[ ]") {
        (false, words)
    } else {
        (true, rest.strip_prefix("[x]").or(rest.strip_prefix("[X]"))?)
    };
    let words = words.strip_prefix(' ')?.trim();
    (!words.is_empty()).then_some((done, words))
}

/// The lines of a note's plan: the words of its `Plan for tonight` section (`section`).
pub fn plan_lines(body: &str) -> Vec<PlanLine> {
    plan_entries_in(&headings(body))
        .into_iter()
        .map(|entry| entry.line)
        .collect()
}

/// One link of the plan, where the note holds it: the name it links, its line (with the line's
/// ending) and that line's words as read, and the link's own bytes (`[[` through `]]`). An act
/// on a plan row acts on these bytes after it checks that the line still holds these words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLink {
    pub name: String,
    pub line: Range<usize>,
    /// The line's words, without its line ending.
    pub words: String,
    pub link: Range<usize>,
}

impl PlanLink {
    /// Whether `body` still holds this link's line, word for word, at its place.
    pub fn stands_in(&self, body: &str) -> bool {
        body.get(self.line.clone())
            .is_some_and(|line| line.trim_end_matches(['\n', '\r']) == self.words)
            && body
                .get(self.link.clone())
                .is_some_and(|link| link.starts_with("[["))
    }
}

/// One line of the plan (`PlanLine`) and its links (`PlanLink`), in the note's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanEntry {
    pub at: usize,
    pub line: PlanLine,
    pub links: Vec<PlanLink>,
}

impl PlanEntry {
    /// The line's form as the fight rule reads it (`PlanForm::is_fight_line`): a task line's
    /// lead is the name its words start with when they start with a link.
    pub fn form(&self) -> splat_session_records::encounters::PlanForm {
        use splat_session_records::encounters::PlanForm;
        let links = self.links.iter().map(|link| link.name.clone()).collect();
        match &self.line {
            PlanLine::Links(_) => PlanForm::Links(links),
            PlanLine::Task(task) => PlanForm::Task {
                lead: task
                    .words
                    .trim_start()
                    .starts_with("[[")
                    .then(|| each_linked_name(&task.words).into_iter().next())
                    .flatten(),
                links,
            },
        }
    }
}

/// The plan's lines and links: the words of its `Plan for tonight` section (`Headings::section`)
/// read by block (`Headings::blocks`). The ONE list of the plan's lines and links: the rows,
/// Remove from plan, the road days, the lines still to come and Carry over all take it, so no
/// two readers can count the plan's links apart. A line in a code block is none of them. A
/// heading in the plan is a line of it, as its first line: a link in it is a plan link. A line
/// that starts inside a comment (`%% … %%`, `note_editor::comments`) is none of them either:
/// Read hides it, so no row shows it and Carry over does not carry it.
pub fn plan_entries_in(headings: &Headings<'_>) -> Vec<PlanEntry> {
    let body = headings.body();
    let Some(plan) = headings.section(PLAN) else {
        return Vec::new();
    };
    let comments = crate::note_editor::comments::Commented::of(body);
    headings
        .blocks(plan.words)
        .filter_map(|block| {
            let start = block.lines.start;
            if comments.holds(start) {
                return None;
            }
            let line = match block.kind {
                Kind::Words(line) => line,
                Kind::Heading => body[block.lines.clone()].lines().next().unwrap_or_default(),
                Kind::Code { .. } => return None,
            };
            let end = body[start..]
                .find('\n')
                .map_or(body.len(), |at| start + at + 1);
            Some((block.number, start..end, line))
        })
        .filter(|(_, _, line)| !line.trim().is_empty())
        .map(|(at, span, line)| {
            let links = each_link(line)
                .into_iter()
                .map(|(name, link)| PlanLink {
                    name,
                    line: span.clone(),
                    words: line.to_owned(),
                    link: span.start + link.start..span.start + link.end,
                })
                .collect();
            let line = match task_parts(line.trim_end()) {
                Some((done, words)) => PlanLine::Task(TaskLine {
                    at,
                    line: line.to_owned(),
                    done,
                    // What a reader shows and copies: the mark of a travel check is no word.
                    words: crate::timeline::checks::marked(words)
                        .words
                        .trim_end()
                        .to_owned(),
                }),
                None => PlanLine::Links(each_linked_name(line)),
            };
            PlanEntry { at, line, links }
        })
        .collect()
}

/// Every link of the plan, in order (`plan_entries_in`).
pub fn plan_links_in(headings: &Headings<'_>) -> Vec<PlanLink> {
    plan_entries_in(headings)
        .into_iter()
        .flat_map(|entry| entry.links)
        .collect()
}

/// The names the note's words link, once each, in order (`linked_names`), outside code blocks
/// (`Headings::blocks`): a link in a fenced example plans nothing.
pub fn linked_names_in(headings: &Headings<'_>) -> Vec<String> {
    let body = headings.body();
    let mut seen = std::collections::BTreeSet::new();
    headings
        .blocks(0..body.len())
        .filter(|block| !matches!(block.kind, Kind::Code { .. }))
        .flat_map(|block| each_linked_name(&body[block.lines]))
        .filter(|name| seen.insert(links::fold(name)))
        .collect()
}

/// A scene's line at the end of the plan. A note with no plan gets the heading at its end.
/// The new words are read back (`shown_in`): the scene must stand as a line of the plan.
pub fn add_scene(body: &str, words: &str) -> Result<String, NotShown> {
    let line = format!(
        "- [ ] {}",
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    let (out, at) = put_in_plan(body, &line);
    inserted_in(&out, PLAN, at).map(|()| out)
}

/// The links to a thing that has a new name, whatever their case. Returns whether any changed.
pub fn rename_links(body: &mut String, old: &str, new: &str) -> bool {
    let mut excluded = Vec::new();
    let mut block = None;
    for (event, range) in
        splat_content::markdown_events::offset_events(body, pulldown_cmark::Options::empty())
    {
        match event {
            pulldown_cmark::Event::Start(pulldown_cmark::Tag::CodeBlock(_)) => {
                block = Some(range.start)
            }
            pulldown_cmark::Event::End(pulldown_cmark::TagEnd::CodeBlock) => {
                if let Some(start) = block.take() {
                    excluded.push(start..range.end);
                }
            }
            pulldown_cmark::Event::Code(_) => excluded.push(range),
            _ => {}
        }
    }
    let mut renamed = String::with_capacity(body.len());
    let mut rest = body.as_str();
    let mut changed = false;
    while let Some(start) = rest.find("[[") {
        let offset = body.len() - rest.len() + start;
        let (before, after) = rest.split_at(start + 2);
        renamed.push_str(before);
        rest = after;
        let Some(end) = after.find(['|', ']']) else {
            break;
        };
        let (name, tail) = after.split_at(end);
        let (target, anchor) = name
            .split_once('#')
            .map_or((name, ""), |(target, _)| (target, &name[target.len()..]));
        // A Timeline event's link names no note (`LinkText::event`): it keeps its name.
        let event = splat::content::links::LinkText::of(name).event().is_some();
        if !excluded.iter().any(|range| range.contains(&offset))
            && !event
            && links::same_name(target.trim(), old)
            && (tail.starts_with('|') || tail.starts_with("]]"))
        {
            renamed.push_str(new);
            renamed.push_str(anchor);
            rest = tail;
            changed = true;
        }
    }
    renamed.push_str(rest);
    *body = renamed;
    changed
}

/// The same for a note that is not open. Its frontmatter and its other words stay as they are.
pub fn rename_links_in_file(path: &Path, old: &str, new: &str) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
    let (front, body) = split_note(&text).unwrap_or(("", &text));
    let mut renamed = body.to_owned();
    if !rename_links(&mut renamed, old, new) {
        return Ok(false);
    }
    write_note_over(path, &text, &format!("{front}{renamed}"))
        .map_err(|refusal| refusal.unwrap_or_else(|| NOTE_CHANGED.to_owned()))?;
    Ok(true)
}

/// A long text, divided at its time headings, so that each part can be read alone.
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
            // Words before the first heading are read with it.
            let from = if at == 0 { 0 } else { *start };
            let to = starts.get(at + 1).map_or(text.len(), |next| next.0);
            ((*time).to_owned(), text[from..to].to_owned())
        })
        .collect()
}

/// A file's frontmatter removed, for reading. Text with none is returned as it is.
pub fn body_of(text: &str) -> &str {
    split_note(text).map_or(text, |(_, body)| body)
}

/// A session note's file kind: its properties are its head, and its `session_id` is its
/// identity (`note_draft::NoteFile`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SessionNote;

impl NoteFile for SessionNote {
    type Record = RewardsRecord;

    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        split_note(text)
    }

    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid> {
        parse_note(path, text).map(|note| note.id)
    }
}

/// One session note being edited: the shared core (`FileDraft`: the head as the file has it,
/// the words, the baseline, the save state), and what only a session note does: follow a
/// moved file by its ID, save again as a new file, and keep dropped words for one Undo. Edits
/// save shortly after they stop, and a change made elsewhere is never overwritten silently.
///
/// What the conflict view shows and what a gone file offers live in the draft's state
/// (`DraftState::Conflict`, `DraftState::Missing`), never in fields beside it that another
/// state could keep:
///
/// ```compile_fail,E0609
/// fn shown(draft: &mut splat_sessions_ui::sessions::Draft) {
///     draft.on_disk = Some(String::new()); // <- the conflict's bytes beside any state
/// }
/// ```
///
/// ```compile_fail,E0609
/// fn moved(draft: &mut splat_sessions_ui::sessions::Draft) {
///     draft.moved_to = None; // <- a gone file's new place beside any state
/// }
/// ```
///
/// ```compile_fail,E0609
/// fn refused(draft: &mut splat_sessions_ui::sessions::Draft) {
///     draft.save_again_error = None; // <- a failed new file beside any state
/// }
/// ```
#[derive(Clone)]
pub struct Draft {
    core: FileDraft<SessionNote>,
    search_folder: PathBuf,
    /// This note's new ID, once it was saved again after its file went.
    pub restored: Option<Uuid>,
    /// The words the DM chose to lose, and how, until the next edit.
    pub dropped: Option<Dropped>,
}

/// The core's fields and methods read through the session draft.
impl std::ops::Deref for Draft {
    type Target = FileDraft<SessionNote>;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl std::ops::DerefMut for Draft {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

/// How a note's draft was lost. Its Undo names the same action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// `Use disk version` after the file changed on disk.
    Reloaded(ReloadUndo),
    /// `Discard` after the file was moved or deleted.
    Discarded(ReloadUndo),
}

enum EditHistory {
    Reset,
    Step,
}

impl Draft {
    /// The draft of the session `note` (the one the DM selected, or the act is for), whose file
    /// is at `path`: refused when the file holds another session. Every later read is compared
    /// with `note` too (`FileDraft::open`).
    pub fn open(path: &Path, note: Uuid) -> Result<Self, String> {
        Self::open_for(path, Some(note)).map_err(|error| error.words())
    }

    /// The draft of a file with no session ID of its own (a template): no read finds it to be
    /// another session.
    pub fn without_id(path: &Path) -> Result<Self, String> {
        Self::open_for(path, None).map_err(|error| error.words())
    }

    /// The same note's file read again: a new draft for the same note, path and campaign.
    fn reopen(&self) -> Result<Self, ReadError> {
        Ok(Self::open_for(&self.path, self.core.owner())?.in_campaign(self.core.root.as_deref()))
    }

    /// The campaign folder, whose read-only state refuses a save as `save_entry`'s does.
    pub fn in_campaign(mut self, root: Option<&Path>) -> Self {
        self.core.root = root.map(Path::to_owned);
        self
    }

    fn open_for(path: &Path, note: Option<Uuid>) -> Result<Self, ReadError> {
        #[cfg(any(test, feature = "test-support"))]
        page::NOTE_READS.with(|reads| reads.set(reads.get() + 1));
        Ok(Self::from_core(FileDraft::open(path, SessionNote, note)?))
    }

    fn search_folder(path: &Path) -> PathBuf {
        path.ancestors()
            .skip(1)
            .find(|folder| folder.join(NOTE_PATHS).is_file())
            .or_else(|| path.parent())
            .unwrap_or(path)
            .to_owned()
    }

    /// Keep an Undo across a rename only when the one file still holds the same words.
    fn follow_rewards(&mut self, note: &Note) -> bool {
        if !note.also.is_empty()
            || self.unsaved()
            || self.record_now().is_none()
            || self.file_text().is_none_or(|text| {
                std::fs::read_to_string(&note.path).ok().as_deref() != Some(text)
            })
        {
            return false;
        }
        if self.path != note.path {
            self.path.clone_from(&note.path);
            self.search_folder = Self::search_folder(&note.path);
        }
        true
    }

    fn from_core(core: FileDraft<SessionNote>) -> Self {
        Self {
            search_folder: Self::search_folder(&core.path),
            core,
            restored: None,
            dropped: None,
        }
    }

    /// Changes whenever the words or the file change (`FileDraft::revision`).
    pub fn revision(&self) -> u64 {
        self.core.revision()
    }

    /// A conflict, a missing file or a failed save (`FileDraft::needs_attention`).
    pub fn needs_attention(&self) -> bool {
        self.core.needs_attention()
    }

    /// The words, as the draft ends.
    pub fn into_words(self) -> String {
        self.core.body.into_string()
    }

    /// The words changed: what was dropped is gone for good. A conflict or a failed save stays
    /// in view through more typing, until it is resolved.
    pub fn edited(&mut self) {
        self.dropped = None;
        self.core.edited();
    }

    /// Save (`FileDraft::save`). A file that went may have moved: the one note with this ID in
    /// the folder is offered (`DraftState::Missing`'s `moved_to`).
    pub fn save(&mut self) {
        drop(self.save_as(Writer::Other));
    }

    /// `save`, by a recorded act (`Writer::Act`) or any other writer.
    fn save_as(&mut self, writer: Writer) -> Save {
        let saved = self.core.save_as(writer);
        if matches!(saved, Save::Refused(Refused::Missing | Refused::OtherNote))
            && let Some(note) = self.core.owner()
        {
            let matches: Vec<_> = list_notes(&self.search_folder)
                .into_iter()
                .filter(|found| found.id == note)
                .collect();
            if matches.len() == 1
                && matches[0].also.is_empty()
                && let DraftState::Missing { moved_to, .. } = &mut self.core.state
            {
                *moved_to = Some(matches[0].path.clone());
            }
        }
        saved
    }

    /// Save the words where the file was. A renamed file can still hold this note's ID, so
    /// this one takes a new ID, and two rows can never answer for one session.
    pub fn save_again(&mut self) {
        // The new identity is prepared aside and becomes the draft's only once the file exists
        // (`FileDraft::recreate`, which makes the draft anew for it): a failed creation leaves
        // the draft as it was, still `Missing`. Each refusal below says why.
        let mut prefix = self.header().to_owned();
        let mut restored = None;
        if self.core.owner().is_some() {
            let id = crate::hermetic::new_uuid();
            let patched = patch_fields(
                &self.text(),
                &[("session_id", Some(Value::String(id.to_string())))],
            );
            match patched.as_deref().map(split_note) {
                Ok(Some((new_prefix, _))) => {
                    new_prefix.clone_into(&mut prefix);
                    restored = Some(id);
                }
                _ => {
                    self.refuse_save_again("Not saved. Its properties cannot be read.".into());
                    return;
                }
            }
        }
        if self.path.parent().is_none_or(|parent| !parent.is_dir()) {
            self.refuse_save_again(
                "Session folder is gone. Edit the session folder before saving.".into(),
            );
            return;
        }
        match self.core.recreate(restored, &prefix) {
            Ok(()) => {
                self.dropped = None;
                if restored.is_some() {
                    self.restored = restored;
                }
            }
            Err(refusal) => self.refuse_save_again(refusal.save_words().unwrap_or_else(|| {
                not_saved(&std::io::Error::from(std::io::ErrorKind::AlreadyExists))
            })),
        }
    }

    /// A new file could not be made: say why, and keep the missing-file write block.
    fn refuse_save_again(&mut self, error: String) {
        self.core.gone();
        if let DraftState::Missing {
            save_again_error, ..
        } = &mut self.core.state
        {
            *save_again_error = Some(error);
        }
    }

    /// The one file that holds this note now, offered while the draft is `Missing`.
    pub fn moved_to(&self) -> Option<&Path> {
        match &self.state {
            DraftState::Missing { moved_to, .. } => moved_to.as_deref(),
            _ => None,
        }
    }

    /// Why `Save as a new file` could not make the file, while the draft is `Missing`.
    pub fn save_again_error(&self) -> Option<&str> {
        match &self.state {
            DraftState::Missing {
                save_again_error, ..
            } => save_again_error.as_deref(),
            _ => None,
        }
    }

    /// The new place the save found (`moved_to`), taken: the draft no longer offers it.
    fn take_moved_to(&mut self) -> Option<PathBuf> {
        match &mut self.core.state {
            DraftState::Missing { moved_to, .. } => moved_to.take(),
            _ => None,
        }
    }

    pub fn save_moved(&mut self) {
        if let Some(path) = self.take_moved_to() {
            self.path = path;
            self.revision = splat_content_ui::note_draft::next_revision();
            self.state = DraftState::Unsaved;
            self.save();
        }
    }

    /// The file went, and the DM chose to lose the draft. One step of undo brings it back.
    ///
    /// When the note is known at a new path and that file still holds this note, the editor
    /// follows it: the words, the baseline and the save target become the moved file's. With
    /// no such file, the draft stays `Missing` with the last saved words, so no edit or Save
    /// can write the old path; only the DM's explicit `Save as a new file` does.
    pub fn discard(&mut self) {
        let undo = self.core.before_drop();
        // Only a file of this note: the moved file's draft is made for it.
        let note = self.core.owner();
        let followed = self.take_moved_to().and_then(|path| {
            let moved = Self::open(&path, note?)
                .ok()?
                .in_campaign(self.core.root.as_deref());
            (moved.note_id() == note).then_some(moved)
        });
        match followed {
            Some(moved) => *self = moved,
            None => self.core.discard_missing(),
        }
        self.dropped = Some(Dropped::Discarded(undo));
    }

    /// The DM keeps this version over the one on disk (`FileDraft::overwrite`).
    /// Only a replacement supplies the bytes for Undo.
    fn overwrite(&mut self) -> Option<WriteUndo> {
        WriteUndo::of(&self.core.overwrite().published()?)
    }

    /// Back to the file, keeping the draft's words for one step of undo.
    pub fn reload_keeping_undo(&mut self) -> Result<(), String> {
        self.dropped = Some(Dropped::Reloaded(self.core.reload_keeping_undo()?));
        self.restored = None;
        Ok(())
    }

    /// Bring back what `reload_keeping_undo` or `discard` dropped.
    pub fn undo_dropped(&mut self) {
        match self.dropped.take() {
            None => {}
            Some(Dropped::Reloaded(undo)) => self.core.undo_reload(undo),
            Some(Dropped::Discarded(undo)) => self.core.undo_discard(undo),
        }
    }

    /// Back to the file, and the draft's words are gone. The note's body stays and takes the
    /// file's words as a load (`NoteBody::loaded`): the typing history ends, and each view of
    /// the note follows the reload by its logged change.
    pub fn reload(&mut self) -> Result<(), String> {
        self.core.reload()?;
        self.dropped = None;
        self.restored = None;
        Ok(())
    }

    /// The one way an act changes this note's words (section 4.1 of the session-cycle design).
    /// `note` is the session the act is for, which its place knows; the file is checked against
    /// it, never against what a reload last read. `patch` gets the words and returns them with
    /// one fragment changed, or `None` when the fragment's place is gone. The write is an act's
    /// (`NoteBody::act`): the text history ends, and the Undo that comes back is the act's only
    /// Undo, which the act's place keeps. `Apply` says how the act meets the DM's typing; see
    /// each of its values.
    pub fn apply(
        &mut self,
        note: Uuid,
        write: Apply,
        patch: impl FnOnce(&str) -> Option<String>,
    ) -> Result<NoteUndo, ActFault> {
        self.apply_parts(note, write, EditHistory::Reset, |prefix, body| {
            patch(body).map(|body| (prefix.to_owned(), body))
        })
    }

    /// Write a picker insertion on its own so its Undo restores exactly the
    /// previous file, including the typing saved just before it.
    pub(super) fn insert_checked(
        &mut self,
        note: Uuid,
        patch: impl FnOnce(&str) -> Option<String>,
    ) -> Result<NoteUndo, ActFault> {
        self.apply_parts(note, Apply::Now, EditHistory::Step, |prefix, body| {
            patch(body).map(|body| (prefix.to_owned(), body))
        })
    }

    /// `apply` for a write without a result or its own Undo, such as ticking a
    /// scene. The note's Ctrl+Z takes it back.
    pub fn apply_own(
        &mut self,
        note: Uuid,
        write: Apply,
        patch: impl FnOnce(&str) -> Option<String>,
    ) -> Result<(), ActFault> {
        self.check_for_act(note, write)?;
        let after = patch(&self.body).ok_or(ActFault::LineChanged)?;
        let _ = self.body.own(|body| body.replace(after));
        self.edited();
        if write == Apply::WithTyping {
            return Ok(());
        }
        self.save_as(Writer::Other)
            .published()
            .map(|_| ())
            .ok_or_else(|| ActFault::KeptInDraft(self.problem().unwrap_or_default()))
    }

    /// `apply` for an act that also changes the note's properties: `patch` gets the note's
    /// whole text, properties first, and returns it whole. Its Undo puts both back.
    pub fn apply_with_properties(
        &mut self,
        note: Uuid,
        patch: impl FnOnce(&str) -> Option<String>,
    ) -> Result<NoteUndo, ActFault> {
        self.apply_parts(note, Apply::Now, EditHistory::Reset, |prefix, body| {
            let text = patch(&SessionNote.join(prefix, body))?;
            let (prefix, body) = split_note(&text).unwrap_or(("", &text));
            Some((prefix.to_owned(), body.to_owned()))
        })
    }

    /// Before a write through the checked path: with `Apply::Now`, an edit made elsewhere a
    /// moment ago is followed, the file must be this note, unchanged since Splat read it, and
    /// the DM's unsaved words are saved first (`FileDraft::check_for_act`), so the act's write
    /// carries no typing.
    fn check_for_act(&mut self, note: Uuid, write: Apply) -> Result<(), ActFault> {
        if write == Apply::Now {
            self.core
                .check_for_act(note)
                .map_err(|refused| match refused {
                    Refused::Changed => ActFault::Changed,
                    Refused::Missing => ActFault::Missing,
                    Refused::OtherNote => ActFault::OtherNote,
                    Refused::Unreadable => ActFault::Unreadable,
                    Refused::NotSaved(error) => ActFault::TypingNotSaved(error),
                })?;
        }
        Ok(())
    }

    /// One path for all checked edits with Undo. `patch` gets the properties and the
    /// words, and returns both.
    fn apply_parts(
        &mut self,
        note: Uuid,
        write: Apply,
        history: EditHistory,
        patch: impl FnOnce(&str, &str) -> Option<(String, String)>,
    ) -> Result<NoteUndo, ActFault> {
        self.check_for_act(note, write)?;
        let (prefix, after) = patch(self.header(), &self.body).ok_or(ActFault::LineChanged)?;
        // Only an act that changed the properties puts them back.
        let properties = (prefix != self.header()).then(|| {
            let before = self.header().to_owned();
            self.propose_header(prefix);
            Box::new((before, self.header().to_owned()))
        });
        let act = match history {
            EditHistory::Reset => self.body.act(|body| {
                let _ = body.replace(after);
            }),
            EditHistory::Step => self.body.insert_act(after),
        };
        self.edited();
        // The act waits in the draft for the write that writes it: its own save below, or a
        // later one (`FileDraft::act_waits`).
        let write_of = self.core.act_waits(act.after());
        let undo = NoteUndo {
            path: self.path.as_path().into(),
            note,
            act,
            properties,
            bytes: Box::new(ActBytes { write: write_of }),
        };
        if write == Apply::WithTyping {
            return Ok(undo);
        }
        // The act's own write: `check_for_act` saved the DM's typing first.
        match self.save_as(Writer::Act) {
            Save::Published(_) => Ok(undo),
            _ => Err(ActFault::NotSaved(self.problem().unwrap_or_default(), undo)),
        }
    }

    /// The Undo of an act whose save wrote the file: the one Undo of a write
    /// (`FileDraft::undo_write`). It runs only while the file holds exactly the bytes that save
    /// wrote and the draft the words the act left, with nothing unsaved; then the file gets back
    /// exactly the bytes the save replaced, at once. Otherwise nothing changes: `Changed` when the
    /// file holds other bytes, `Missing` when it is gone, `LineChanged` when the words changed
    /// since (typed words not saved included). The words come back as an act's write: what comes
    /// back is its own record, and the save that failed is in the second value (the words are in
    /// the draft).
    pub fn undo_saved_act(
        &mut self,
        saved: &WriteUndo,
        act: &note_body::ActUndo,
    ) -> Result<(note_body::ActUndo, Option<String>), ActFault> {
        if !self.body.same_words(act.after()) {
            return Err(ActFault::LineChanged);
        }
        let (back, save) = self
            .core
            .undo_write(saved)
            .map_err(|refused| match refused {
                UndoRefused::Missing => ActFault::Missing,
                UndoRefused::Unreadable => ActFault::Unreadable,
                UndoRefused::Changed => ActFault::Changed,
                UndoRefused::Unsaved => ActFault::LineChanged,
            })?;
        let failed = save
            .published()
            .is_none()
            .then(|| self.problem().unwrap_or_default());
        Ok((back, failed))
    }

    /// A recorded act that replaces the note's words whole and saves at once, with no check of
    /// its own (its caller checked the file): the event-link update. The DM's unsaved words are
    /// saved first, as an ordinary save; when that save fails, nothing changes and its words come
    /// back. The Undo that comes back is the act's.
    fn write_act(&mut self, words: String) -> Result<(note_body::ActUndo, WriteUndo), String> {
        if self.unsaved() && self.save_as(Writer::Other).published().is_none() {
            return Err(self.problem().unwrap_or_default());
        }
        let act = self.body.act(|body| {
            let _ = body.replace(words);
        });
        self.edited();
        let wrote = self
            .save_as(Writer::Act)
            .published()
            .ok_or_else(|| self.problem().unwrap_or_default())?;
        let undo = WriteUndo::of(&wrote).ok_or("A note changed while it was written.")?;
        Ok((act, undo))
    }

    /// The rewards record the next rewards act continues: the one whose write waits, while the
    /// draft holds exactly its words; else the one written last, while the draft holds no
    /// unsaved words. Any other write or a read of the file ended it (`write_text`, `open`).
    fn rewards_now(&self) -> Option<&RewardsRecord> {
        self.core.record_now()
    }

    /// `Add rewards` (F7) for the session `note`, through the act's checks (`check_for_act`).
    /// `block` gets the note's words and gives the fight's block, or `None` when its place is
    /// gone. The file becomes [`rewards_file`] of the record's base and its live blocks with this
    /// one last; a note with no record starts one from the file as it is now. The value is where
    /// the new block starts in the words, and why the save failed when it did (the block then
    /// waits in the draft, and the next save writes it as this act).
    pub fn add_rewards(
        &mut self,
        note: Uuid,
        block: impl FnOnce(&str) -> Option<RewardsBlock>,
    ) -> Result<(usize, Option<String>), RewardsFault> {
        self.check_for_act(note, Apply::Now)?;
        let record = self
            .rewards_now()
            .cloned()
            .unwrap_or_else(|| RewardsRecord {
                // Unsaved words go with the act's write: the base holds them as a save writes them.
                // Words that are the file's keep its exact bytes.
                base: match self.file_text() {
                    Some(file) if self.holds_file() => file.to_owned(),
                    _ => normalise_line_endings(&self.text()).into_owned(),
                },
                live: Vec::new(),
            });
        let block = block(&self.body).ok_or(ActFault::LineChanged)?;
        let mut live = record.live;
        live.push(block);
        let (text, at) = rewards_file(&record.base, &live).map_err(RewardsFault::NotRead)?;
        self.write_rewards(
            text,
            RewardsRecord {
                base: record.base,
                live,
            },
        );
        Ok((at, self.save_notice()))
    }

    /// The Undo of `Add rewards` for the fight `id`: the file becomes [`rewards_file`] of the
    /// record without that block, so it is exactly the base once no block is left, in any
    /// order. It refuses with `LineChanged`, and changes nothing, when the record has no such
    /// block: another write of the file came between (typing, another act, a reload).
    pub fn undo_rewards(&mut self, note: Uuid, id: &str) -> Result<Option<String>, RewardsFault> {
        // Typing since the act ended its record: refused before anything is saved.
        if !self
            .rewards_now()
            .is_some_and(|record| record.live.iter().any(|block| block.id == id))
        {
            return Err(ActFault::LineChanged.into());
        }
        self.check_for_act(note, Apply::Now)?;
        let record = self
            .rewards_now()
            .filter(|record| record.live.iter().any(|block| block.id == id))
            .cloned()
            .ok_or(ActFault::LineChanged)?;
        let live: Vec<_> = record
            .live
            .into_iter()
            .filter(|block| block.id != id)
            .collect();
        let (text, _) = rewards_file(&record.base, &live).map_err(RewardsFault::NotRead)?;
        self.write_rewards(
            text,
            RewardsRecord {
                base: record.base,
                live,
            },
        );
        Ok(self.save_notice())
    }

    /// The one write of a rewards act: the draft takes `text` as an act whose Undo is the record
    /// (`NoteBody::rewards_act`), and the file gets exactly `text`, with `record` as its record
    /// once written.
    fn write_rewards(&mut self, text: String, record: RewardsRecord) {
        let (prefix, body) = split_note(&text).unwrap_or(("", &text));
        let (prefix, body) = (prefix.to_owned(), body.to_owned());
        self.body.rewards_act(&body);
        self.propose_header(prefix);
        self.edited();
        // The file gets exactly `text`, as this act, through the one write path: it waits until
        // the act's own save writes it (`FileDraft::wait`).
        self.core.wait(text, Writer::Record(Box::new(record)));
        drop(self.save_as(Writer::Act));
    }
}

/// What a note act says when its save failed and the fragment waits in the draft.
pub const NOT_SAVED: &str = "Notes not saved";

/// How a note act meets the DM's typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    /// An act of the session-cycle design: follow the disk, refuse while unsaved words meet a
    /// changed file, and save at once.
    Now,
    /// Today's plan acts, as they were: the change joins the draft as typed words do, and saves
    /// with them. A changed file then shows the note's conflict.
    WithTyping,
}

/// Why a note act did not change the note, or did not reach the file.
#[derive(Clone, Debug, PartialEq)]
pub enum ActFault {
    /// Splat holds unsaved words and the file changed on disk. Nothing was applied.
    Changed,
    /// The file is gone from the folder. Nothing was applied.
    Missing,
    /// The file now holds another note. Nothing was applied.
    OtherNote,
    /// The file's properties cannot be read, so it cannot be shown to be this note. Nothing
    /// was applied.
    Unreadable,
    /// The fragment's place is gone or changed. Nothing was applied.
    LineChanged,
    /// The act is in the draft and not in the file: the save failed with these words, or the
    /// file changed or went before the save. The note's own state says which. The Undo works.
    NotSaved(String, NoteUndo),
    /// The note's own write (`Draft::apply_own`) is in the draft and not in the file, for the
    /// same reasons. Ctrl+Z takes it back.
    KeptInDraft(String),
    /// The DM's unsaved words, saved first, were not saved: the save's words (empty when the file
    /// changed or went first). Nothing was applied.
    TypingNotSaved(String),
    /// Read back, the new words would not show the act's lines in their section (`shown_in`).
    /// Nothing was applied.
    NotShown(NotShown),
}

impl ActFault {
    /// Why a session's file could not be opened for an act (`Draft::open`): another session's
    /// file at its path, or no file.
    fn opening(error: &ReadError) -> Self {
        match error {
            ReadError::Other => Self::OtherNote,
            ReadError::Properties | ReadError::Inaccessible(_) => Self::Unreadable,
            ReadError::Missing(_) => Self::Missing,
        }
    }

    /// The words at the act's place.
    pub fn words(&self) -> &'static str {
        match self {
            Self::Changed => "The note changed on disk. Choose in the note first.",
            Self::Missing => "The note is gone from its folder.",
            Self::OtherNote => "The file now holds another note.",
            Self::Unreadable => "The note cannot be read.",
            Self::LineChanged => "That line changed on disk.",
            Self::NotSaved(..) | Self::KeptInDraft(_) | Self::TypingNotSaved(_) => NOT_SAVED,
            Self::NotShown(NotShown { in_code: true, .. }) => {
                "A code block in the note is not closed, so nothing was written."
            }
            Self::NotShown(_) => "The note would not show these lines, so nothing was written.",
        }
    }
}

/// An act's result, with the read-back fault its patch met (`shown_in`) in place of the
/// `LineChanged` that the patch's `None` gives: the one way an act says why it wrote nothing.
pub fn with_shown<T>(
    result: Result<T, ActFault>,
    not_shown: Option<NotShown>,
) -> Result<T, ActFault> {
    match (result, not_shown) {
        (Err(ActFault::LineChanged), Some(why)) => Err(ActFault::NotShown(why)),
        (result, _) => result,
    }
}

/// The Undo of one note act. It works while the note's words are the words that the act left,
/// with no time limit. Any other change of the words, in Splat or on disk, ends it, and so does
/// another note. The act's place owns it; nothing keeps it across a restart.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteUndo {
    /// The note's file. It follows a move of that note, never a copy.
    path: Box<Path>,
    /// The session the act was for.
    note: Uuid,
    /// The words the act took and left (`NoteBody::act` or `NoteBody::insert_act`).
    act: note_body::ActUndo,
    /// The properties before and after the act, when the act changed them. Boxed, as most
    /// acts change only words.
    properties: Option<Box<(String, String)>>,
    /// The file's bytes around the act (boxed: most of the record is words).
    bytes: Box<ActBytes>,
}

/// A note act's file bytes: the write that wrote the act, which the draft's write hands to it
/// (`ActWrite`). One state per act: it waits in the draft that made it (taken back from that
/// draft alone); then it is written, with the Undo of THAT write (taken back from the file,
/// exactly), or written together with other words (refused); a draft that ends first ends it.
#[derive(Clone, Debug, PartialEq)]
struct ActBytes {
    write: ActWrite,
}

/// Who writes a session note's file (`note_draft::Writer`): a rewards act leaves its record.
type Writer = splat_content_ui::note_draft::Writer<RewardsRecord>;

/// The rewards acts (F7) of one draft since its file last held `base`: the one owner of their
/// Undo. The file is [`rewards_file`]`(base, live)` after each of them.
#[derive(Clone, Debug)]
pub struct RewardsRecord {
    /// The file's exact bytes before the first of these acts.
    base: String,
    /// The blocks these acts put in and that stand, in the order of their acts.
    live: Vec<RewardsBlock>,
}

/// One rewards block that `Add rewards` wrote: the fight's Timeline ID and the block's lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardsBlock {
    pub id: String,
    pub block: String,
}

/// Why a rewards act wrote nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum RewardsFault {
    /// The act's checks refused it (`Draft::check_for_act`), or its block is gone.
    Act(ActFault),
    /// The note would not read the block as the fight's one block under the heading.
    NotRead(&'static str),
}

impl From<ActFault> for RewardsFault {
    fn from(fault: ActFault) -> Self {
        Self::Act(fault)
    }
}

impl NoteUndo {
    /// The words that the act left.
    pub fn after(&self) -> &str {
        self.act.after()
    }

    /// Whether the act's fragment is in the file. One whose save failed waits in the draft.
    pub fn written(&self) -> bool {
        matches!(self.bytes.write.written(), Some(Some(_)))
    }

    /// Whether this Undo still applies to the note in this draft.
    pub fn live(&self, draft: &Draft) -> bool {
        self.owns(draft)
            && draft.body.same_words(self.act.after())
            && self.left_properties(draft.header())
    }

    /// The record both the result and its Undo rely on. A pending act can
    /// leave only the draft that still holds it. A mixed write has no Undo.
    fn write_in(&self, draft: &Draft) -> Result<Option<&WriteUndo>, ActFault> {
        match self.bytes.write.written() {
            Some(Some(saved)) => Ok(Some(saved)),
            None if draft.holds_act(&self.bytes.write) => Ok(None),
            _ => Err(ActFault::LineChanged),
        }
    }

    /// The properties are the ones the act left, or the act did not change them.
    fn left_properties(&self, prefix: &str) -> bool {
        self.properties.as_ref().is_none_or(|properties| {
            normalise_line_endings(&properties.1) == normalise_line_endings(prefix)
        })
    }

    /// Whether the draft is the note that the act changed: its file and its ID.
    fn owns(&self, draft: &Draft) -> bool {
        *draft.path == *self.path && draft.note_id() == Some(self.note)
    }

    /// The folder scan followed this note, the one note with its ID, to a new file.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        if *self.path == *from {
            self.path = to.into();
        }
    }

    /// Put back the words from before the act. A fragment that waits in the draft that made it
    /// leaves that draft, with no look at the disk, as typed words would. A written one goes back
    /// only while the file holds exactly the bytes the write of the act wrote, and the file gets
    /// back exactly the bytes from before that write, at once (`Draft::undo_saved_act`). One
    /// written together with other words, or whose draft ended before a write, is refused: no
    /// record is the act's alone.
    pub fn undo(&self, draft: &mut Draft) -> Result<(), ActFault> {
        if !self.owns(draft) {
            return Err(ActFault::OtherNote);
        }
        let back = |prefix: &str, words: &str| {
            (words == self.act.after() && self.left_properties(prefix)).then(|| {
                let prefix = self
                    .properties
                    .as_ref()
                    .map_or(prefix, |properties| &properties.0);
                (prefix.to_owned(), self.act.before().to_owned())
            })
        };
        if let Some(saved) = self.write_in(draft)? {
            // The act's Undo is an act's write too; nothing keeps an Undo of it.
            // The act's words and properties are still the ones it left.
            back(draft.header(), &draft.body).ok_or(ActFault::LineChanged)?;
            let properties = self
                .properties
                .as_ref()
                .map(|properties| Box::new((properties.1.clone(), properties.0.clone())));
            return match draft.undo_saved_act(saved, &self.act) {
                Ok((_, None)) => Ok(()),
                // The words are back in the draft; only the save failed.
                Ok((act, Some(error))) => {
                    let write = draft.act_waits(act.after());
                    Err(ActFault::NotSaved(
                        error,
                        NoteUndo {
                            path: self.path.clone(),
                            note: self.note,
                            act,
                            properties,
                            bytes: Box::new(ActBytes { write }),
                        },
                    ))
                }
                // Other bytes in the file: the draft meets them as an act would (it follows the
                // file while it holds no unsaved words), and nothing is written.
                Err(ActFault::Changed) => {
                    draft.follow_disk();
                    Err(if draft.unsaved() {
                        ActFault::Changed
                    } else {
                        ActFault::LineChanged
                    })
                }
                Err(fault) => Err(fault),
            };
        }
        let (prefix, _) = back(draft.header(), &draft.body).ok_or(ActFault::LineChanged)?;
        if !draft.body.undo_act(&self.act) {
            return Err(ActFault::LineChanged);
        }
        draft.propose_header(prefix);
        draft.edited();
        Ok(())
    }
}

/// Where `Add rewards` puts a new block (F7): the section under this heading (`section`). A
/// block found under another heading counts too.
pub const REWARDS: &str = "Loot and rewards";
/// The heading `Add rewards` writes when the note has no `Loot and rewards` section.
pub const REWARDS_HEADING: &str = "## Loot and rewards";

/// A note as the rewards record reads it: its real Markdown blocks, read once by [`outline`].
/// Text in a code fence is never a heading and never a block. A block inside a callout or a
/// quote is a block, as the DM sees it.
struct Outline<'a> {
    /// Each rewards block, in the note's order.
    blocks: Vec<Block<'a>>,
    /// Each code block, with its fences.
    code: Vec<std::ops::Range<usize>>,
}

/// An award or an item for review starts with a Timeline reference,
/// `- [[Timeline#^t-…|Name]]`, with the items under it.
struct Block<'a> {
    id: &'a str,
    /// Byte range of the whole item, to the line end of its last line. A blank line after it
    /// is not its own.
    range: std::ops::Range<usize>,
    /// The words of its first item under it that start with `XP`.
    xp: Option<&'a str>,
    loot: Vec<&'a str>,
    review: bool,
}

/// The words after a link can be a story or an edited award title.
fn reference(words: &str) -> Option<(&str, bool)> {
    let (link, tail) = words.strip_prefix("[[Timeline#^")?.split_once("]]")?;
    Some((link.split('|').next()?.trim(), tail.trim().is_empty()))
}

/// The one reading of a note's structure for the rewards record (F7): insertion, `In notes`,
/// the XP choice and Undo all ask it.
fn outline(text: &str) -> Outline<'_> {
    use pulldown_cmark::{Event, Options, Tag, TagEnd};
    /// A list item being read: its range, where its words start, and its `XP` item.
    struct Open<'a> {
        range: std::ops::Range<usize>,
        words: Option<usize>,
        xp: Option<&'a str>,
        loot: Vec<&'a str>,
    }
    let line_at = |at: usize| text[at..].lines().next().unwrap_or("").trim();
    let mut out = Outline {
        blocks: Vec::new(),
        code: Vec::new(),
    };
    let mut items: Vec<Open> = Vec::new();
    let rewards = section(text, REWARDS);
    let options = Options::ENABLE_TABLES | Options::ENABLE_WIKILINKS;
    for (event, range) in splat_content::markdown_events::offset_events(text, options) {
        match event {
            Event::Start(Tag::Item) => items.push(Open {
                range,
                words: None,
                xp: None,
                loot: Vec::new(),
            }),
            Event::Start(Tag::Paragraph) => {}
            Event::Start(Tag::CodeBlock(_)) => out.code.push(range),
            Event::End(TagEnd::Item) => {
                let Some(item) = items.pop() else {
                    continue;
                };
                let words = item.words.map_or("", line_at);
                if let Some(parent) = items.last_mut() {
                    if parent.xp.is_none() && (words == "XP" || words.starts_with("XP ")) {
                        parent.xp = Some(words);
                    } else {
                        parent.loot.push(words);
                    }
                }
                // A nested story and moved loot have the same Markdown shape.
                // Show that item for review, without inferring an XP preference.
                let under_rewards = rewards
                    .as_ref()
                    .is_some_and(|section| section.words.contains(&item.range.start));
                if let Some((id, bare)) = reference(words)
                    && (item.xp.is_some() || !item.loot.is_empty() || (bare && under_rewards))
                {
                    let end = item.range.start + text[item.range.clone()].trim_end().len();
                    let end = text[end..].find('\n').map_or(text.len(), |n| end + n + 1);
                    out.blocks.push(Block {
                        id,
                        range: item.range.start..end,
                        xp: item.xp,
                        review: !under_rewards && item.xp.is_none(),
                        loot: item.loot,
                    });
                }
            }
            _ => {
                if let Some(item) = items.last_mut() {
                    item.words.get_or_insert(range.start);
                }
            }
        }
    }
    // An item ends after the items inside it.
    out.blocks.sort_by_key(|block| block.range.start);
    out
}

/// The saved words, shared by the editor and the folder index. Do not
/// normalize XP totals: a hand-written award must stay visible as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedRewards {
    pub review: bool,
    pub xp: Option<String>,
    pub loot: Vec<String>,
}

type ListedLoot = std::collections::BTreeMap<String, std::sync::Arc<RecordedRewards>>;

fn listed_loot(text: &str) -> ListedLoot {
    listed_blocks(outline(text).blocks)
}

fn listed_blocks(blocks: Vec<Block<'_>>) -> ListedLoot {
    let mut listed = ListedLoot::new();
    for block in blocks {
        if block.review && listed.contains_key(block.id) {
            continue;
        }
        listed.insert(
            block.id.to_owned(),
            std::sync::Arc::new(RecordedRewards {
                review: block.review,
                xp: block.xp.map(str::to_owned),
                loot: block.loot.into_iter().map(str::to_owned).collect(),
            }),
        );
    }
    listed
}

/// Each Timeline ID that a rewards block of the note starts with: the fights whose rewards
/// are in the note, wherever the block is.
pub fn listed_references(text: &str) -> std::collections::BTreeSet<String> {
    outline(text)
        .blocks
        .iter()
        .map(|block| block.id.to_owned())
        .collect()
}

/// Whether the next rewards block gets an XP line, from the newest block that Splat can read
/// when adding it from the plan. `notes` are the session notes in order: this one first, then each
/// earlier one, newest first; `None` is a note that cannot be read. A note with no block is
/// passed. An unreadable note stops the search in its place: what it holds is not known, and an
/// older block is never used in its stead. `None` when nothing is known. `fight` says which
/// Timeline IDs are fights; a block for another event is not a rewards block.
pub fn rewards_with_xp<'a>(
    notes: impl IntoIterator<Item = Option<&'a str>>,
    fight: &dyn Fn(&str) -> bool,
) -> Option<bool> {
    for note in notes {
        if let Some(block) = outline(note?)
            .blocks
            .iter()
            .rfind(|block| !block.review && fight(block.id))
        {
            return Some(block.xp.is_some());
        }
    }
    None
}

/// The words of the session notes before `session`, newest first, read now from `folder`, for
/// [`rewards_with_xp`]. A note that cannot be read keeps its place as `None`. A file of the
/// folder's one scan, subfolders too, that claims a session but whose properties cannot be
/// read, or that cannot be read at all, has no known place: it could be the newest, so it
/// stands first. `None` alone when `session` is not in the folder.
pub fn earlier_notes(folder: &Path, session: Uuid) -> Vec<Option<String>> {
    earlier_from(folder, session, &list_notes(folder))
}

fn earlier_from(folder: &Path, session: Uuid, notes: &[Note]) -> Vec<Option<String>> {
    let Some(at) = notes.iter().position(|note| note.id == session) else {
        return vec![None];
    };
    let unplaced = note_paths(folder)
        .iter()
        .any(|path| unread(path))
        .then_some(None);
    unplaced
        .into_iter()
        .chain(notes[at + 1..].iter().map(|note| {
            fs::read_to_string(&note.path)
                .ok()
                .map(|text| body_of(&text).to_owned())
        }))
        .collect()
}

/// The session's XP as the note stands: the first number of each block's XP line, and how many
/// blocks it sums. Splat stores no total.
pub fn xp_in_note(text: &str, fight: &dyn Fn(&str) -> bool) -> (u64, usize) {
    outline(text)
        .blocks
        .iter()
        .filter(|block| fight(block.id))
        .filter_map(|block| first_number(block.xp?))
        .fold((0, 0), |(sum, count), xp| {
            (sum.saturating_add(xp), count + 1)
        })
}

/// Why `Add rewards` wrote nothing: the block would be in a code block that is not closed.
pub const REWARDS_IN_CODE: &str =
    "A code block in the note is not closed, so nothing was written. Close it, then add rewards.";
/// Why `Add rewards` wrote nothing, when no other reason is known.
pub const REWARDS_NOT_READ: &str =
    "The note would not show these rewards as a list, so nothing was written.";

/// Put a block for the fight `id` at the end of the `Loot and rewards` section (`section`),
/// after its last line, or add that heading at the end of the note. `block` is whole lines, each ending in `\n`.
/// The new words are read again first: unless they hold exactly this block, as the act's
/// one block for the fight, under that heading, nothing is written and the reason is given.
fn add_rewards(text: &str, id: &str, block: &str) -> Result<(String, usize), &'static str> {
    let (at, lead) = match section(text, REWARDS) {
        Some(found) => {
            let start = found.words.start;
            let words = text[found.words].trim_end().len();
            let under_heading = words == 0;
            // After the line end of its last line, which can be the file's last, with none.
            let at = start + words;
            let at = if under_heading {
                at
            } else {
                text[at..].find('\n').map_or(text.len(), |n| at + n + 1)
            };
            let end = if text[..at].ends_with('\n') { "" } else { "\n" };
            // A blank line between the heading and its first block.
            let blank = if under_heading { "\n" } else { "" };
            (at, format!("{end}{blank}"))
        }
        None => {
            let gap = if text.is_empty() || text.ends_with("\n\n") {
                ""
            } else if text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            (text.len(), format!("{gap}{REWARDS_HEADING}\n\n"))
        }
    };
    let after = format!("{}{lead}{block}{}", &text[..at], &text[at..]);
    let block_at = at + lead.len();
    let read = outline(&after);
    let mut matching = read
        .blocks
        .iter()
        .filter(|found| !found.review && found.id == id);
    let ours = matching
        .next()
        .is_some_and(|found| found.range == (block_at..block_at + block.len()))
        && matching.next().is_none();
    // Read back: the block's span stands in the section, outside a code block (`inserted_in`).
    match inserted_in(&after, REWARDS, block_at..block_at + block.len()) {
        Err(NotShown { in_code: true, .. }) => return Err(REWARDS_IN_CODE),
        Err(_) => return Err(REWARDS_NOT_READ),
        Ok(()) if !ours => return Err(REWARDS_NOT_READ),
        Ok(()) => {}
    }
    Ok((after, block_at))
}

/// The note's file while a record of rewards acts holds (`Draft::add_rewards`,
/// `Draft::undo_rewards`): `base`, the file's exact bytes before the first act, with each live
/// block put in by [`add_rewards`], in order; and where the last block starts in the words (after
/// the properties). Exactly `base`'s bytes when no block is live. No byte is searched for or
/// taken out: Undo in any order writes what this gives.
pub fn rewards_file(base: &str, live: &[RewardsBlock]) -> Result<(String, usize), &'static str> {
    if live.is_empty() {
        return Ok((base.to_owned(), 0));
    }
    let text = normalise_line_endings(base);
    let (prefix, body) = split_note(&text).unwrap_or(("", &text));
    let (mut body, mut at) = (body.to_owned(), 0);
    for one in live {
        (body, at) = add_rewards(&body, &one.id, &one.block)?;
    }
    Ok((format!("{prefix}{body}"), at))
}

/// Whether the note's words hold `written` as `Add rewards` left it: the one block with its
/// fight's ID is exactly its lines, from the start of its first line to the end of its last (a
/// quote mark or an indent before it makes them differ), and no item, also after a blank line,
/// joined it. Its result shows while it does.
pub fn rewards_stand(text: &str, written: &RewardsBlock) -> bool {
    let found = outline(text);
    let mut matching = found
        .blocks
        .iter()
        .filter(|block| !block.review && block.id == written.id);
    let Some(block) = matching.next() else {
        return false;
    };
    let line = text[..block.range.start].rfind('\n').map_or(0, |n| n + 1);
    matching.next().is_none() && text[line..block.range.end] == written.block
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]

    /// Round 30 B7d: a note's failed save says plain words from the error's kind, one sentence
    /// each, ending with a full stop, never the system's words; the draft's own write uses it.
    #[test]
    fn a_failed_note_save_says_plain_words_from_the_error_kind() {
        use std::io::ErrorKind;
        let permission = "Not saved. No permission to save. Give your user account permission to change the file and its folder.";
        for (kind, words) in [
            (
                ErrorKind::StorageFull,
                "Not saved. Disk is full. Free some space on the disk, then try again.",
            ),
            (ErrorKind::PermissionDenied, permission),
            (
                ErrorKind::ReadOnlyFilesystem,
                "Not saved. Disk is read-only. Make the disk writable, or move the campaign to a disk you can write to.",
            ),
            (
                ErrorKind::Interrupted,
                "Not saved. File cannot be saved. Check that the disk that holds it is connected, then try again. (The system said: Raw words.)",
            ),
        ] {
            let said = not_saved(&std::io::Error::new(kind, "raw words (os error 99)"));
            // The whole sentence: an unknown kind keeps the system's words, last and in
            // brackets; no kind shows the error number.
            assert_eq!(said, words, "{kind:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Session 1.md");
        fs::write(&path, "---\nsession_id: 1\n---\n# One\n").unwrap();
        let mut draft = Draft::without_id(&path).unwrap();
        draft.failing_write = Some(28);
        draft.body.own(|body| body.push_str("More words.\n"));
        draft.edited();
        draft.save();
        assert_eq!(
            draft.state,
            DraftState::Failed(splat_content_ui::note_draft::Failure::Write(
                "Not saved. Disk is full. Free some space on the disk, then try again.".into()
            ))
        );
        draft.failing_write = None;
        fs::write(&path, [0xff]).unwrap();
        draft.save();
        let read_error = draft.save_notice().unwrap();
        fs::remove_file(&path).unwrap();
        draft.save();
        assert_eq!(
            (read_error.contains("UTF-8"), draft.state.is_missing()),
            (true, true),
            "a read error is not a missing note"
        );
    }
    use super::*;

    /// F7: a block goes at the end of `## Loot and rewards`, or under that heading added at the
    /// end. The file is the record's base with its live blocks put in (`rewards_file`), so Undo
    /// in any order is exact, and the last one puts back the base's bytes, line endings too.
    #[test]
    fn a_rewards_block_and_its_undo_are_exact_fragments() {
        let a = "- [[Timeline#^t-a|Bridge]]\n  - XP 200 for 1 at 0 HP\n  - 30 gp\n";
        let b = "- [[Timeline#^t-b|Shrine]]\n  - Iron key\n";
        let c = "- [[Timeline#^t-c|Salt path]]\n  - A wax seal\n";
        let block = |id: &str, lines: &str| RewardsBlock {
            id: id.to_owned(),
            block: lines.to_owned(),
        };
        let (ra, rb, rc) = (block("t-a", a), block("t-b", b), block("t-c", c));
        let template =
            "# Session 2\n\n## What happened\n\n## Loot and rewards\n\n## Open threads\n\n";
        let (one, at) = rewards_file(template, std::slice::from_ref(&ra)).unwrap();
        assert_eq!(
            one,
            "# Session 2\n\n## What happened\n\n## Loot and rewards\n\n- [[Timeline#^t-a|Bridge]]\n  - XP 200 for 1 at 0 HP\n  - 30 gp\n\n## Open threads\n\n"
        );
        assert_eq!(&one[at..at + a.len()], a);
        // A heading in lower case is the same heading: the block goes under it, and no second
        // heading is added.
        let lower = template.replace("## Loot and rewards", "## loot and rewards");
        let (under_lower, _) = rewards_file(&lower, std::slice::from_ref(&ra)).unwrap();
        assert_eq!(
            under_lower,
            one.replace("## Loot and rewards", "## loot and rewards"),
            "the rewards go under the lower-case heading"
        );
        // The next block follows the first.
        let (two, at) = rewards_file(template, &[ra.clone(), rb.clone()]).unwrap();
        assert!(two.contains(&format!("\n\n{a}{b}\n## Open threads")));
        assert_eq!(&two[at..at + b.len()], b);
        // A block that the DM changed, or typed under, no longer stands as the act left it.
        assert!(rewards_stand(&one, &ra));
        assert!(!rewards_stand(&one.replace("30 gp", "40 gp"), &ra));
        assert!(!rewards_stand(
            &one.replace("  - 30 gp\n", "  - 30 gp\n  - A signet ring\n"),
            &ra
        ));
        // With no heading, the heading is added at the end, also to a note with no line end at
        // its end; a heading that is the note's last line, or a last line with no end, too.
        for note in [
            "# Session 3\n\nWords.\n",
            "# Session 3\n\nWords.",
            "",
            "# S\n\n",
        ] {
            let (with, _) = rewards_file(note, std::slice::from_ref(&ra)).unwrap();
            assert!(
                with.ends_with(&format!("{REWARDS_HEADING}\n\n{a}")),
                "{with:?}"
            );
        }
        for note in [
            "# S\n\n## Loot and rewards",
            "# S\n\n## Loot and rewards\n\nTyped",
        ] {
            let (with, _) = rewards_file(note, std::slice::from_ref(&ra)).unwrap();
            assert!(with.ends_with(&format!("\n{a}")), "{with:?}");
        }
        // No block live: exactly the base's bytes, `\r\n` too; with a block, `\n` only.
        let crlf = template.replace('\n', "\r\n");
        assert_eq!(
            rewards_file(&crlf, &[]).unwrap().0,
            crlf,
            "no block live: the base's exact bytes"
        );
        assert!(
            !rewards_file(&crlf, std::slice::from_ref(&rb))
                .unwrap()
                .0
                .contains('\r')
        );
        // Ordinary links and story bullets leave the award available. A moved
        // award with a child still counts, even with no XP.
        let story = "Words [[Timeline#^t-c|C]]\n## What happened\n- [[Timeline#^t-d]]\n- [[Timeline#^t-a|A]] the captain escaped\n";
        let added = rewards_file(story, std::slice::from_ref(&ra)).unwrap().0;
        assert_eq!(
            (listed_references(&format!("{story}{b}")), added),
            (
                ["t-b".to_owned()].into(),
                format!("{story}\n{REWARDS_HEADING}\n\n{a}")
            ),
            "only a reward block counts, and adding one keeps the story"
        );
        let nested = "## What happened\n- [[Timeline#^t-a|Bridge]]\n  - the captain escaped\n";
        assert!(listed_loot(nested)["t-a"].review, "review a nested story");
        assert!(listed_loot(b)["t-b"].review, "review a moved key");
        assert_eq!(
            rewards_with_xp([Some(nested), Some(a)], &|_| true),
            Some(true),
            "stories do not set the XP default"
        );
        let added = rewards_file(nested, std::slice::from_ref(&ra)).unwrap().0;
        assert_eq!(
            added,
            format!("{nested}\n{REWARDS_HEADING}\n\n{a}"),
            "keep the nested story when adding the actual award"
        );
        let renamed = added.replace("|Bridge]]\n  - XP", "|Bridge]] shared equally\n  - XP");
        assert!(
            rewards_file(&renamed, std::slice::from_ref(&ra)).is_err(),
            "an edited award title prevents a duplicate"
        );
        // Text in a code fence is never a heading and never a block.
        let fenced =
            "# Session\n\n```markdown\n## Loot and rewards\n```\n\n## Open threads\n\nKeep this.\n";
        let (with, _) = rewards_file(fenced, std::slice::from_ref(&ra)).unwrap();
        assert!(
            with.ends_with(&format!("\n{REWARDS_HEADING}\n\n{a}")),
            "a fenced heading is not the section: {with:?}"
        );
        assert!(
            listed_references(&format!("```markdown\n{a}```\n")).is_empty(),
            "a code example is not a block"
        );
        // A block that the DM moved into a callout is still the fight's block.
        let callout = format!(
            "> [!note] Rewards\n>{}",
            a.lines().map(|l| format!(" {l}\n>")).collect::<String>()
        );
        assert!(listed_references(&callout).contains("t-a"), "{callout:?}");
        // An item that the DM typed under the block after a blank line is the block's, as
        // CommonMark reads it: the block no longer stands.
        let (alone, _) = rewards_file("# Session\n", std::slice::from_ref(&ra)).unwrap();
        assert!(!rewards_stand(
            &format!("{alone}\n  - Varra's signet ring\n"),
            &ra
        ));
        // The bytes from the start of the block's first line to the end of its last line: a
        // quote mark or an indent before a one-line block makes them differ.
        let single = block("t-a", "- [[Timeline#^t-a|Bridge]]\n");
        for moved in [
            format!("> {}## Keep this heading\nKeep this.\n", single.block),
            format!("- Parent\n  {}\nKeep this.\n", single.block),
        ] {
            assert!(!rewards_stand(&moved, &single), "{moved:?}");
        }
        // The act reads its new words again: a block that would not be the fight's block under
        // the heading is refused, with the reason when it is known.
        for (note, why) in [
            ("# Session\n\n```\nunfinished example\n", REWARDS_IN_CODE),
            ("## Loot and rewards\n\n~~~\nopen\n", REWARDS_IN_CODE),
            (
                "## What happened\n\n```\nopen\n\n## Loot and rewards\n",
                REWARDS_IN_CODE,
            ),
            ("# Session\n\n<!-- a draft\n", REWARDS_NOT_READ),
        ] {
            assert_eq!(
                rewards_file(note, std::slice::from_ref(&ra)),
                Err(why),
                "{note:?}"
            );
        }

        // Through the draft, each order of Undo, the whole file compared: with the heading,
        // without it, and with the heading right before the next heading; on `\n` and `\r\n`.
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(
            dir.path(),
            &NewNote {
                number: 2,
                title: "",
                date: "2026-11-01",
                campaign: "Marches",
                template,
            },
        )
        .unwrap();
        let head = fs::read_to_string(&note.path).unwrap();
        assert!(head.ends_with(template));
        let head = &head[..head.len() - template.len()];
        let compact = template.replace(
            "## Loot and rewards\n\n## Open threads",
            "## Loot and rewards\n## Open threads",
        );
        enum Step<'s> {
            Add(&'s RewardsBlock),
            Undo(&'s RewardsBlock),
        }
        use Step::{Add, Undo};
        let orders: [&[Step]; 3] = [
            &[Add(&ra), Add(&rb), Undo(&ra), Undo(&rb)],
            &[Add(&ra), Add(&rb), Undo(&rb), Undo(&ra)],
            &[
                Add(&ra),
                Add(&rb),
                Undo(&ra),
                Add(&rc),
                Undo(&rc),
                Undo(&rb),
            ],
        ];
        let open = |text: &str| {
            fs::write(&note.path, text).unwrap();
            Draft::open(&note.path, note.id).unwrap()
        };
        let read = || fs::read_to_string(&note.path).unwrap();
        let current = format!("{head}{template}");
        let mut typing = open(&current);
        typing.body.own(|body| body.push_str("A kite landed.\n"));
        typing.edited();
        let typed = typing.text();
        typing.add_rewards(note.id, |_| Some(ra.clone())).unwrap();
        typing.save(); // Nothing waits for autosave.
        assert!(read().contains("A kite landed."));
        assert_eq!(typing.undo_rewards(note.id, &ra.id), Ok(None));
        assert_eq!(read(), typed);
        for how in [Apply::WithTyping, Apply::Now] {
            let mut draft = open(&current);
            draft.add_rewards(note.id, |_| Some(ra.clone())).unwrap();
            draft
                .apply_own(note.id, how, |body| Some(format!("{body}A reed bent.\n")))
                .unwrap();
            let disk = read();
            let mine = draft.text();
            assert!(mine.ends_with("A reed bent.\n"));
            assert!(draft.undo_rewards(note.id, &ra.id).is_err());
            assert_eq!(draft.text(), mine);
            assert_eq!(read(), disk);
            draft.save();
            assert_eq!(read(), mine);
            let mut reopened = Draft::open(&note.path, note.id).unwrap();
            assert!(reopened.undo_rewards(note.id, &ra.id).is_err());
            assert_eq!(read(), mine);
        }
        // A reverted edit leaves the same words on disk and in the draft.
        let original = format!("{head}{template}").replace('\n', "\r\n");
        let mut reverted = open(&original);
        reverted.body.own(|body| body.push_str("Reed."));
        reverted.edited();
        reverted.body.undo().unwrap();
        reverted.edited();
        assert_eq!(
            normalise_line_endings(&original),
            normalise_line_endings(&reverted.text())
        );
        reverted.add_rewards(note.id, |_| Some(ra.clone())).unwrap();
        assert_eq!(reverted.undo_rewards(note.id, &ra.id), Ok(None));
        assert_eq!(
            read(),
            original,
            "Undo restores unchanged original line endings"
        );
        for body in [template, "# Fen watch\n", compact.as_str()] {
            for ending in ["\n", "\r\n"] {
                let original = format!("{head}{body}").replace('\n', ending);
                for (number, order) in orders.iter().enumerate() {
                    // The model: the blocks that stand, in the order of their Adds. After each
                    // step the file is the original with them put in, and with none, the
                    // original's bytes.
                    let mut model: Vec<RewardsBlock> = Vec::new();
                    let mut draft = open(&original);
                    for (at, step) in order.iter().enumerate() {
                        match step {
                            Add(one) => {
                                let made = draft.add_rewards(note.id, |_| Some((*one).clone()));
                                assert!(matches!(made, Ok((_, None))), "{made:?}");
                                model.push((*one).clone());
                            }
                            Undo(one) => {
                                assert_eq!(draft.undo_rewards(note.id, &one.id), Ok(None));
                                model.retain(|block| block.id != one.id);
                            }
                        }
                        let expected = rewards_file(&original, &model).unwrap().0;
                        assert_eq!(
                            read(),
                            expected,
                            "order {number}, step {at}, {body:?}, {ending:?}"
                        );
                    }
                    assert_eq!(read(), original, "order {number}, {body:?}, {ending:?}");
                    assert_eq!(draft.file_text(), Some(original.as_str()));
                }
                // A typed and saved letter, or another act, ends the record: both Undos refuse,
                // and no byte changes.
                type Between = fn(&mut Draft, Uuid);
                let cases: [(&str, Between); 3] = [
                    ("typed and saved", |draft, _| {
                        draft.body.own(|words| words.push_str("x"));
                        draft.edited();
                        draft.save();
                    }),
                    ("another act", |draft, id| {
                        let words = draft.body.as_str().replace("# ", "# The ");
                        assert!(draft.apply(id, Apply::Now, |_| Some(words)).is_ok());
                    }),
                    ("an event-link update", |draft, _| {
                        let words = format!("{}Following.\n", draft.body.as_str());
                        assert!(
                            draft
                                .write_act(words)
                                .unwrap()
                                .0
                                .after()
                                .ends_with("Following.\n")
                        );
                    }),
                ];
                for (what, between) in cases {
                    let mut draft = open(&original);
                    for one in [&ra, &rb] {
                        draft.add_rewards(note.id, |_| Some(one.clone())).unwrap();
                    }
                    between(&mut draft, note.id);
                    let after = read();
                    assert_ne!(after, original, "{what}");
                    for one in [&ra, &rb] {
                        assert_eq!(
                            draft.undo_rewards(note.id, &one.id),
                            Err(RewardsFault::Act(ActFault::LineChanged)),
                            "{what}"
                        );
                        assert_eq!(read(), after, "{what}");
                    }
                    // A new rewards act starts a new record from the file as it is now.
                    draft.add_rewards(note.id, |_| Some(rc.clone())).unwrap();
                    assert_eq!(draft.undo_rewards(note.id, &rc.id), Ok(None));
                    assert_eq!(read(), after, "{what}");
                }
                // An Add whose write failed is written as that act by the retry: its Undo then
                // puts back the exact bytes. One taken back while it waits is too.
                for undo_first in [false, true] {
                    let mut draft = open(&original);
                    draft.failing_write = Some(28);
                    let made = draft.add_rewards(note.id, |_| Some(ra.clone()));
                    assert!(matches!(made, Ok((_, Some(_)))), "{made:?}");
                    assert_eq!(read(), original);
                    if undo_first {
                        assert!(matches!(draft.undo_rewards(note.id, &ra.id), Ok(Some(_))));
                    }
                    draft.failing_write = None;
                    draft.save();
                    assert!(!draft.unsaved());
                    assert_eq!(read().contains(a), !undo_first);
                    if !undo_first {
                        assert_eq!(
                            draft.undo_rewards(note.id, &ra.id),
                            Ok(None),
                            "the retry wrote the Add as its act"
                        );
                    }
                    assert_eq!(read(), original, "a retry is the act's write");
                }
            }
        }
    }

    /// F7: the default before the DM chooses. The newest block that Splat can read says whether the next one
    /// has XP; an unreadable note stops the search in its place.
    #[test]
    fn the_newest_rewards_block_says_whether_the_next_has_xp() {
        let fight = |id: &str| id != "t-rest";
        let with = "## Loot and rewards\n\n- [[Timeline#^t-1|One]]\n  - XP 1,250 for 3 at 0 HP · 250 each for 5\n";
        let without = "## Loot and rewards\n\n- [[Timeline#^t-2|Two]]\n  - 30 gp\n";
        let rest = "- [[Timeline#^t-rest|Short rest]]\n";
        let read = |notes: &[Option<&str>]| rewards_with_xp(notes.iter().copied(), &fight);
        assert_eq!(read(&[Some(with)]), Some(true));
        let adjusted = with.replace("1,250 for 3 at 0 HP · 250 each for 5", "900 by agreement");
        let story = "- [[Timeline#^t-3|Three]] the captain escaped";
        assert_eq!(
            (
                listed_loot(&adjusted)["t-1"].xp.as_deref(),
                read(&[Some(story), Some(with)]),
            ),
            (Some("XP 900 by agreement"), Some(true)),
            "keep a manual XP-only award and skip the narrative when choosing the next one"
        );
        assert_eq!(read(&[Some(""), Some(without), Some(with)]), Some(false));
        // The last block of a note is its newest; an event's line is not a block.
        assert_eq!(read(&[Some(&format!("{without}{with}{rest}"))]), Some(true));
        assert_eq!(read(&[Some(rest), Some(without)]), Some(false));
        // Nothing found, or an unreadable note before any block: not known.
        assert_eq!(read(&[Some(""), Some(rest)]), None);
        assert_eq!(read(&[Some(""), None, Some(with)]), None);
        // The sum reads the first number of each block's XP line, as the note stands.
        let two = format!(
            "{with}- [[Timeline#^t-3|Three]]\n  - XP 400 for 2 at 0 HP · 1 still stood (XP 200)\n{rest}"
        );
        assert_eq!(xp_in_note(&two, &fight), (1650, 2));
        assert_eq!(xp_in_note(without, &fight), (0, 0));

        // The notes in their order, read now: this one is not among them; one that cannot be
        // read keeps its place, and one whose place is not known stands first.
        let dir = tempfile::tempdir().unwrap();
        let note = |number: u32, body: &str| {
            create_note(
                dir.path(),
                &NewNote {
                    number,
                    title: "",
                    date: "2026-11-01",
                    campaign: "Marches",
                    template: body,
                },
            )
            .unwrap()
        };
        note(1, with);
        let second = note(2, "");
        note(3, without);
        let fourth = note(4, "");
        let found = earlier_notes(dir.path(), fourth.id);
        assert_eq!(found.len(), 3);
        assert_eq!(
            rewards_with_xp(found.iter().map(Option::as_deref), &fight),
            Some(false)
        );
        assert!(found.iter().all(Option::is_some));
        assert_eq!(
            rewards_with_xp(
                earlier_notes(dir.path(), second.id)
                    .iter()
                    .map(Option::as_deref),
                &fight
            ),
            Some(true)
        );
        fs::write(dir.path().join("Broken.md"), "---\nsession_id: [\n---\n").unwrap();
        let found = earlier_notes(dir.path(), fourth.id);
        assert_eq!(found[0], None);
        assert_eq!(
            rewards_with_xp(found.iter().map(Option::as_deref), &fight),
            None
        );
        // Also in a subfolder of the folder's one scan.
        fs::remove_file(dir.path().join("Broken.md")).unwrap();
        fs::create_dir(dir.path().join("Archive")).unwrap();
        fs::write(
            dir.path().join("Archive/Session 2.md"),
            "---\nsession_id: [\n---\n",
        )
        .unwrap();
        let found = earlier_notes(dir.path(), fourth.id);
        assert_eq!(found[0], None);
        assert_eq!(
            rewards_with_xp(found.iter().map(Option::as_deref), &fight),
            None,
            "a session with unreadable properties stops the search in a subfolder too"
        );
        assert_eq!(earlier_notes(dir.path(), Uuid::nil()), [None]);
    }

    #[test]
    fn integrity_d10_new_notes_and_templates_refuse_a_gone_folder() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("Gone");
        assert!(create_note(&gone, &new_note(1, "", "Words")).is_err());
        assert!(create_template(&gone, "Notes", "Words").is_err());
        assert!(!gone.exists());
        // Round 30 B7e: a new template the disk refuses says plain words, never the system's,
        // and leaves no file.
        FAILING_WRITES.with(|code| code.set(Some(28)));
        let refused = create_template(dir.path(), "Notes", "Words").unwrap_err();
        FAILING_WRITES.with(|code| code.set(None));
        assert_eq!(
            refused,
            "Not created. Disk is full. Free some space on the disk, then try again."
        );
        assert!(!dir.path().join(TEMPLATES).join("Notes.md").exists());
    }

    #[test]
    fn integrity_d14_save_again_keeps_an_arriving_file() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Before")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        fs::remove_file(&note.path).unwrap();
        let _ = draft.body.own(|body| body.replace("My draft"));
        draft.edited();
        draft.save();
        fs::write(&note.path, "DM's restored file").unwrap();
        draft.save_again();
        assert!(draft.unsaved());
        assert_eq!(
            fs::read_to_string(&note.path).unwrap(),
            "DM's restored file"
        );
        // Review of PR 255, item 1: through Discard, a failed creation, Undo and a retry, the
        // arriving file keeps its bytes and the draft keeps its identity until a file is made.
        let note = create_note(dir.path(), &new_note(2, "", "Before")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        fs::remove_file(&note.path).unwrap();
        let _ = draft.body.own(|body| body.replace("My draft"));
        draft.edited();
        draft.save();
        assert_eq!(draft.state, DraftState::MISSING);
        let identity = draft.header().to_owned();
        draft.discard();
        fs::write(&note.path, "Arrived outside").unwrap();
        draft.save_again();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), "Arrived outside");
        assert_eq!(draft.header(), identity);
        assert_eq!(draft.restored, None);
        assert!(draft.state.is_missing());
        draft.undo_dropped();
        assert_eq!(draft.body.as_str(), "My draft");
        draft.save();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), "Arrived outside");
        draft.save_again();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), "Arrived outside");
        assert_eq!(draft.header(), identity);
        assert_eq!(draft.restored, None);
        assert!(draft.unsaved() && draft.needs_attention());
        // When the place is free again, the retry makes the file, with a new identity.
        fs::remove_file(&note.path).unwrap();
        draft.save_again();
        assert_eq!(draft.state, DraftState::Saved);
        let id = draft.restored.expect("a new identity");
        assert_ne!(id, note.id);
        let saved = fs::read_to_string(&note.path).unwrap();
        assert!(saved.contains("My draft") && saved.contains(&id.to_string()));
        // A quoted key still identifies a session. Saving its draft as
        // a new file must not give two notes the same ID.
        let quoted = format!(
            "\u{feff}---\r\n\"session_id\": '{}'\r\n---\r\nOriginal",
            note.id
        );
        fs::write(&note.path, &quoted).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        fs::rename(&note.path, dir.path().join("Moved.md")).unwrap();
        let prose = "---\nLocation: Coast\n---\nPlan\n";
        let _ = draft.body.own(|body| body.replace(prose));
        draft.edited();
        draft.save();
        draft.save_again();
        let saved = fs::read_to_string(&note.path).unwrap();
        assert_eq!(
            (
                parse_note(&note.path, &saved).is_some_and(|new| new.id != note.id),
                body_of(&saved)
            ),
            (true, prose),
            "a new file gets its own ID even with quoted properties"
        );
    }

    #[test]
    fn integrity_d14_moves_are_found_across_session_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Before")).unwrap();
        let past = dir.path().join("Past");
        fs::create_dir(&past).unwrap();
        let nested = past.join("Meeting.md");
        fs::rename(&note.path, &nested).unwrap();
        let mut draft = Draft::open(&nested, note.id).unwrap();
        let moved = dir.path().join("Moved.md");
        fs::rename(&nested, &moved).unwrap();
        let _ = draft.body.own(|body| body.replace("My draft"));
        draft.edited();
        draft.save();
        assert_eq!(
            draft.state,
            DraftState::Missing {
                moved_to: Some(moved.clone()),
                save_again_error: None
            }
        );
        draft.save_moved();
        assert_eq!(draft.state, DraftState::Saved);
        assert!(fs::read_to_string(moved).unwrap().contains("My draft"));
    }

    #[test]
    fn integrity_d15_an_edit_during_copy_is_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.md");
        let target = dir.path().join("target.md");
        fs::write(&source, "Before").unwrap();
        let error = transfer_file(&source, &target, true, || {
            fs::write(&source, "DM's edit").unwrap()
        })
        .unwrap_err();
        assert!(error.words(false).contains("Both files were kept"));
        assert_eq!(fs::read_to_string(&source).unwrap(), "DM's edit");
        assert_eq!(fs::read_to_string(&target).unwrap(), "Before");
        // Round 30 B7e: a transfer the system refuses says plain words from the error's kind,
        // never the system's, and moves nothing.
        let other = dir.path().join("other.md");
        let fail = |at: Option<(u32, i32, FailAt)>| FAILING_TRANSFERS.with(|f| f.set(at));
        fail(Some((0, 28, FailAt::Start)));
        let refused = transfer_file(&source, &other, true, || {}).unwrap_err();
        fail(None);
        let words = refused.words(false);
        assert!(
            words.starts_with("source.md was not moved. It is still in ")
                && words.ends_with("Disk is full. Free some space on the disk, then try again."),
            "{words}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "DM's edit");
        assert!(!other.exists());
        // Round 30 B7e (review F2 of PR 431): a late failure says where the file is now.
        let (from, to) = (dir.path().join("From"), dir.path().join("To"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        // The move is done, and writing the folder through fails: the file is in To.
        fs::write(from.join("a.md"), "A").unwrap();
        fail(Some((0, 28, FailAt::Sync)));
        let late = transfer_file(&from.join("a.md"), &to.join("a.md"), false, || {}).unwrap_err();
        fail(None);
        assert_eq!(
            late.words(false),
            "a.md is now in To, but Splat could not finish writing that folder. Disk is full. \
             Free some space on the disk, then try again."
        );
        assert!(to.join("a.md").exists() && !from.join("a.md").exists());
        // The copy is written, and the original cannot be removed: it is in both folders.
        fs::write(from.join("b.md"), "B").unwrap();
        fail(Some((0, 13, FailAt::Remove)));
        let both = transfer_file(&from.join("b.md"), &to.join("b.md"), true, || {}).unwrap_err();
        fail(None);
        assert_eq!(
            both.words(false),
            "b.md was copied to To but not removed from From, so it is in both. No permission to \
             save. Give your user account permission to change the file and its folder. Then \
             delete the copy you do not need."
        );
        assert_eq!(fs::read_to_string(from.join("b.md")).unwrap(), "B");
        assert_eq!(fs::read_to_string(to.join("b.md")).unwrap(), "B");
        // Review F2 of PR 431 (re-check): an original that is gone says only what is known.
        // Gone before the move:
        fail(Some((0, 2, FailAt::Start)));
        let gone = transfer_file(&from.join("c.md"), &to.join("c.md"), false, || {}).unwrap_err();
        fail(None);
        assert_eq!(
            gone.words(false),
            "c.md was not moved: it is no longer in From. It was moved or deleted outside Splat."
        );
        // Gone while it was copied: the copy is in To.
        fs::write(from.join("d.md"), "D").unwrap();
        let gone = transfer_file(&from.join("d.md"), &to.join("d.md"), true, || {
            fs::remove_file(from.join("d.md")).unwrap()
        })
        .unwrap_err();
        assert_eq!(
            gone.words(false),
            "d.md was not moved: it is no longer in From. It was moved or deleted outside Splat. \
             A copy is in To."
        );
        assert_eq!(fs::read_to_string(to.join("d.md")).unwrap(), "D");
        // Gone when the original is removed after the copy:
        fs::write(from.join("e.md"), "E").unwrap();
        fail(Some((0, 2, FailAt::Remove)));
        let gone = transfer_file(&from.join("e.md"), &to.join("e.md"), true, || {}).unwrap_err();
        fail(None);
        assert_eq!(
            gone.words(true),
            "e.md was not moved back: it is no longer in From. It was moved or deleted outside \
             Splat. A copy is in To."
        );
    }

    #[test]
    fn integrity_d16_links_keep_code_and_other_paths_and_follow_headings() {
        let mut text = "[[Ash Pack#Members|the pack]] `[[Ash Pack]]`\n```md\n[[Ash Pack]]\n```\n[[Places/Ash Pack]]\n".to_owned();
        rename_links(&mut text, "Ash Pack", "Cinder Pack");
        assert_eq!(
            text,
            "[[Cinder Pack#Members|the pack]] `[[Ash Pack]]`\n```md\n[[Ash Pack]]\n```\n[[Places/Ash Pack]]\n"
        );
    }

    #[test]
    fn integrity_d9_new_identity_and_undo_keep_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(3, "", "DM's words")).unwrap();
        let copy = dir.path().join("Session 4.md");
        fs::copy(&note.path, &copy).unwrap();
        let before = fs::read(&copy).unwrap();
        let target = SessionCopy {
            campaign: None,
            folder: dir.path().into(),
            path: copy.clone(),
            expected: note.id,
        };
        let (_, undo) = new_identity(dir.path(), None, &target).unwrap();
        assert_eq!(list_notes(dir.path()).len(), 2);
        assert!(fs::read_to_string(&copy).unwrap().contains("DM's words"));
        undo.restore_session().unwrap();
        assert_eq!(fs::read(copy).unwrap(), before);
        assert_eq!(list_notes(dir.path()).len(), 1);
    }

    #[test]
    fn integrity_d9_a_shorter_copy_cannot_take_over_the_known_session() {
        let dir = tempfile::tempdir().unwrap();
        let note =
            create_note(dir.path(), &new_note(3, "A long meeting name", "My notes")).unwrap();
        fs::copy(&note.path, dir.path().join("Session 4.md")).unwrap();
        let notes = list_notes(dir.path());
        assert_eq!(notes[0].path, note.path);
        assert_eq!(notes[0].also.len(), 1);
    }

    #[test]
    fn integrity_d10_a_missing_configured_session_folder_blocks_access() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign {
            id: Uuid::from_u128(9),
            name: "Marches".into(),
            path: dir.path().into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        };
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        let path = save_folder(&campaign, "Meetings").unwrap();
        fs::create_dir_all(&path).unwrap();
        fs::rename(&path, dir.path().join("Moved meetings")).unwrap();
        // Routing row 136: the fault is typed, and its words are a sentence that names the path.
        let fault = folder_typed(&campaign).unwrap_err();
        assert_eq!(fault, page::FolderFault::Missing(path.clone()));
        let error = folder(&campaign).unwrap_err();
        assert!(
            error.starts_with("Splat cannot find the session folder ")
                && error.contains(&path.display().to_string())
                && error.ends_with("It may have been moved or renamed."),
            "{error}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn integrity_d12_recordings_keep_results_without_audio() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::from_u128(3);
        let folder = recordings_folder(dir.path(), id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("evening.transcript.md"), "Words").unwrap();
        fs::write(folder.join("evening.summary.md"), "Summary").unwrap();
        let rows = list_recordings(dir.path(), id);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].transcript && rows[0].summary);
        assert!(!rows[0].path.exists());
        // Round 30 B7e (review F3 of PR 431): a removal the system refuses says plain words,
        // never the system's, and the file it could not remove stays.
        FAILING_REMOVES.with(|code| code.set(Some(13)));
        let shown = RecordingShown::of(&rows[0].path);
        assert_eq!(
            shown.contents(),
            "raw transcript, summary",
            "no audio to delete"
        );
        let refused = delete_recording(&shown);
        FAILING_REMOVES.with(|code| code.set(None));
        assert_eq!(
            refused.words(),
            "Nothing was deleted. Splat has no permission to delete evening.transcript.md. Give \
             your user account permission to change the file and its folder. Splat stopped \
             there, so the other files stay."
        );
        assert_eq!(refused.tone(), crate::design::Tone::Error);
        assert_eq!(
            fs::read_to_string(folder.join("evening.transcript.md")).unwrap(),
            "Words"
        );
        // The delete removes what the DM was asked about. A summary that a sync changed after
        // the ask keeps its words and is named; a review that came after the ask stays too.
        let shown = RecordingShown::of(&rows[0].path);
        fs::write(folder.join("evening.summary.md"), "Synced summary").unwrap();
        fs::write(folder.join("evening.review.md"), "A review").unwrap();
        assert_eq!(
            delete_recording(&shown).kept,
            ["evening.summary.md", "evening.review.md"]
        );
        assert!(!folder.join("evening.transcript.md").exists());
        assert_eq!(
            fs::read_to_string(folder.join("evening.summary.md")).unwrap(),
            "Synced summary"
        );
        fs::remove_file(folder.join("evening.summary.md")).unwrap();
        fs::remove_file(folder.join("evening.review.md")).unwrap();
        assert!(list_recordings(dir.path(), id).is_empty());

        // A delete that stops part-way says what moved, where it stopped and that the rest
        // stays: the transcript is in the Trash, the summary and the review are not.
        let data = dir.path().join("data");
        file_batch::trash::set_test_trash(file_batch::trash::TestTrash {
            data: Some(data.clone()),
            top: None,
        });
        for (made, words) in [
            ("transcript", "Words"),
            ("summary", "Summary"),
            ("review", "A review"),
        ] {
            fs::write(folder.join(format!("evening.{made}.md")), words).unwrap();
        }
        let shown = RecordingShown::of(&list_recordings(dir.path(), id)[0].path);
        FAILING_REMOVES.with(|code| code.set(Some(13)));
        FAILING_ONLY.with(|only| *only.borrow_mut() = Some("evening.summary.md".into()));
        let stopped = delete_recording(&shown);
        FAILING_REMOVES.with(|code| code.set(None));
        FAILING_ONLY.with(|only| *only.borrow_mut() = None);
        file_batch::trash::set_test_trash(file_batch::trash::TestTrash::default());
        assert_eq!(
            stopped.words(),
            "Moved evening.transcript.md to the Trash. Splat has no permission to move \
             evening.summary.md to the Trash. Give your user account permission to change the \
             file and its folder. Splat stopped there, so the other files stay."
        );
        assert_eq!(
            fs::read_to_string(data.join("Trash/files/evening.transcript.md")).unwrap(),
            "Words"
        );
        assert!(folder.join("evening.summary.md").exists());
        assert!(folder.join("evening.review.md").exists());
    }

    #[test]
    fn a_new_name_follows_every_link_and_leaves_other_words() {
        let mut body =
            "- [[Ash Pack]]\n- [[Ash Pack|the pack]]\nAsh Pack is not a link.\n- [[Ash Packs]]\n"
                .to_owned();
        assert!(rename_links(&mut body, "Ash Pack", "Cinder Pack"));
        assert_eq!(
            body,
            "- [[Cinder Pack]]\n- [[Cinder Pack|the pack]]\nAsh Pack is not a link.\n- [[Ash Packs]]\n"
        );
        assert!(!rename_links(&mut body, "Ash Pack", "Other"));
        // A Timeline event's link is no link to a thing named Timeline.
        let mut body = "- [[Timeline]]\n- [[Timeline#^t-1|Storm]]\n".to_owned();
        assert!(rename_links(&mut body, "Timeline", "Calendar"));
        assert_eq!(
            body, "- [[Calendar]]\n- [[Timeline#^t-1|Storm]]\n",
            "an event's link keeps its name"
        );
    }

    #[test]
    fn a_new_name_follows_a_link_of_any_case_and_a_link_left_open_stays() {
        let mut body = "- [[ash pack]]\n- [[ASH PACK|them]]\n[[Ash Pack".to_owned();
        assert!(rename_links(&mut body, "Ash Pack", "Cinder Pack"));
        assert_eq!(
            body,
            "- [[Cinder Pack]]\n- [[Cinder Pack|them]]\n[[Ash Pack"
        );
    }

    #[test]
    fn a_note_not_open_keeps_its_frontmatter_and_its_words_through_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Session 1.md");
        let text = "---\nsession_title: '[[Ash Pack]]'\n---\n\nWords.\n- [[Ash Pack]]\n";
        fs::write(&path, text).unwrap();
        assert!(rename_links_in_file(&path, "Ash Pack", "Cinder Pack").unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "---\nsession_title: '[[Ash Pack]]'\n---\n\nWords.\n- [[Cinder Pack]]\n"
        );
        assert!(!rename_links_in_file(&path, "Ash Pack", "Other").unwrap());
    }

    fn new_note<'a>(number: u32, title: &'a str, template: &'a str) -> NewNote<'a> {
        NewNote {
            number,
            title,
            date: "2026-11-01",
            campaign: "The Marches",
            template,
        }
    }

    #[test]
    fn a_note_is_created_from_a_template_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(
            dir.path(),
            &new_note(
                12,
                "The Bridge: at dusk?",
                "# {{number}} {{title}}\n{{date}} {{campaign}} {{unknown}}\n",
            ),
        )
        .unwrap();
        assert_eq!(note.number, 12);
        assert_eq!(note.title, "The Bridge: at dusk?");
        assert_eq!(note.link(), "Session 12 - The Bridge at dusk");
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(
            text.ends_with("# 12 The Bridge: at dusk?\n2026-11-01 The Marches {{unknown}}\n"),
            "{text}"
        );
        assert_eq!(list_notes(dir.path()), [note]);
        // An idle scan writes nothing: the index of note paths keeps its file (W9-D2).
        #[cfg(unix)]
        {
            let index = dir.path().join(NOTE_PATHS);
            let file =
                |path: &Path| std::os::unix::fs::MetadataExt::ino(&fs::metadata(path).unwrap());
            let written = file(&index);
            remember_notes(dir.path(), &list_notes(dir.path())).unwrap();
            assert_eq!(file(&index), written, "an idle scan replaced the index");
        }
        // A template with properties of its own keeps them in the one front matter, and a
        // date in Obsidian's format words is filled (`note_template::fill`).
        let own = create_note(
            dir.path(),
            &new_note(14, "", "---\ntags: [session]\n---\n{{date:dddd D MMM}}\n"),
        )
        .unwrap();
        let text = fs::read_to_string(&own.path).unwrap();
        assert!(
            text.starts_with("---\ntags: [session]\nsession_id: ")
                && text.ends_with("---\nSunday 1 Nov\n")
                && text.matches("---\n").count() == 2,
            "{text}"
        );
        assert_eq!(own.number, 14);
        fs::remove_file(&own.path).unwrap();
        // A typed note copied into the templates (it holds its identity): two sessions made
        // from it would be two copies of that note. Each is refused, names the template and
        // its identity, and leaves no file; the catalogue still reads one note with that id.
        let id = uuid::Uuid::new_v4();
        let copied = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\n---\n# Rook\n"
        );
        fs::write(dir.path().join("Rook.md"), &copied).unwrap();
        for number in [15, 16] {
            let refused = create_note(dir.path(), &new_note(number, "", &copied)).unwrap_err();
            assert!(
                refused.contains("is a copy of a note: it has splat_schema, splat_id, splat_kind, splat_name. Nothing was created."),
                "{refused}"
            );
        }
        assert_eq!(list_notes(dir.path()).len(), 1);
        let (entries, _) = splat::content::read_directory(dir.path()).unwrap();
        assert_eq!(
            entries.iter().filter(|entry| entry.id == id).count(),
            1,
            "one note has the identity"
        );
        fs::remove_file(dir.path().join("Rook.md")).unwrap();
        // Round 30 B7d (review F2 of PR 416): a failed Create session says plain words, never
        // the system's, and leaves no file.
        FAILING_WRITES.with(|code| code.set(Some(28)));
        let refused = create_note(dir.path(), &new_note(13, "Full", "Words")).unwrap_err();
        FAILING_WRITES.with(|code| code.set(None));
        assert_eq!(
            refused,
            "Not created. Disk is full. Free some space on the disk, then try again."
        );
        assert_eq!(list_notes(dir.path()).len(), 1);
    }

    #[test]
    fn a_note_never_looks_like_a_library_entry_to_the_catalogue() {
        let dir = tempfile::tempdir().unwrap();
        create_note(dir.path(), &new_note(1, "", "Body")).unwrap();
        let (entries, errors) = splat::content::read_directory(dir.path()).unwrap();
        assert!(entries.is_empty() && errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn notes_list_newest_first_and_leave_other_markdown_out() {
        let dir = tempfile::tempdir().unwrap();
        create_note(dir.path(), &new_note(2, "", "")).unwrap();
        create_note(dir.path(), &new_note(10, "", "")).unwrap();
        fs::write(
            dir.path().join("Ideas.md"),
            "---\ntag: x\n---\nNot a session",
        )
        .unwrap();
        fs::write(dir.path().join("Plain.md"), "No frontmatter").unwrap();
        let numbers: Vec<u32> = list_notes(dir.path()).iter().map(|n| n.number).collect();
        assert_eq!(numbers, [10, 2]);
    }

    #[test]
    fn a_copy_of_a_note_shows_one_row_and_the_plain_file_wins() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(12, "", "Words")).unwrap();
        let copy = dir.path().join("Session 12 (conflict).md");
        fs::copy(&note.path, &copy).unwrap();
        let notes = list_notes(dir.path());
        assert_eq!(
            notes
                .into_iter()
                .map(|n| (n.path, n.also))
                .collect::<Vec<_>>(),
            [(note.path, vec![copy])]
        );
    }

    #[test]
    fn a_note_that_cannot_be_read_is_named_and_a_stranger_is_not() {
        let dir = tempfile::tempdir().unwrap();
        create_note(dir.path(), &new_note(1, "", "Fine")).unwrap();
        fs::write(
            dir.path().join("Broken.md"),
            "---\nsession_id: [\n---\nWords",
        )
        .unwrap();
        fs::write(
            dir.path().join("Plain.md"),
            "Mentions session_id in passing",
        )
        .unwrap();
        let mut folder = folder_read::SessionFolder::default();
        folder.scan(dir.path(), std::time::SystemTime::now());
        assert_eq!(folder.unreadable(), ["Broken.md"]);

        // Two copies of one note; the plainer name is its row. The other copy breaks, and then
        // the row's file goes: the broken copy keeps no last read, so the older words do not
        // come back.
        let later = || std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let twin = Uuid::from_u128(77);
        let text = |title: &str| {
            format!(
                "---\nsession_id: {twin}\nsession_number: 4\nsession_title: {title}\n\
                 session_date: 2026-11-01\n---\n\nWords.\n"
            )
        };
        let row = dir.path().join("Twin.md");
        let copy = dir.path().join("Twin (copy).md");
        fs::write(&row, text("Ford")).unwrap();
        fs::write(&copy, text("Old ford")).unwrap();
        folder.scan(dir.path(), later());
        let listed = |folder: &folder_read::SessionFolder| -> Vec<String> {
            folder
                .notes()
                .iter()
                .filter(|note| note.id == twin)
                .map(|note| note.title.clone())
                .collect()
        };
        assert_eq!(listed(&folder), ["Ford"], "the plainer name is the row");
        fs::write(&copy, "---\nsession_id: [\n---\nWords").unwrap();
        folder.scan(dir.path(), later());
        fs::remove_file(&row).unwrap();
        folder.scan(dir.path(), later());
        assert_eq!(
            listed(&folder),
            Vec::<String>::new(),
            "a broken copy that was not the row keeps no last read"
        );

        // A note the system does not let Splat open keeps its row, and every scan tries it
        // again until it reads.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let shut = dir.path().join("Shut.md");
            fs::write(&shut, text("Shut")).unwrap();
            folder.scan(dir.path(), later());
            fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
            // A user who may read any file (root) cannot be shut out: nothing to prove then.
            if fs::read(&shut).is_err() {
                let mut reads = Vec::new();
                for open in [false, false, true, false] {
                    // The file opens once, before the third scan.
                    if open {
                        fs::set_permissions(&shut, fs::Permissions::from_mode(0o644)).unwrap();
                    }
                    let before = folder_read::file_reads();
                    folder.scan(dir.path(), later());
                    reads.push(folder_read::file_reads() - before);
                    assert_eq!(listed(&folder), ["Shut"], "the note keeps its row");
                }
                assert_eq!(reads, [1, 1, 1, 0], "shut, shut again, open, settled");
            }
        }
    }

    /// Issue 1057: a scan reads only the files whose stamp changed. The same counts at 150 and
    /// at 1,500 notes: a quiet scan reads none, one changed note one, one new note one, a removed
    /// note none, and Splat's own save of a note one, with its words in the list. A file is read
    /// again at each scan inside its tick, and once after it; then it is settled.
    #[test]
    fn a_scan_reads_only_the_files_that_changed() {
        fn note_text(id: Uuid, number: usize, title: &str) -> String {
            format!(
                "---\nsession_id: {id}\nsession_number: {number}\nsession_title: {title}\n\
                 session_date: 2026-11-01\n---\n\n## What happened\n\nWords.\n"
            )
        }
        let counts = |size: usize| -> Vec<usize> {
            let dir = tempfile::tempdir().unwrap();
            let ids: Vec<Uuid> = (0..size).map(|_| Uuid::new_v4()).collect();
            for (at, id) in ids.iter().enumerate() {
                fs::write(
                    dir.path().join(format!("Session {at}.md")),
                    note_text(*id, at, "Ford"),
                )
                .unwrap();
            }
            // A scan a minute on: every file's stamp is past a tick, as in a campaign at rest.
            let later = || std::time::SystemTime::now() + std::time::Duration::from_secs(60);
            let mut folder = folder_read::SessionFolder::default();
            let mut reads = Vec::new();
            let mut scan_at = |folder: &mut folder_read::SessionFolder, now| {
                let before = folder_read::file_reads();
                folder.scan(dir.path(), now);
                reads.push(folder_read::file_reads() - before);
            };
            let mut scan = |folder: &mut folder_read::SessionFolder| scan_at(folder, later());
            let work = folder_read::index_work();
            scan(&mut folder);
            let after = folder_read::index_work();
            assert_eq!(after - work, size, "the first scan follows each note once");
            assert_eq!(
                folder.notes().len(),
                size,
                "the first scan lists every note"
            );
            folder.remember().unwrap();
            scan(&mut folder);
            let before = folder_read::file_reads();
            let book = crate::timeline::Book::default();
            let _ = folder.prior_xp(ids[size - 1], &book);
            assert_eq!(
                folder_read::file_reads(),
                before,
                "inheriting XP reads no earlier notes at {size} sessions"
            );
            let changed = dir.path().join("Session 7.md");
            fs::write(&changed, note_text(ids[7], 7, "Ford at night")).unwrap();
            scan(&mut folder);
            let title = |folder: &folder_read::SessionFolder, id: Uuid| {
                folder
                    .notes()
                    .iter()
                    .find(|note| note.id == id)
                    .unwrap()
                    .title
                    .clone()
            };
            assert_eq!(title(&folder, ids[7]), "Ford at night", "the changed note");
            // The list's search follows the read: by a note's words, name and date.
            let found = |folder: &folder_read::SessionFolder, words: &str| {
                let mut found: Vec<Uuid> = folder
                    .search(words)
                    .expect("words to look for")
                    .into_iter()
                    .collect();
                found.sort();
                found
            };
            assert_eq!(found(&folder, "night"), [ids[7]], "the changed name");
            assert_eq!(
                folder_read::index_work() - after,
                1,
                "the index followed only the changed note"
            );
            assert_eq!(
                found(&folder, "what happened").len(),
                size,
                "every note's words"
            );
            assert_eq!(found(&folder, "2026-11").len(), size, "every date");
            assert_eq!(
                folder.search("  -- "),
                None,
                "no letters or digits: no search"
            );
            fs::write(
                dir.path().join("Session new.md"),
                note_text(Uuid::new_v4(), size, "Ford"),
            )
            .unwrap();
            scan(&mut folder);
            assert_eq!(folder.notes().len(), size + 1, "the new note");
            fs::remove_file(dir.path().join("Session 3.md")).unwrap();
            scan(&mut folder);
            assert_eq!(folder.notes().len(), size, "the removed note left");
            assert!(
                !folder.search("ford").expect("words").contains(&ids[3]),
                "the removed note's words left the search"
            );
            // A new note takes the removed note's place in the index, with other words: the
            // removed note's words are not the new note's.
            let quiet = Uuid::new_v4();
            fs::write(
                dir.path().join("Session quiet.md"),
                note_text(quiet, size + 2, "Quiet road"),
            )
            .unwrap();
            scan(&mut folder);
            assert_eq!(found(&folder, "quiet"), [quiet], "the new note's words");
            assert!(
                !folder.search("ford").expect("words").contains(&quiet),
                "the place's words before are not the new note's"
            );
            let saved = folder
                .notes()
                .iter()
                .find(|note| note.id == ids[9])
                .unwrap()
                .clone();
            update_details(&saved, "Ford by the mill", "2026-11-02", 9, "The Marches").unwrap();
            scan(&mut folder);
            assert_eq!(
                title(&folder, ids[9]),
                "Ford by the mill",
                "Splat's own save is in the list"
            );
            // The tick: a file read less than a tick after its last change is read again, so a
            // change in that tick with the same stamp is never kept as the older read.
            fs::write(
                dir.path().join("Session tick.md"),
                note_text(Uuid::new_v4(), size + 1, "Ford"),
            )
            .unwrap();
            let now = std::time::SystemTime::now();
            scan_at(&mut folder, now);
            // A read of the same bytes again keeps what the last read found: it parses nothing.
            let parsed = splat_content_ui::note_draft::headings::headings_read();
            scan_at(&mut folder, now);
            scan_at(&mut folder, later());
            assert_eq!(
                splat_content_ui::note_draft::headings::headings_read(),
                parsed,
                "the same bytes read again are parsed again by nothing"
            );
            scan_at(&mut folder, later());
            reads
        };
        let small = counts(150);
        assert_eq!(
            small,
            [150, 0, 1, 1, 0, 1, 1, 1, 1, 1, 0],
            "first, quiet, changed, new, removed, new in its place, saved; \
             a new note, inside its tick, after the tick, settled"
        );
        assert_eq!(
            counts(1_500)[1..],
            small[1..],
            "the same reads at 1,500 notes"
        );
    }

    #[test]
    fn two_notes_with_one_name_both_survive() {
        let dir = tempfile::tempdir().unwrap();
        let first = create_note(dir.path(), &new_note(3, "", "A")).unwrap();
        let second = create_note(dir.path(), &new_note(3, "", "B")).unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(list_notes(dir.path()).len(), 2);
    }

    #[test]
    fn details_change_and_the_dms_own_properties_and_words_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Session 1.md");
        let id = Uuid::from_u128(5);
        fs::write(
            &path,
            format!("---\nsession_id: {id}\nsession_number: 1\nsession_title: Old\nsession_date: 2026-01-01\ntags: [dnd]\n---\n\nMy words\n"),
        )
        .unwrap();
        let note = parse_note(&path, &fs::read_to_string(&path).unwrap()).unwrap();
        let note = update_details(&note, " New ", "2026-02-02", 4, "The Marches").unwrap();
        assert_eq!(
            (note.number, note.title.as_str(), note.date.as_str()),
            (4, "New", "2026-02-02")
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("tags: [dnd]") && text.ends_with("My words\n"),
            "{text}"
        );
        // Round 30 B7d (review F2 of PR 416): a failed Save details says plain words, never the
        // system's, and leaves the file as it was.
        let before = fs::read_to_string(&path).unwrap();
        FAILING_WRITES.with(|code| code.set(Some(13)));
        let refused = update_details(&note, "Other", "2026-02-03", 4, "The Marches").unwrap_err();
        FAILING_WRITES.with(|code| code.set(None));
        assert_eq!(
            refused,
            "Not saved. No permission to save. Give your user account permission to change the file and its folder."
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let changed = [
            before.replace("2026-02-02", "2026-03-03"),
            before.replace(&id.to_string(), &Uuid::from_u128(6).to_string()),
        ];
        for outside in changed {
            fs::write(&path, &outside).unwrap();
            assert_eq!(
                update_details(&note, "Other", "2026-02-03", 4, "The Marches").unwrap_err(),
                NOTE_CHANGED,
                "an outside edit of details or another session at the path"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        }
    }

    #[test]
    fn a_blank_title_leaves_no_colon_and_a_rename_moves_the_heading() {
        let dir = tempfile::tempdir().unwrap();
        let template = "# Session {{number}}: {{title}}\n\nNote: stays.\n";
        let note = create_note(dir.path(), &new_note(3, "", template)).unwrap();
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(text.ends_with("# Session 3\n\nNote: stays.\n"), "{text}");
        let custom = "# Session {{number}}: {{title}}\n\n## Clues:\n";
        assert_eq!(
            fill_template(&new_note(4, "Watch:", custom)),
            "# Session 4: Watch:\n\n## Clues:\n"
        );
        assert_eq!(
            fill_template(&new_note(4, "", custom)),
            "# Session 4\n\n## Clues:\n"
        );
        let kept = "#todo:\n\n```\n# Example:\n```\n";
        let other =
            create_note(dir.path(), &new_note(4, "", &format!("{template}{kept}"))).unwrap();
        let other = fs::read_to_string(&other.path).unwrap();
        assert!(
            other.ends_with(&format!("# Session 4\n\nNote: stays.\n{kept}")),
            "a line that is no heading keeps its colon: {other}"
        );
        let note = update_details(&note, "The Bridge", "2026-11-01", 3, "The Marches").unwrap();
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(
            text.ends_with("# Session 3: The Bridge\n\nNote: stays.\n"),
            "{text}"
        );
        // A heading the DM wrote stays.
        let body = text.replace("# Session 3: The Bridge", "# Our own heading");
        fs::write(&note.path, body).unwrap();
        let note = update_details(&note, "Another", "2026-11-01", 3, "The Marches").unwrap();
        assert!(
            fs::read_to_string(&note.path)
                .unwrap()
                .contains("# Our own heading")
        );
        assert_eq!(note.title, "Another");
    }

    #[test]
    fn a_new_date_moves_the_date_line_and_only_that() {
        let dir = tempfile::tempdir().unwrap();
        let template = "# Session {{number}}\n\n{{date}}, The Marches\n\nOn 2026-11-01 we met.\n";
        let note = create_note(dir.path(), &new_note(1, "", template)).unwrap();
        let note = update_details(&note, "", "2026-11-07", 1, "The Marches").unwrap();
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(text.contains("\n2026-11-07, The Marches\n"), "{text}");
        assert!(text.contains("On 2026-11-01 we met."), "{text}");

        // An outside editor replaced the date line with two facts. Check the
        // same words in the reader and after changing the date and the heading.
        let facts = "2026-11-07 — I sent the players the map.\n2026-11-07 — Brin replied.\n";
        let prose = "2026-11-07, The Marches met at dusk.\n";
        for (first, read, saved_date) in [
            ("", "", ""),
            (prose, prose, prose),
            ("2026-11-07\n", "", "2026-11-09\n"),
        ] {
            let body = format!("# Session 1\n\n{first}{facts}");
            assert_eq!(
                without_own_heading(&body, &note, "The Marches"),
                format!("{read}{facts}")
            );
            let (front, _) = split_note(&text).unwrap();
            fs::write(&note.path, format!("{front}{body}")).unwrap();
            let saved = update_details(&note, "The map", "2026-11-09", 2, "The Marches").unwrap();
            let saved_text = fs::read_to_string(&note.path).unwrap();
            assert_eq!(saved.date, "2026-11-09");
            assert_eq!(
                body_of(&saved_text),
                format!("# Session 2: The map\n\n{saved_date}{facts}")
            );
        }
    }

    #[test]
    fn a_draft_saves_only_the_body_after_its_pause() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let source = fs::read_to_string(&note.path).unwrap();
        let mixed = source.replacen("---\n", "---\r\n", 1);
        fs::write(&note.path, &mixed).unwrap();
        assert_eq!(
            parse_note(&note.path, &mixed).map(|one| one.id),
            Some(note.id),
            "a different ending on the frontmatter opener keeps the note's identity"
        );
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        assert_eq!(draft.body.as_str(), "Start\n");
        assert_eq!(draft.state, DraftState::Clean);
        draft.body.own(|body| body.push_str("More\n"));
        use std::time::{Duration, Instant};
        let first = Instant::now();
        draft.edited_at(first);
        assert!(draft.unsaved());
        assert!(!draft.due_at(first + Duration::from_millis(1999)));
        assert!(draft.due_at(first + Duration::from_secs(2)));
        let backup = draft.backup();
        // Keep typing through the ten-second deadline, without a pause.
        for tick in 1..=20 {
            let now = first + Duration::from_millis(tick * 500);
            draft.edited_at(now);
            if draft.due_at(now) {
                draft.save();
            }
            assert_eq!(draft.unsaved(), tick < 20, "half-second {tick}");
        }
        assert_eq!(draft.state, DraftState::Saved);
        assert_eq!(
            draft.deadline(),
            None,
            "the next edit starts a new deadline"
        );
        let recovered = FileDraft::recover(&note.path, SessionNote, Some(note.id), backup).unwrap();
        assert!(!recovered.unsaved(), "the write already reached disk");
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(
            text.starts_with("---\nsession_id:") && text.ends_with("\nStart\nMore\n"),
            "{text}"
        );
    }

    #[test]
    fn joining_a_note_keeps_fenced_prose_in_the_body() {
        for ending in ["\n", "\r\n"] {
            for head in ["", "---\ntags: [coast]\n---\n"] {
                for words in ["Plan\n", "---\nLocation: Coast\n---\nPlan\n"] {
                    let head = head.replace('\n', ending);
                    let words = words.replace('\n', ending);
                    let joined = SessionNote.join(&head, &words);
                    let expected = if head.is_empty() && words.starts_with("---") {
                        "---\n{}\n---\n"
                    } else {
                        &head
                    };
                    assert_eq!(
                        SessionNote.split(&joined).unwrap_or(("", &joined)),
                        (expected, words.as_str()),
                        "the note keeps its properties and its complete prose"
                    );
                }
            }
        }
    }

    #[test]
    fn a_draft_stops_at_a_change_made_elsewhere_and_the_dm_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        let outside = fs::read_to_string(&note.path)
            .unwrap()
            .replace("Start", "From Obsidian");
        fs::write(&note.path, &outside).unwrap();

        let _ = draft.body.own(|body| body.replace("Mine\n"));
        draft.edited();
        // A note act beside unsaved words and a changed file is not applied, and says so.
        // The words and the file stay as they were, and the conflict view decides.
        let act = draft.apply(note.id, Apply::Now, |words| {
            Some(format!("{words}- [[Act]]\n"))
        });
        assert_eq!(act, Err(ActFault::Changed));
        assert_eq!(
            act.unwrap_err().words(),
            "The note changed on disk. Choose in the note first."
        );
        assert_eq!(draft.body.as_str(), "Mine\n");
        assert_eq!(fs::read_to_string(&note.path).unwrap(), outside);
        // Today's plan acts are as they were: the line joins the draft, as typed words do.
        let undo = draft
            .apply(note.id, Apply::WithTyping, |words| {
                Some(format!("{words}- [[Plan]]\n"))
            })
            .unwrap();
        assert_eq!(draft.body.as_str(), "Mine\n- [[Plan]]\n");
        assert_eq!(draft.state, DraftState::Unsaved);
        undo.undo(&mut draft).unwrap();
        assert_eq!(draft.body.as_str(), "Mine\n");
        draft.save();
        assert!(draft.state.is_conflict());
        assert_eq!(fs::read_to_string(&note.path).unwrap(), outside);
        assert_eq!(
            draft.apply(note.id, Apply::Now, |words| Some(format!(
                "{words}- [[Act]]\n"
            ))),
            Err(ActFault::Changed),
            "a conflict waits for the DM's choice"
        );
        // More typing does not hide the choice.
        draft.body.own(|body| body.push_str("And more\n"));
        draft.edited();
        assert!(draft.state.is_conflict());
        // Saving again changes nothing until the DM chooses.
        draft.save();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), outside);

        // X1: the file changes again after the DM saw the first change: Overwrite replaces only
        // the bytes the conflict showed, so it writes nothing and shows the new bytes.
        let again = format!("{outside}Second edit from Obsidian.\n");
        fs::write(&note.path, &again).unwrap();
        assert!(
            draft.overwrite().is_none(),
            "X1: nothing written over an unseen edit"
        );
        assert_eq!(fs::read_to_string(&note.path).unwrap(), again);
        // Only a conflict holds bytes for its view (`DraftState::Conflict`).
        assert!(
            draft
                .disk_words()
                .is_some_and(|words| words.contains("Second edit")),
            "X1: the view shows the new bytes"
        );
        // Sync can put back the original file between the comparison and the press.
        let original = draft.file_text().unwrap().to_owned();
        fs::write(&note.path, &original).unwrap();
        assert!(draft.overwrite().is_none());
        assert_eq!(
            draft.disk(),
            Some(original.as_str()),
            "Overwrite follows a return to the original file"
        );
        let revision = draft.revision();
        drop(draft.meet_file());
        assert_eq!(
            draft.revision(),
            revision,
            "the same comparison keeps its revision"
        );
        assert!(draft.overwrite().is_some());
        assert_eq!(draft.state, DraftState::Saved);
        assert!(
            fs::read_to_string(&note.path)
                .unwrap()
                .ends_with("And more\n")
        );

        fs::write(&note.path, &outside).unwrap();
        let _ = draft.body.own(|body| body.replace("Kept for one step\n"));
        draft.edited();
        draft.save();
        draft.reload_keeping_undo().unwrap();
        assert!(matches!(draft.dropped, Some(Dropped::Reloaded(_))));
        draft.undo_dropped();
        assert_eq!(draft.body.as_str(), "Kept for one step\n");
        assert!(draft.unsaved());
        draft.save();
        assert_eq!(
            draft.disk(),
            Some(outside.as_str()),
            "Undo reload restores the conflict"
        );
        let mut recovered =
            FileDraft::recover(&note.path, SessionNote, Some(note.id), draft.backup()).unwrap();
        drop(recovered.save());
        assert_eq!(recovered.disk(), Some(outside.as_str()));
        assert_eq!(fs::read_to_string(&note.path).unwrap(), outside);
        draft.overwrite();
        fs::write(&note.path, &outside).unwrap();
        let _ = draft.body.own(|body| body.replace("Lost\n"));
        draft.edited();
        draft.save();
        draft.reload().unwrap();
        assert_eq!(draft.state, DraftState::Clean);
        assert!(draft.body.contains("From Obsidian"));

        // Y1: another session note's bytes at the path are not this note. A clean draft does
        // not follow them; a save finds this note gone; Overwrite, reload and the conflict view
        // take nothing of them.
        let other = create_note(dir.path(), &new_note(2, "", "Theirs\n")).unwrap();
        let theirs = fs::read_to_string(&other.path).unwrap();
        fs::write(&note.path, &theirs).unwrap();
        draft.follow_disk();
        assert!(draft.body.contains("From Obsidian"), "Y1: no follow");
        let _ = draft.body.own(|body| body.replace("Mine again\n"));
        draft.edited();
        draft.save();
        // A missing note holds no bytes for the conflict view (`DraftState::Missing`).
        assert_eq!(draft.state, DraftState::MISSING, "Y1: gone from its path");
        assert!(draft.overwrite().is_none(), "Y1: no overwrite");
        assert!(draft.reload().is_err(), "Y1: no reload");
        assert_eq!(draft.body.as_str(), "Mine again\n");
        assert_eq!(fs::read_to_string(&note.path).unwrap(), theirs);

        // Overwrite chooses the template body. The file supplies the properties,
        // even when the outside editor removed them all.
        let path = dir.path().join("Journey.md");
        let overwrite = |words: &str| {
            fs::write(&path, "---\ntags: [coast]\n---\nStart\n").unwrap();
            let mut template = Draft::without_id(&path).unwrap();
            let _ = template.body.own(|body| body.replace(words));
            template.edited();
            fs::write(&path, "From Obsidian\n").unwrap();
            template.save();
            template.overwrite();
            template
        };
        let mut template = overwrite("Mine\n");
        let overwritten = fs::read_to_string(&path).unwrap();
        template.body.own(|body| body.push_str("More\n"));
        template.edited();
        template.save();
        assert_eq!(
            [overwritten, fs::read_to_string(&path).unwrap()],
            ["Mine\n", "Mine\nMore\n"],
            "Overwrite and the next save keep removed template properties out of the file"
        );

        let prose = "---\nLocation: Coast\n---\nPlan\n";
        drop(overwrite(prose));
        let reopened = Draft::without_id(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let made = create_note(dir.path(), &new_note(2, "", &saved))
            .and_then(|note| Draft::open(&note.path, note.id));
        assert_eq!(
            (
                reopened.body.as_str(),
                made.as_ref().map(|draft| draft.body.as_str())
            ),
            (prose, Ok(prose)),
            "fenced prose survives Overwrite, reopening and creating a session"
        );
    }

    /// Section 4.1's path for one note act: an edit on disk a moment before, a failed save, a
    /// restart, a missing file, another note, a line that is gone, then act A, an unrelated act
    /// B and Undo of A. Unsaved words with a changed file are in the test above.
    #[cfg(unix)]
    #[test]
    fn a_note_act_follows_the_disk_saves_at_once_and_keeps_its_undo() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Sessions");
        fs::create_dir(&folder).unwrap();
        let plan = "## Plan for tonight\n\n- [[Bridge]]\n\n## What happened\n";
        let note = create_note(&folder, &new_note(1, "", plan)).unwrap();
        let other = create_note(&folder, &new_note(2, "", plan)).unwrap();
        let add = |line: &'static str| {
            move |words: &str| {
                let mut words = words.to_owned();
                insert_in_plan(&mut words, line).unwrap();
                Some(words)
            }
        };
        let mut draft = Draft::open(&note.path, note.id).unwrap();

        // An edit made in Obsidian a moment before the act is kept, under the act's line.
        let outside = fs::read_to_string(&note.path)
            .unwrap()
            .replace("## What happened\n", "## What happened\n\nFrom Obsidian.\n")
            .replace('\n', "\r\n");
        fs::write(&note.path, &outside).unwrap();
        let a = draft
            .apply(note.id, Apply::Now, add("- [[Wolf Pack]]"))
            .unwrap();
        let saved = fs::read_to_string(&note.path).unwrap();
        assert_eq!(
            draft.state,
            DraftState::Saved,
            "saved at once, with no pause"
        );
        assert!(
            saved.contains("- [[Bridge]]\n- [[Wolf Pack]]\n") && saved.contains("From Obsidian.")
        );
        assert!(a.live(&draft));
        // An Undo belongs to its own file: a copy with the same ID and the same words at
        // another path does not take it. A move that the folder scan follows does (the plan's
        // test of Undo remove).
        let copy = folder.join("Session 1 (copy).md");
        fs::copy(&note.path, &copy).unwrap();
        let mut copied = Draft::open(&copy, note.id).unwrap();
        assert_eq!(
            (copied.note_id(), copied.body.as_str()),
            (Some(note.id), a.after())
        );
        assert!(!a.live(&copied));
        assert_eq!(a.undo(&mut copied), Err(ActFault::OtherNote));
        assert_eq!(fs::read(&copy).unwrap(), fs::read(&note.path).unwrap());
        fs::remove_file(&copy).unwrap();

        // Act B is unrelated: another note. Undo of A puts back only A's line, at once, and B
        // stays.
        let mut second = Draft::open(&other.path, other.id).unwrap();
        let b = second
            .apply(other.id, Apply::Now, add("- [[Toll Gang]]"))
            .unwrap();
        a.undo(&mut draft).unwrap();
        assert_eq!(fs::read_to_string(&note.path).unwrap(), outside);
        let retry = draft
            .apply(note.id, Apply::Now, add("- [[Alder]]"))
            .unwrap();
        draft.failing_write = Some(28);
        assert!(matches!(
            retry.undo(&mut draft),
            Err(ActFault::NotSaved(..))
        ));
        draft.save();
        assert!(matches!(draft.state, DraftState::Failed(_)));
        draft.failing_write = None;
        draft.save();
        assert_eq!(
            fs::read_to_string(&note.path).unwrap(),
            outside,
            "a retry restores the same bytes"
        );

        let typed_retry = draft
            .apply(note.id, Apply::Now, add("- [[Amber bay]]"))
            .unwrap();
        draft.failing_write = Some(28);
        assert!(matches!(
            typed_retry.undo(&mut draft),
            Err(ActFault::NotSaved(..))
        ));
        draft
            .body
            .own(|body| body.push_str("The reed raft held.\n"));
        draft.edited();
        draft.save();
        assert!(matches!(draft.state, DraftState::Failed(_)));
        draft.failing_write = None;
        draft.save();
        assert_eq!(
            fs::read_to_string(&note.path).unwrap(),
            format!("{}The reed raft held.\n", outside.replace("\r\n", "\n"))
        );
        // Z2: words typed before an act are saved first, so the act's failed Undo, then its
        // retry, put back bytes that hold them.
        draft
            .body
            .own(|body| body.push_str("A cairn marks the fork.\n"));
        draft.edited();
        let typed_first = draft
            .apply(note.id, Apply::Now, add("- [[Cairn]]"))
            .unwrap();
        assert!(
            fs::read_to_string(&note.path)
                .unwrap()
                .contains("A cairn marks the fork.")
        );
        draft.failing_write = Some(28);
        assert!(matches!(
            typed_first.undo(&mut draft),
            Err(ActFault::NotSaved(..))
        ));
        draft.failing_write = None;
        draft.save();
        let undone = fs::read_to_string(&note.path).unwrap();
        assert!(
            undone.contains("A cairn marks the fork.") && !undone.contains("- [[Cairn]]"),
            "Z2: the retry keeps the typed words: {undone}"
        );
        assert!(!a.live(&draft), "an Undo acts once");
        assert!(
            fs::read_to_string(&other.path)
                .unwrap()
                .contains("- [[Toll Gang]]")
        );
        assert!(b.live(&second));
        // Another change of the words ends an Undo, also with no time limit before it.
        second.body.own(|body| body.push_str("Typed.\n"));
        second.edited();
        assert!(!b.live(&second));
        assert_eq!(b.undo(&mut second), Err(ActFault::LineChanged));

        // A failed save is reported and writes nothing; the line waits in the draft.
        let listed = |folder: &Path| {
            let mut names: Vec<_> = fs::read_dir(folder)
                .unwrap()
                .map(|file| file.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let files = listed(&folder);
        let before = fs::read_to_string(&note.path).unwrap();
        let locked = |mode| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        };
        locked(0o555);
        assert!(
            fs::write(folder.join("probe"), "").is_err(),
            "the folder takes no new file"
        );
        let failed = draft.apply(note.id, Apply::Now, add("- [[Ash Pack]]"));
        locked(0o755);
        let Err(fault @ ActFault::NotSaved(..)) = failed else {
            panic!("{failed:?}");
        };
        assert_eq!(fault.words(), "Notes not saved");
        assert!(matches!(draft.state, DraftState::Failed(_)));
        assert!(draft.body.contains("- [[Ash Pack]]"));
        assert_eq!(fs::read_to_string(&note.path).unwrap(), before);
        assert_eq!(listed(&folder), files, "nothing half written");
        // The next act saves both lines.
        draft.apply(note.id, Apply::Now, add("- [[Rook]]")).unwrap();

        // After a restart the file holds the lines, and nothing else remembers the acts.
        let reopened = Draft::open(&note.path, note.id).unwrap();
        assert!(reopened.body.contains("- [[Ash Pack]]\n- [[Rook]]\n"));
        assert_eq!(listed(&folder), files);
        assert_eq!(listed(dir.path()), [std::ffi::OsString::from("Sessions")]);

        // A line that is gone writes nothing and says so.
        let gone = draft.apply(note.id, Apply::Now, |_| None);
        assert_eq!(
            gone.as_ref().unwrap_err().words(),
            "That line changed on disk."
        );
        assert_eq!(gone, Err(ActFault::LineChanged));

        // A missing file is not an outside edit.
        let moved = folder.join("Moved.md");
        fs::rename(&note.path, &moved).unwrap();
        assert_eq!(
            draft.apply(note.id, Apply::Now, add("- [[Lost]]")),
            Err(ActFault::Missing)
        );
        assert!(!draft.body.contains("Lost"));
        // A file that now holds another note is not this one, also after the one-second poll
        // took that note's words, and on every retry: the act is for note 1.
        fs::copy(&other.path, &note.path).unwrap();
        draft.follow_disk();
        // Y1: the poll does not take another note's bytes for this note's: the draft stays for its
        // note, and no bytes at the path are that note's.
        assert_eq!(draft.owner(), Some(note.id), "the poll keeps its note");
        assert_eq!(
            draft.note_id(),
            None,
            "the poll keeps no other note's bytes"
        );
        // Z1: a draft is made for the session the DM selected: another session's bytes at its
        // path make no draft of it.
        assert_eq!(
            Draft::open(&note.path, note.id).err().as_deref(),
            Some(splat_content_ui::note_draft::OTHER_NOTE)
        );
        for _ in 0..2 {
            assert_eq!(
                draft.apply(note.id, Apply::Now, add("- [[Lost]]")),
                Err(ActFault::OtherNote)
            );
        }
        assert_eq!(
            fs::read(&note.path).unwrap(),
            fs::read(&other.path).unwrap()
        );
        // W1: bytes whose id cannot be read give no act: it refuses and the file keeps them.
        let malformed =
            fs::read_to_string(&other.path)
                .unwrap()
                .replacen("---\n", "---\nweather: [\n", 1);
        assert!(parse_note(&note.path, &malformed).is_none());
        fs::write(&note.path, &malformed).unwrap();
        assert_eq!(
            draft.apply(note.id, Apply::Now, add("- [[Lost]]")),
            Err(ActFault::Unreadable)
        );
        assert_eq!(fs::read_to_string(&note.path).unwrap(), malformed);
        fs::copy(&other.path, &note.path).unwrap();

        // An Undo belongs to its note's ID too: the same path and words in another note are not
        // that note, and its Undo writes nothing there.
        let third = create_note(&folder, &new_note(3, "", plan)).unwrap();
        let mut replaced = Draft::open(&third.path, third.id).unwrap();
        let c = replaced
            .apply(third.id, Apply::Now, add("- [[Ash]]"))
            .unwrap();
        let text = fs::read_to_string(&other.path).unwrap();
        let (prefix, _) = split_note(&text).unwrap();
        let swapped = SessionNote.join(prefix, c.after());
        fs::write(&third.path, &swapped).unwrap();
        replaced.follow_disk();
        assert_eq!(replaced.body.as_str(), c.after());
        // Y1: the draft does not take another note's bytes for its own; the old note's Undo
        // expires at that poll, and writes nothing there.
        assert_eq!(replaced.owner(), Some(third.id));
        assert_eq!(replaced.note_id(), None);
        assert!(!c.live(&replaced));
        assert_eq!(c.undo(&mut replaced), Err(ActFault::OtherNote));
        assert_eq!(fs::read_to_string(&third.path).unwrap(), swapped);

        // An outside write after the act's check and before its save: the fragment waits in the
        // draft with the conflict, and its Undo takes it back from the draft alone.
        let fourth = create_note(&folder, &new_note(4, "", plan)).unwrap();
        let mut pending = Draft::open(&fourth.path, fourth.id).unwrap();
        let outside = fs::read_to_string(&fourth.path)
            .unwrap()
            .replace("## What happened\n", "## What happened\n\nOutside.\n");
        let result = pending.apply(fourth.id, Apply::Now, |words| {
            fs::write(&fourth.path, &outside).unwrap();
            add("- [[Pending]]")(words)
        });
        let Err(ActFault::NotSaved(_, d)) = result else {
            panic!("{result:?}");
        };
        assert!(pending.state.is_conflict());
        assert!(d.live(&pending));
        d.undo(&mut pending).unwrap();
        assert!(!pending.body.contains("Pending"));
        assert!(pending.state.is_conflict(), "the DM still chooses");
        assert_eq!(fs::read_to_string(&fourth.path).unwrap(), outside);
    }

    #[test]
    fn discarding_a_deleted_notes_draft_writes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(5, "", "Start\n")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        fs::remove_file(&note.path).unwrap();
        let _ = draft.body.own(|body| body.replace("My words\n"));
        draft.edited();
        draft.save();
        assert_eq!(draft.state, DraftState::MISSING);
        assert!(!note.path.exists());

        assert_eq!(draft.body.steps(), (1, 0), "the own write is a step");
        draft.discard();
        assert_eq!(
            draft.body.steps(),
            (0, 0),
            "a discard of a missing file ends the note's typing history"
        );
        assert!(!note.path.exists());
        assert!(list_notes(dir.path()).is_empty());
        // iter-25-S SM1: with no file left, the editor says so.
        assert_eq!(draft.state, DraftState::MISSING);
        assert_eq!(draft.body.as_str(), "Start\n");
        draft.undo_dropped();
        assert_eq!(draft.body.as_str(), "My words\n");
        assert!(!note.path.exists());
        // Discard, edit, Save: nothing is written at the old path.
        draft.discard();
        draft
            .body
            .own(|body| body.push_str("Typed after discard\n"));
        draft.edited();
        draft.save();
        assert_eq!(draft.state, DraftState::MISSING);
        assert!(!note.path.exists());
    }

    #[test]
    fn a_note_whose_file_went_is_saved_again_under_a_new_id() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(4, "", "Start\n")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        // Renamed in Obsidian.
        fs::create_dir_all(dir.path().join("Past")).unwrap();
        let renamed = dir.path().join("Past/Renamed.md");
        fs::rename(&note.path, &renamed).unwrap();
        let _ = draft.body.own(|body| body.replace("My words\n"));
        draft.edited();
        draft.save();
        assert_eq!(
            draft.state,
            DraftState::Missing {
                moved_to: Some(renamed.clone()),
                save_again_error: None
            }
        );
        assert!(draft.needs_attention() && draft.unsaved());
        assert!(!note.path.exists());

        // A move without an edit needs no conflict choice.
        let original = draft.based_on().cloned();
        let mut unchanged = draft.clone();
        unchanged.discard();
        unchanged.undo_dropped();
        unchanged.save();
        assert_eq!(unchanged.state, DraftState::Saved);
        assert_eq!(unchanged.path, renamed);
        assert!(fs::read_to_string(&renamed).unwrap().contains("My words"));
        assert!(!note.path.exists());
        fs::write(&renamed, original.as_ref().unwrap().as_str()).unwrap();

        let mut moved = draft.clone();
        moved.save_moved();
        assert_eq!(moved.state, DraftState::Saved);
        assert_eq!(
            parse_note(&renamed, &fs::read_to_string(&renamed).unwrap())
                .unwrap()
                .id,
            note.id
        );
        assert!(!note.path.exists());

        // Discard names itself, so its Undo says Undo discard, not Undo reload. It writes
        // nothing: the moved file keeps its text, and no file comes back at the old path.
        // iter-25-S SM1: Discard follows the moved file, with the words it holds now (here an
        // outside edit), and later saves go there.
        let moved_text = fs::read_to_string(&renamed)
            .unwrap()
            .replace("My words", "Moved words");
        fs::write(&renamed, &moved_text).unwrap();
        let mut discarded = draft.clone();
        discarded.discard();
        assert!(!note.path.exists());
        assert_eq!(fs::read_to_string(&renamed).unwrap(), moved_text);
        let kept = |draft: &Draft| {
            matches!(&draft.dropped, Some(Dropped::Discarded(undo))
            if undo.parts() == ("My words\n", original.as_ref(), None))
        };
        assert!(kept(&discarded));
        assert_eq!(discarded.path, renamed);
        assert_eq!(discarded.state, DraftState::Clean);
        assert_eq!(discarded.body.as_str(), "Moved words\n");
        // Review of PR 255, item 2: the moved file is edited outside; the disk timer follows it
        // (twice, the second time with nothing new). The outside words show, and the discarded
        // words stay recoverable; their Undo meets the conflict choice, not a silent write.
        let mut followed = discarded.clone();
        let edited_text = moved_text.replace("Moved words", "Edited in Obsidian");
        fs::write(&renamed, &edited_text).unwrap();
        followed.follow_disk();
        followed.follow_disk();
        assert_eq!(followed.body.as_str(), "Edited in Obsidian\n");
        assert!(kept(&followed));
        // Review A item 1: at Undo the file's properties cannot be read (a sync mid-way); then
        // the sync puts back the followed words and the DM selects another session (a flush,
        // which saves). Undo still gives the choice: no save writes the discarded words over
        // the outside ones.
        let mut mid_sync = followed.clone();
        let malformed = edited_text.replacen("---\n", "---\nweather: [\n", 1);
        assert!(parse_note(&renamed, &malformed).is_none());
        fs::write(&renamed, &malformed).unwrap();
        mid_sync.undo_dropped();
        assert!(mid_sync.state.is_conflict());
        fs::write(&renamed, &edited_text).unwrap();
        mid_sync.save();
        assert_eq!(fs::read_to_string(&renamed).unwrap(), edited_text);
        assert!(mid_sync.state.is_conflict());
        followed.undo_dropped();
        assert_eq!(followed.body.as_str(), "My words\n");
        assert!(followed.state.is_conflict());
        followed.save();
        assert_eq!(fs::read_to_string(&renamed).unwrap(), edited_text);
        fs::write(&renamed, &moved_text).unwrap();
        let mut typed = discarded.clone();
        typed
            .body
            .own(|body| body.push_str("Typed after discard\n"));
        typed.edited();
        typed.save();
        assert_eq!(typed.state, DraftState::Saved);
        assert!(!note.path.exists());
        assert!(
            fs::read_to_string(&renamed)
                .unwrap()
                .contains("Moved words\nTyped after discard")
        );
        fs::write(&renamed, &moved_text).unwrap();
        discarded.undo_dropped();
        assert_eq!(discarded.body.as_str(), "My words\n");
        assert_eq!(discarded.dropped, None);
        assert!(!note.path.exists());
        assert_eq!(fs::read_to_string(&renamed).unwrap(), moved_text);
        // The moved note changed before Discard. Neither Save nor recovery can replace it.
        discarded.save();
        assert_eq!(
            discarded.disk(),
            Some(moved_text.as_str()),
            "Undo discard protects an edited move"
        );
        let mut recovered =
            FileDraft::recover(&renamed, SessionNote, Some(note.id), discarded.backup()).unwrap();
        drop(recovered.save());
        assert_eq!(recovered.disk(), Some(moved_text.as_str()));
        assert_eq!(fs::read_to_string(&renamed).unwrap(), moved_text);
        assert!(discarded.overwrite().is_some());
        assert_eq!(discarded.state, DraftState::Saved);
        assert!(!note.path.exists());
        assert!(fs::read_to_string(&renamed).unwrap().contains("My words"));
        fs::write(&renamed, &moved_text).unwrap();
        // A moved file that no longer holds this note is not followed.
        let mut other = draft.clone();
        let other_text = moved_text.replace(&note.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&renamed, &other_text).unwrap();
        other.discard();
        assert_eq!(other.path, note.path);
        assert_eq!(other.state, DraftState::MISSING);
        assert_eq!(fs::read_to_string(&renamed).unwrap(), other_text);
        fs::write(&renamed, &moved_text).unwrap();

        draft.save_again();
        assert_eq!(draft.state, DraftState::Saved);
        let id = draft.restored.unwrap();
        assert_ne!(id, note.id);
        let notes = list_notes(dir.path());
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().any(|n| n.id == id && n.path == note.path));
        assert!(notes.iter().any(|n| n.id == note.id && n.path == renamed));
        assert!(
            fs::read_to_string(&note.path)
                .unwrap()
                .ends_with("My words\n")
        );
        // Z4: the draft is made anew for the new identity, so the next edit saves to it.
        draft.body.own(|body| body.push_str("A second bell.\n"));
        draft.edited();
        draft.save();
        assert_eq!(draft.state, DraftState::Saved, "Z4: the next edit saves");
        assert!(
            fs::read_to_string(&note.path)
                .unwrap()
                .ends_with("A second bell.\n")
        );
    }

    #[test]
    fn a_clean_draft_follows_the_disk_and_an_edit_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        let undo = draft
            .apply(note.id, Apply::Now, |words| Some(format!("{words}Sedge\n")))
            .unwrap();
        let written = fs::read_to_string(&note.path).unwrap();
        let concurrent = written.replace('\n', "\r\n");
        fs::write(&note.path, &concurrent).unwrap();
        let result = undo.undo(&mut draft);
        assert!(
            result.is_err() && fs::read_to_string(&note.path).unwrap() == concurrent,
            "Undo must refuse a raw change since the action, got {result:?}"
        );
        let outside = fs::read_to_string(&note.path)
            .unwrap()
            .replace("Start", "Elsewhere");
        fs::write(&note.path, &outside).unwrap();
        draft.follow_disk();
        assert!(draft.body.contains("Elsewhere"));
        let _ = draft.body.own(|body| body.replace("Mine"));
        draft.edited();
        fs::write(&note.path, "---\nsession_id: x\n---\nAgain").unwrap();
        draft.follow_disk();
        assert_eq!(draft.body.as_str(), "Mine");
    }

    #[test]
    fn words_go_under_what_happened_or_at_the_end() {
        let mut note = "# Title\n\n## What happened\n\nWe met.\n\n\n## Next\n\nLater.\n".to_owned();
        insert_in_note(&mut note, "[[Timeline#^a|Rest]]");
        assert_eq!(
            note,
            "# Title\n\n## What happened\n\nWe met.\n\n[[Timeline#^a|Rest]]\n\n## Next\n\nLater.\n"
        );
        let mut last = "## What happened\n".to_owned();
        insert_in_note(&mut last, "A");
        assert_eq!(last, "## What happened\n\nA\n");
        let mut none = "Free text\n\n".to_owned();
        insert_in_note(&mut none, "A");
        assert_eq!(none, "Free text\n\nA\n");
        let mut empty = String::new();
        insert_in_note(&mut empty, "A");
        assert_eq!(empty, "A\n");
        // A longer heading that starts the same way is not this one.
        let mut other = "## What happened later\n\nX\n".to_owned();
        insert_in_note(&mut other, "A");
        assert!(other.ends_with("X\n\nA\n"), "{other}");
    }

    #[test]
    fn a_table_note_starts_on_a_fresh_line_under_what_happened() {
        use splat_content_ui::note_editor::{NoteModel, Taken, ViewSelection};

        let write = |body: &str, words: &str| {
            let mut note = NoteModel::new(body);
            let revision = note.revision();
            note.open_line(fresh_line_in_note(body));
            note.settle();
            assert_eq!(note.source(), body);
            assert_eq!(note.revision(), revision);
            let view = note.display().unwrap();
            let range = view.selection.range();
            let after = range.start + words.len();
            let mut text = view.text.to_owned();
            text.replace_range(range.clone(), words);
            assert!(matches!(
                note.take_display(&text, ViewSelection::of(after..after, false), Some(range)),
                Taken::Edited(_)
            ));
            let caret = note.selection().unwrap().head.get();
            assert!(note.source()[..caret].ends_with(words));
            note.source().to_owned()
        };
        let example = "## What happened\n\nA puzzle read:\n\n```python\n# Read the dial\nturn = 2\n```\n\nThe dial broke.\n\n## Open threads\n";
        let journal = write(example, "A kite rose.");
        assert!(
            journal.contains("The dial broke.\n\nA kite rose."),
            "the fresh line opens after the code block: {journal}"
        );
        let template = "# Title\n\n## What happened\n\n\n\n## Open threads\n\n";
        let line = fresh_line_in_note(template);
        assert_eq!((line.before, line.then), ("", ""));
        assert_eq!(&template[..line.at], "# Title\n\n## What happened\n\n");

        for blanks in ["\n", "\n\n", "\n\n\n", "\n\n\n\n"] {
            let tight = format!("## What happened{blanks}## Next\n");
            assert_eq!(write(&tight, "Été"), "## What happened\n\nÉté\n\n## Next\n");
        }
        for plain in ["Été", "Été\n", "Été\n\n"] {
            assert_eq!(write(plain, "水"), "Été\n\n水");
        }
        assert_eq!(write("Été  \n", "A"), "Été  \n\nA");
        assert_eq!(write("", "A"), "A");

        // A second note, and a third, never join the heading that follows.
        let mut note = template.to_owned();
        for words in ["First note.", "Second note.", "Third note."] {
            note = write(&note, words);
        }
        assert_eq!(
            note,
            "# Title\n\n## What happened\n\nFirst note.\n\nSecond note.\n\nThird note.\n\n## Open threads\n\n"
        );
    }

    #[test]
    fn a_summary_nested_in_a_note_keeps_the_notes_sections() {
        let mut note = "## What happened\n\nWe met.\n\n## Open threads\n\n".to_owned();
        insert_in_note(
            &mut note,
            &nested_in_note("> A draft.\n\n## Recap\n\nA rest.\n"),
        );
        assert_eq!(
            note,
            "## What happened\n\nWe met.\n\n> A draft.\n\n### Recap\n\nA rest.\n\n## Open threads\n\n"
        );
        // A later note still finds the end of the section, after the nested heading.
        let line = fresh_line_in_note(&note);
        let before = format!("{}{}", &note[..line.at], line.before);
        assert!(before.ends_with("A rest.\n\n"), "{before}");
    }

    #[test]
    fn the_reader_leaves_out_only_what_the_page_already_shows() {
        let note = Note {
            id: Uuid::from_u128(1),
            number: 2,
            title: "Bridge".into(),
            date: "2026-11-01".into(),
            path: "a.md".into(),
            also: Vec::new(),
        };
        let body = "# Session 2: Bridge\n\n2026-11-01, The Marches\n\n## What happened\n";
        assert_eq!(
            &body[editor_body_start(body, &note, "The Marches")..],
            "## What happened\n"
        );
        let joined = "# Session 2: Bridge\n\n2026-11-01\nMara found the key.\n";
        assert_eq!(
            &joined[editor_body_start(joined, &note, "The Marches")..],
            "2026-11-01\nMara found the key.\n",
            "keep a paragraph that continues after the date"
        );
        assert_eq!(
            without_own_heading(body, &note, "The Marches"),
            "## What happened\n"
        );
        let indented = body.replace("## What happened", "  ## What happened");
        assert_eq!(
            without_own_heading(&indented, &note, "The Marches"),
            "  ## What happened\n"
        );
        // A heading the DM wrote stays, and so does a date line under it.
        let own = "# Our night\n\n2026-11-01\n";
        assert_eq!(without_own_heading(own, &note, "The Marches"), own);
    }

    #[test]
    fn reading_leaves_out_empty_headings_and_keeps_filled_ones() {
        let text = "## Recap\n\n\n## Plan\n\nGo north.\n\n## People\n\n### Friends\n\n## Loot\n\n";
        assert_eq!(without_empty_sections(text), "## Plan\n\nGo north.\n");
        // A heading whose subheading has words is not empty.
        assert_eq!(
            without_empty_sections("## People\n\n### Friends\n\nHobb.\n"),
            "## People\n\n### Friends\n\nHobb.\n"
        );
    }

    #[test]
    fn a_section_is_found_by_its_heading() {
        let body = "## What happened\n\nA fight.\n\n## Open threads\n\nWho burned the ropes?\n";
        assert_eq!(section_text(body, "What happened").unwrap(), "A fight.");
        assert_eq!(
            section_text(body, "Open threads").unwrap(),
            "Who burned the ropes?"
        );
        assert_eq!(
            section_text("## What happened\n\n\n", "What happened"),
            None
        );
        assert_eq!(section_text(body, "Loot"), None);
        // Any level, marks and blanks around the text left out; the section ends at a heading
        // of its level or higher.
        let deeper = "# T\n### What happened ##\nA.\n#### Sub\nB.\n## Next\nC.\n";
        assert_eq!(
            section_text(deeper, "What happened").unwrap(),
            "A.\n#### Sub\nB."
        );
        assert_eq!(
            section_text("## What happened later\nA.\n", "What happened"),
            None
        );
        // A heading is a block of the note's parse: not a `#` line in a code block, a quote or
        // a list item. A setext heading is one.
        let blocks = "## What happened\n\n```\n# Dial\n```\n    # Indented\n> # Quoted\n- # Listed\n\nA.\n\nOpen threads\n---\nB.\n";
        assert_eq!(
            section_text(blocks, "What happened").unwrap(),
            "```\n# Dial\n```\n    # Indented\n> # Quoted\n- # Listed\n\nA."
        );
        assert_eq!(section_text(blocks, "Open threads").unwrap(), "B.");
        assert_eq!(section_text(blocks, "Dial"), None);
        // Nor a `#` line in a hidden comment, which no reader shows.
        let commented = "## What happened\n\nA.\n\n%%\n## Open threads\n%%\n\nB.\n";
        assert_eq!(section_text(commented, "Open threads"), None);
        assert_eq!(
            section_text(commented, "What happened").as_deref(),
            Some("A.\n\n%%\n## Open threads\n%%\n\nB.")
        );
        // #990: a heading is matched by its words as the Reader shows them (`Heading::words`):
        // inline marks are no words, and a run of blanks, a no-break space too, is one space.
        // The Notes panel's part starts there.
        for heading in [
            "## **What happened**",
            "## What\u{a0}happened",
            "## *What*  `happened`",
            "## What happened\t",
        ] {
            let body = format!("Plan.\n\n{heading}\n\nA.\n\n# Next\n\nB.\n");
            assert_eq!(
                section_text(&body, "What happened").as_deref(),
                Some("A."),
                "{heading:?}"
            );
            assert_eq!(notes_part_start(&body), "Plan.\n\n".len(), "{heading:?}");
        }
        assert_eq!(
            section_text("## What happened\n\nA.\n", "What\u{a0}happened").as_deref(),
            Some("A.")
        );
        // The words are the parse's own, read once in the heading; a name is never read as
        // Markdown. A setext heading keeps the hashes the Reader shows, and `*Traps*` in a code
        // span is not `Traps`.
        let hashes = "What happened ##\n---\nNot here.\n\n## What happened\n\nA.\n";
        assert_eq!(section_text(hashes, "What happened").as_deref(), Some("A."));
        assert_eq!(
            notes_part_start(hashes),
            hashes.find("## What happened").unwrap(),
            "the Notes panel starts at the heading the Reader shows as What happened"
        );
        let traps = "## Traps\n\nPit.\n\n## `*Traps*`\n\nGlyph.\n";
        assert_eq!(
            section_text(traps, "*Traps*").as_deref(),
            Some("Glyph."),
            "a chosen heading opens itself"
        );
        assert_eq!(section_text(traps, "Traps").as_deref(), Some("Pit."));
        // A heading's name matches without regard to case, as Obsidian resolves a heading link.
        for (heading, name) in [
            ("## plan for tonight", "Plan for tonight"),
            ("## Plan For Tonight", "Plan for tonight"),
            ("### what happened", "What happened"),
            ("## WHAT Happened", "What happened"),
            ("## loot and rewards", "Loot and rewards"),
            ("## Loot And Rewards", "Loot and rewards"),
        ] {
            let body = format!("{heading}\n\nA.\n\n# Next\n\nB.\n");
            assert_eq!(
                section_text(&body, name).as_deref(),
                Some("A."),
                "{heading}"
            );
        }
    }

    use proptest::strategy::Strategy as _;

    proptest::proptest! {
        /// For any note: each heading and each section lies inside the note, on its character
        /// boundaries; a section's words start where its heading ends; two sections of one
        /// level do not overlap; no lookup and no insert panics; and a scene or a rewards block
        /// that an act writes is one the plan's or the rewards' reader lists. It does not check
        /// that an act refuses a span in a code block (the cases in
        /// `a_task_line_of_the_plan_is_a_scene_line_and_changes_alone`,
        /// `a_plan_line_goes_under_the_plan_heading`, `a_rewards_block_and_its_undo_are_exact_fragments`
        /// and `carry_over_adds_each_part_once_and_its_undo_is_the_exact_inverse` do), nor where
        /// Read splits its words at the plan's summary.
        #[test]
        fn sections_lie_inside_the_note(parts in proptest::collection::vec(
            proptest::prop_oneof![
                proptest::sample::select(vec![
                    "# What happened", "## What happened", "### What happened ##", "## Plan for tonight",
                    "## Plan for tonight ", "#", "##", "What happened", "---", "===", "```", "~~~",
                    "    # Indented", "> # Quoted", "- # Listed", "1. ## Numbered", "<div>",
                    "# Read the dial", "", "A kite rose.", "é", "\t# Tab", "#tag",
                ]).prop_map(str::to_owned),
                "[#=\\-` >ée\t]{0,6}",
            ],
            0..24,
        ), ending in proptest::sample::select(vec!["\n", "\r\n"])) {
            let body = parts.join(ending);
            let found = headings(&body);
            let mut last_end = 0;
            for heading in found.iter() {
                proptest::prop_assert!(heading.lines.start >= last_end);
                proptest::prop_assert!(body.get(heading.lines.clone()).is_some());
                proptest::prop_assert!(body.get(heading.text.clone()).is_some());
                proptest::prop_assert!(heading.lines.start <= heading.text.start);
                proptest::prop_assert!(heading.text.end <= heading.lines.end);
                last_end = heading.lines.end;
            }
            let mut sections: Vec<(u8, Section)> = Vec::new();
            for heading in found.iter() {
                let name = heading.words.as_str();
                let section = found.section(name).expect("a heading names a section");
                proptest::prop_assert!(body.get(section.heading.clone()).is_some());
                proptest::prop_assert!(body.get(section.words.clone()).is_some());
                proptest::prop_assert_eq!(section.heading.end, section.words.start);
                let level = found
                    .iter()
                    .find(|other| other.lines == section.heading)
                    .map(|other| other.level)
                    .expect("its heading");
                for (other_level, other) in &sections {
                    if *other_level == level && other.heading != section.heading {
                        proptest::prop_assert!(
                            other.words.end <= section.heading.start
                                || section.words.end <= other.heading.start
                        );
                    }
                }
                sections.push((level, section));
            }
            for name in ["What happened", "Plan for tonight", "Nothing"] {
                let _ = section_text(&body, name);
            }
            let _ = (plan_lines(&body), without_empty_sections(&body), nested_in_note(&body));
            let _ = parts_of(&body);
            // A scene and a plan line: written only where the plan's reader shows them.
            if let Ok(scened) = add_scene(&body, "A scene") {
                // Independent of the plan's reader (which also lists task lines in a code
                // block): the generator never makes this line, so its one place is the
                // inserted scene, and that place is in no code block.
                let at = scened.find("- [ ] A scene").unwrap();
                proptest::prop_assert!(
                    !headings(&scened).code().iter().any(|code| code.contains(&at)),
                    "a scene written outside every code block"
                );
                proptest::prop_assert!(plan_lines(&scened).iter().any(
                    |line| matches!(line, PlanLine::Task(task) if task.words == "A scene")
                ));
            }
            let mut inserted = body.clone();
            if insert_in_plan(&mut inserted, "- [ ] A scene").is_err() {
                proptest::prop_assert_eq!(&inserted, &body);
            }
            let _ = fresh_line_in_note(&body);
            // Read's plan summary: every plan line counts as planned, so it cuts and replaces
            // the plan's ranges without a panic (`compact_plan_for_reading`).
            let planned = section_text(&body, PLAN).unwrap_or_default();
            let scenes: Vec<&str> = planned.lines().map(str::trim_end).collect();
            for beside in [false, true] {
                let _ = page::compact_plan_for_reading(&body, &[], &[], &scenes, beside);
            }
            // Add rewards: a block it writes stands under Loot and rewards, read back.
            let block = RewardsBlock {
                id: "t-k".into(),
                block: "- [[Timeline#^t-k|Kite]]\n  - Chalk\n".into(),
            };
            // The file as Splat keeps it: its properties, then the words.
            let file = format!("---\nsession_number: 1\n---\n{body}");
            if let Ok((rewarded, at)) = rewards_file(&file, std::slice::from_ref(&block)) {
                // Its place is in the words after the properties.
                let words = body_of(&rewarded);
                proptest::prop_assert_eq!(&words[at..at + block.block.len()], block.block.as_str());
                proptest::prop_assert!(
                    listed_references(words).contains("t-k")
                        && section_text(words, REWARDS)
                            .is_some_and(|under| under.contains("[[Timeline#^t-k|Kite]]"))
                );
            }
        }
    }

    #[test]
    fn links_are_read_as_names_and_as_words() {
        let text =
            "See [[Ashfall Crossing]], [[Hobb|the miller]] and [[Timeline#^t-1|Day 1]]. [[Hobb]]";
        assert_eq!(linked_names(text), vec!["Ashfall Crossing", "Hobb"]);
        assert_eq!(
            each_linked_name(text),
            vec!["Ashfall Crossing", "Hobb", "Hobb"]
        );
        assert_eq!(
            plain_links("See [[Ashfall Crossing]] and [[Hobb|the miller]], [[open"),
            "See Ashfall Crossing and the miller, [[open"
        );
    }

    #[test]
    fn a_plan_line_goes_under_the_plan_heading() {
        let mut body = "## Plan for tonight\n\n\n\n## What happened\n\n".to_owned();
        insert_in_plan(&mut body, "[[A]]").unwrap();
        insert_in_plan(&mut body, "[[B]]").unwrap();
        assert_eq!(
            body,
            "## Plan for tonight\n\n[[A]]\n[[B]]\n\n## What happened\n\n"
        );
        let mut other = "## Next time\n\n".to_owned();
        insert_in_plan(&mut other, "[[A]]").unwrap();
        assert!(other.contains("[[A]]"));
        // A code block above the plan that is not closed: the line would be code. Read back,
        // nothing is written and the reason comes back.
        let fenced =
            "## Recap of last time\n\n```\nsignal\n\n## Plan for tonight\n\n- [[Bridge]]\n";
        let mut words = fenced.to_owned();
        assert_eq!(
            insert_in_plan(&mut words, "- [[Hobb]]"),
            Err(NotShown {
                section: PLAN,
                in_code: true
            }),
            "a plan line in a code block is refused"
        );
        assert_eq!(words, fenced);
        // The same with the open code block inside the plan.
        let inside = "## Plan for tonight\n\n```\nsignal\n";
        let mut words = inside.to_owned();
        assert_eq!(
            insert_in_plan(&mut words, "- [[Hobb]]"),
            Err(NotShown {
                section: PLAN,
                in_code: true
            }),
            "a plan line in a code block in the plan is refused"
        );
        assert_eq!(words, inside);
    }

    /// T12.10: a task line is a scene line, a plain or nested line is not, and a tick, a removal
    /// and a new scene change only their own line.
    #[test]
    fn a_task_line_of_the_plan_is_a_scene_line_and_changes_alone() {
        let checked = "## Plan for tonight\n- [x]  x  <!-- splat:check journey=t-road -->\n";
        let PlanLine::Task(task) = &plan_lines(checked)[0] else {
            panic!("task")
        };
        let edit = task.edit_in(checked).unwrap();
        assert_eq!(edit.start, checked.find("x  <!--").unwrap());
        assert_eq!(&checked[edit], "x");
        assert_eq!(task.edit_in(&checked.replace("[x]", "[ ]")), None);
        let body = "## Plan for tonight\n\n- [[Bridge]]\n- [ ] [[Captain Varra]]\n  - [ ] nested\n* [x] The miller is the informer\n- [] not a box\n1. [ ] numbered\n\n## What happened\n\n- [ ] Not the plan\n";
        let lines = plan_lines(body);
        let tasks: Vec<_> = lines
            .iter()
            .filter_map(|line| match line {
                PlanLine::Task(task) => Some((task.at, task.done, task.words.as_str())),
                PlanLine::Links(_) => None,
            })
            .collect();
        assert_eq!(
            tasks,
            [
                (3, false, "[[Captain Varra]]"),
                (5, true, "The miller is the informer")
            ]
        );
        assert_eq!(
            lines.len(),
            6,
            "every other line of the plan keeps its links"
        );
        assert!(lines.contains(&PlanLine::Links(vec!["Bridge".into()])));
        // #991: a task line in a code block, fenced with backticks or tildes, is no plan line.
        let fenced = "## Plan for tonight\n\n- [ ] Ride north\n```\n- [ ] Meet Wren\n```\n~~~md\n- [x] Bell checked\n~~~\n- [ ] Ride south\n";
        let listed: Vec<_> = plan_lines(fenced)
            .into_iter()
            .map(|line| match line {
                PlanLine::Task(task) => (task.at, task.words),
                PlanLine::Links(links) => (usize::MAX, links.join(",")),
            })
            .collect();
        assert_eq!(
            listed,
            [(2, "Ride north".to_owned()), (9, "Ride south".to_owned())],
            "the plan lists only lines outside code blocks"
        );

        let tick = change_line(
            body,
            3,
            "- [ ] [[Captain Varra]]",
            Some(&ticked("- [ ] [[Captain Varra]]", true)),
        )
        .unwrap();
        assert_eq!(tick.len(), body.len());
        assert_eq!(
            tick.chars()
                .zip(body.chars())
                .filter(|(a, b)| a != b)
                .count(),
            1,
            "a tick changes one character"
        );
        assert!(tick.contains("- [x] [[Captain Varra]]\n"));
        assert_eq!(
            ticked("* [x] The miller is the informer", false),
            "* [ ] The miller is the informer"
        );

        // Two lines with the same words: the act changes the one at its own place, and a place
        // that holds other words now changes nothing, even when another line reads the same.
        let twice = "## Plan for tonight\n\n- [ ] A\n- [[Bridge]]\n- [ ] A\n";
        assert_eq!(
            change_line(twice, 4, "- [ ] A", None).unwrap(),
            "## Plan for tonight\n\n- [ ] A\n- [[Bridge]]\n"
        );
        assert_eq!(change_line(twice, 2, "- [ ] B", None), None);
        assert_eq!(change_line(twice, 3, "- [ ] A", None), None);
        assert_eq!(change_line(twice, 9, "- [ ] A", None), None);

        assert_eq!(
            add_scene(
                "## Plan for tonight\n\n- [[Bridge]]\n\n## What happened\n",
                "  Meet\nHobb "
            )
            .unwrap(),
            "## Plan for tonight\n\n- [[Bridge]]\n- [ ] Meet Hobb\n\n## What happened\n"
        );
        assert_eq!(
            add_scene("# Session 1\n\nWords.\n", "Meet Hobb").unwrap(),
            "# Session 1\n\nWords.\n\n## Plan for tonight\n\n- [ ] Meet Hobb\n"
        );
        assert_eq!(
            add_scene(
                "## Recap of last time\n\n```\nsignal\n\n## Plan for tonight\n\n- [[Bridge]]\n",
                "Meet Hobb"
            ),
            Err(NotShown {
                section: PLAN,
                in_code: true
            }),
            "a scene in a code block is refused"
        );
        // The same scene already above the open code block: the new copy's own span decides.
        let doubled = BUILT_IN_TEMPLATES[0].1.replace(
            "## Plan for tonight\n",
            "## Plan for tonight\n\n- [ ] Meet Wren\n\n```\nMap key\n",
        );
        assert!(
            add_scene(&doubled, "Meet Wren").is_err(),
            "an earlier copy does not make the new scene show"
        );
    }

    #[test]
    fn fmt_f1_empty_session_title_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Body")).unwrap();
        assert!(
            !fs::read_to_string(&note.path)
                .unwrap()
                .contains("session_title:")
        );
        let titled = update_details(&note, "Title", "2026-11-03", 1, "The Marches").unwrap();
        let cleared = update_details(&titled, "", "2026-11-03", 1, "The Marches").unwrap();
        assert!(
            !fs::read_to_string(&cleared.path)
                .unwrap()
                .contains("session_title:")
        );
    }

    #[test]
    fn a_text_divides_at_time_headings_and_loses_nothing() {
        let text =
            "> A note.\n\n## 00:00:00\n\nOne.\n\n## People\n\nTwo.\n\n## 00:10:00\n\nThree.\n";
        let parts = parts_of(text);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0, "00:00:00");
        assert_eq!(parts[1].0, "00:10:00");
        assert_eq!(parts[0].1.clone() + &parts[1].1, text);
        assert_eq!(parts_of("No times.\n").len(), 1);
        assert_eq!(parts_of("").len(), 1);
    }

    #[test]
    fn crlf_notes_keep_their_frontmatter() {
        let text = "---\r\nsession_id: 00000000-0000-0000-0000-000000000005\r\n---\r\nBody\r\n";
        let (front, body) = split_note(text).unwrap();
        assert!(front.ends_with("---\r\n"));
        assert_eq!(body, "Body\r\n");
        assert_eq!(
            parse_note(Path::new("a.md"), text).unwrap().id,
            Uuid::from_u128(5)
        );
    }

    #[test]
    fn a_rule_inside_the_frontmatter_value_does_not_end_it() {
        let (front, body) = split_note("---\na: 1\n---not the end\n---\nBody").unwrap();
        assert_eq!(front, "---\na: 1\n---not the end\n---\n");
        assert_eq!(body, "Body");
        assert_eq!(body_of("no frontmatter"), "no frontmatter");
    }

    #[test]
    fn templates_list_the_campaigns_own_first_and_replace_a_built_in_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(list_templates(dir.path()).len(), BUILT_IN_TEMPLATES.len());
        create_template(dir.path(), "Downtime", "Between adventures").unwrap();
        create_template(dir.path(), "Short notes", "My version").unwrap();
        let templates = list_templates(dir.path());
        let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Downtime", "Short notes", "Standard session"]);
        assert_eq!(templates[1].body.as_ref().unwrap().source, "My version");
        assert!(templates[2].path.is_none());
        let error = create_template(dir.path(), "Downtime", "Again").unwrap_err();
        assert!(error.contains("already exists"));
        assert!(create_template(dir.path(), "///", "x").is_err());
    }

    #[test]
    fn moving_storage_keeps_every_file_and_refuses_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign {
            id: Uuid::from_u128(9),
            name: "Marches".into(),
            path: dir.path().to_owned(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        };
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        let old = open_folder(&campaign).unwrap();
        let note = create_note(&old, &new_note(1, "The Bridge", "My words.")).unwrap();
        let relative = [
            note.path.strip_prefix(&old).unwrap().to_path_buf(),
            PathBuf::from("Timeline.md"),
            PathBuf::from("Templates/Own.md"),
            PathBuf::from("Recordings/session/audio.wav"),
            PathBuf::from("Recordings/session/audio.transcript.md"),
        ];
        for path in &relative[1..] {
            fs::create_dir_all(old.join(path).parent().unwrap()).unwrap();
            fs::write(old.join(path), format!("kept {}", path.display())).unwrap();
        }
        fs::write(old.join("Other.md"), "Not a session note.").unwrap();
        let originals: Vec<_> = relative
            .iter()
            .map(|path| fs::read(old.join(path)).unwrap())
            .collect();
        let new = dir.path().join("Evenings");
        fs::create_dir_all(new.join("Templates")).unwrap();
        fs::write(new.join("Templates/Own.md"), "Existing template").unwrap();
        assert!(
            move_storage(&campaign, "Evenings")
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(folder(&campaign).unwrap(), old);
        assert!(note.path.exists());
        assert_eq!(
            fs::read_to_string(new.join("Templates/Own.md")).unwrap(),
            "Existing template"
        );
        fs::remove_file(new.join("Templates/Own.md")).unwrap();
        assert_eq!(move_storage(&campaign, "Evenings").unwrap().0, new);
        assert_eq!(folder(&campaign).unwrap(), new);
        for (path, bytes) in relative.iter().zip(originals) {
            assert_eq!(fs::read(new.join(path)).unwrap(), bytes.clone());
            assert!(!old.join(path).exists());
        }
        assert!(old.join("Other.md").exists());
        // Round 30 B7e: a move the system refuses after one file moved: the move and its
        // rollback say plain words, never the system's; the folder setting stays; every file
        // keeps its bytes in one of the two folders.
        let kept: Vec<_> = relative
            .iter()
            .map(|path| fs::read(new.join(path)).unwrap())
            .collect();
        FAILING_TRANSFERS.with(|failing| failing.set(Some((1, 13, FailAt::Start))));
        let refused = move_storage(&campaign, "Mornings").unwrap_err();
        FAILING_TRANSFERS.with(|failing| failing.set(None));
        // Review F2 of PR 431: the refused move and the refused return each say where their
        // file is now, and the setting's folder is named.
        assert!(
            refused.contains("was not moved. It is still in Evenings. No permission to save.")
                && refused.contains("was not moved back. It is still in Mornings. No permission")
                && refused.contains(
                    "The session folder is still Evenings. Move the files named above back into \
                     it, or choose Mornings again."
                )
                && !refused.contains("os error")
                && !refused.contains("Permission denied"),
            "{refused}"
        );
        assert_eq!(folder(&campaign).unwrap(), new);
        let mornings = dir.path().join("Mornings");
        for (path, bytes) in relative.iter().zip(kept) {
            let here = fs::read(new.join(path)).ok();
            let there = fs::read(mornings.join(path)).ok();
            assert!(
                here.as_ref() == Some(&bytes) || there.as_ref() == Some(&bytes),
                "{} kept its bytes",
                path.display()
            );
        }
        // Review F1 of PR 431: the scan before a move says plain words: a folder it may not
        // read, and a note that is not text. Nothing moves, and the bytes stay.
        FAILING_SCAN.with(|code| code.set(Some(13)));
        let refused = move_storage(&campaign, "Nights").unwrap_err();
        FAILING_SCAN.with(|code| code.set(None));
        assert_eq!(
            refused,
            "Not moved. Splat has no permission to read Evenings. Give your user account \
             permission to read the file."
        );
        fs::write(new.join("Bad.md"), [0xff, 0xfe, b'\n']).unwrap();
        let refused = move_storage(&campaign, "Nights").unwrap_err();
        assert_eq!(
            refused,
            "Not moved. Splat cannot read Bad.md as text. Splat reads notes as UTF-8 text. Open \
             the file in a text editor and save it as UTF-8 text, or restore it from a backup."
        );
        assert_eq!(fs::read(new.join("Bad.md")).unwrap(), [0xff, 0xfe, b'\n']);
        assert!(!dir.path().join("Nights").exists());
        assert_eq!(folder(&campaign).unwrap(), new);
    }

    #[test]
    fn the_folder_comes_from_the_manifest_and_stays_inside_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign {
            id: Uuid::from_u128(9),
            name: "Marches".into(),
            path: dir.path().to_owned(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        };
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        assert_eq!(folder(&campaign).unwrap(), dir.path().join(DEFAULT_FOLDER));
        assert_eq!(
            save_folder(&campaign, "D20.42.22 Sessions").unwrap(),
            dir.path().join("D20.42.22 Sessions")
        );
        assert_eq!(
            folder(&campaign).unwrap(),
            dir.path().join("D20.42.22 Sessions")
        );
        assert!(save_folder(&campaign, "../outside").is_err());
        assert!(save_folder(&campaign, "  ").is_err());
        assert_eq!(folder_setting(&campaign).unwrap(), "D20.42.22 Sessions");
    }

    #[test]
    fn recordings_list_newest_first_with_what_was_made_from_them() {
        let dir = tempfile::tempdir().unwrap();
        let session = Uuid::from_u128(3);
        let folder = recordings_folder(dir.path(), session);
        fs::create_dir_all(&folder).unwrap();
        let wav = crate::recording::wav_bytes(&[0; 32_000]);
        fs::write(folder.join("2026-11-01 19-00.wav"), &wav).unwrap();
        fs::write(folder.join("2026-11-01 21-00.wav"), &wav).unwrap();
        fs::write(folder.join("2026-11-01 21-00.transcript.md"), "x").unwrap();
        fs::write(
            folder.join("2026-11-01 21-00.state.txt"),
            "Failed at part 3 of 24: busy",
        )
        .unwrap();
        let list = list_recordings(dir.path(), session);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "2026-11-01 21-00");
        assert_eq!(list[0].seconds, Some(2));
        assert!(list[0].transcript && !list[0].summary);
        assert_eq!(
            list[0].status.as_deref(),
            Some("Failed at part 3 of 24: busy")
        );
        assert!(!list[1].transcript);
        let (partial, problem) = recording_entries(
            &folder,
            session,
            [
                Ok(list[0].path.clone()),
                Err(std::io::ErrorKind::PermissionDenied.into()),
                Ok(list[1].path.clone()),
            ]
            .into_iter(),
        );
        assert!(
            partial == list && problem.unwrap().contains(&*folder.to_string_lossy()),
            "a denied entry identifies the folder without hiding its neighbours"
        );

        // A recording that a sync replaced after the ask stays, and is named.
        let shown = RecordingShown::of(&list[0].path);
        let other = folder.join("from another computer.wav");
        fs::write(&other, &wav).unwrap();
        fs::rename(&other, &list[0].path).unwrap();
        let deleted = delete_recording(&shown);
        assert_eq!(deleted.kept, ["2026-11-01 21-00.wav"]);
        assert_eq!(
            deleted.words(),
            "Deleted 2026-11-01 21-00.transcript.md. Splat kept 2026-11-01 21-00.wav: it changed on disk after you chose Delete.",
            "the words name what went, and do not say the kept recording went"
        );
        assert!(list[0].path.exists());
        assert!(!folder.join("2026-11-01 21-00.transcript.md").exists());
        assert!(!folder.join("2026-11-01 21-00.state.txt").exists());
        assert_eq!(
            delete_recording(&RecordingShown::of(&list[0].path)).words(),
            "Deleted 2026-11-01 21-00.wav."
        );
        assert!(!folder.join("2026-11-01 21-00.state.txt").exists());
        assert_eq!(list_recordings(dir.path(), session).len(), 1);
        assert!(list_recordings(dir.path(), Uuid::from_u128(4)).is_empty());

        // With a Trash on the disk, the recording and the files made from it go there, and the
        // result says so. (Above, the test gave no Trash: the delete was for good.)
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        file_batch::trash::set_test_trash(file_batch::trash::TestTrash {
            data: Some(data.clone()),
            top: None,
        });
        let last = &list_recordings(dir.path(), session)[0];
        fs::write(last.path.with_extension("transcript.md"), "x").unwrap();
        let shown = RecordingShown::of(&last.path);
        assert!(shown.bin.is_trash());
        // An audio-only recording that was renamed after the ask: nothing moved, and it is named.
        let other = folder.join("2026-11-02 19-00.wav");
        fs::write(&other, &wav).unwrap();
        let renamed = RecordingShown::of(&other);
        fs::rename(&other, folder.join("Renamed.wav")).unwrap();
        let nothing = delete_recording(&renamed);
        assert_eq!(
            nothing.words(),
            "Nothing was deleted. 2026-11-02 19-00.wav is no longer there."
        );
        assert_eq!(nothing.tone(), crate::design::Tone::Warning);
        fs::remove_file(folder.join("Renamed.wav")).unwrap();
        let deleted = delete_recording(&shown);
        assert_eq!(
            deleted.words(),
            "Moved 2026-11-01 19-00.wav and 2026-11-01 19-00.transcript.md to the Trash."
        );
        assert_eq!(deleted.tone(), crate::design::Tone::Success);
        assert!(list_recordings(dir.path(), session).is_empty());
        let mut trashed: Vec<_> = fs::read_dir(data.join("Trash/files"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        trashed.sort();
        assert_eq!(
            trashed,
            ["2026-11-01 19-00.transcript.md", "2026-11-01 19-00.wav"]
        );
        assert_eq!(
            fs::read(data.join("Trash/files/2026-11-01 19-00.wav")).unwrap(),
            wav
        );
        file_batch::trash::set_test_trash(file_batch::trash::TestTrash::default());
    }
}
