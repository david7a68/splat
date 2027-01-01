//! Session notes and templates, as plain Markdown in the campaign's own folder, so that
//! Obsidian can read and edit them too.
#![deny(clippy::let_underscore_must_use)]
pub use splat_content_ui::file_act::WriteUndo;
use splat_content_ui::file_act::Wrote;
pub use splat_content_ui::note_draft::DraftState;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use splat_content_ui::note_draft::FAILING_WRITES;
use splat_content_ui::note_draft::{
    ActUndo, Failure, FileDraft, NoteFile, Refused, ReloadUndo, not_saved, replace_owned_io,
};
#[path = "sessions/clip.rs"]
mod clip;
pub use clip::*;
#[path = "sessions/folder_read.rs"]
pub mod folder_read;
#[path = "sessions/page.rs"]
pub mod page;
#[path = "sessions/search.rs"]
mod search;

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
use splat::content::{
    links::{self, Inside},
    uses::link_spans,
    written::bullet,
};
pub use splat_content_ui::note_draft::headings::{
    Heading, HeadingKey, Headings, Kind, Section, SharedHeadings, headings,
};
pub use splat_content_ui::note_editor::fresh_line_at;
use splat_content_ui::note_editor::{FreshLine, normalise_line_endings};
use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
pub fn open_folder(campaign: &Campaign) -> Result<PathBuf, String> {
    let document = CampaignDocument::load(campaign)?;
    let mut setting = FolderSetting::read(&document)?;
    Ok(open_folder_typed(&document, &mut setting)?)
}

fn open_folder_typed(
    document: &CampaignDocument,
    setting: &mut FolderSetting,
) -> Result<PathBuf, page::FolderFault> {
    let campaign = &document.campaign;
    let choice = setting.choice(campaign)?;
    let folder = prepared_folder(campaign, &choice)?;
    if matches!(choice, FolderChoice::Default) {
        write_folder(document, DEFAULT_FOLDER).map_err(page::FolderFault::NotSaved)?;
        *setting = FolderSetting::selected(DEFAULT_FOLDER);
    }
    Ok(folder)
}

/// Only an implicit first folder can be created without a choice. A retry
/// leaves the repaired file as it is, including the bytes that Undo checks.
fn prepared_folder(
    campaign: &Campaign,
    choice: &FolderChoice,
) -> Result<PathBuf, page::FolderFault> {
    let path = choice.current(campaign)?;
    if matches!(choice, FolderChoice::Default) {
        create_folder(campaign, &path)?;
    }
    Ok(path)
}

/// The selected external folder itself may be new. There are no claims
/// to check above it. An internal folder always has the campaign as a parent.
fn destination(campaign: &Campaign, folder: &Path) -> Option<CampaignFiles> {
    let new = !folder.starts_with(&campaign.path) && matches!(folder.try_exists(), Ok(false));
    (!new).then(|| campaign.files_in(folder))
}

#[cfg(any(test, feature = "test-support"))]
pub fn save_folder(campaign: &Campaign, name: &str) -> Result<PathBuf, String> {
    save_folder_in(&CampaignDocument::load(campaign)?, name)
}

fn save_folder_in(document: &CampaignDocument, name: &str) -> Result<PathBuf, String> {
    let path = resolve(&document.campaign, name)?;
    create_folder(&document.campaign, &path)?;
    write_folder(document, name)?;
    Ok(path)
}

fn create_folder(campaign: &Campaign, path: &Path) -> Result<(), String> {
    if let Some(files) = destination(campaign, path) {
        files.check_note(&path.join(splat_campaign::timeline::FILE))?;
    }
    fs::create_dir_all(path).map_err(splat_content::file_fault::on_make_folder(path))
}

fn write_folder(document: &CampaignDocument, name: &str) -> Result<(), String> {
    let text = splat::content::formats::patch_model(
        &document.text,
        &[(FOLDER_FIELD, Some(name.trim().into()))],
    )
    .map_err(|why| format!("{}: {why}", document.path))?;
    #[allow(
        clippy::disallowed_methods,
        reason = "set the session folder in the campaign manifest"
    )]
    splat_content_ui::file_act::save_entry(
        &document.campaign.path,
        &document.path,
        document.baseline.as_deref(),
        &text,
    )?;
    Ok(())
}

use splat_campaign::file_batch;
use splat_campaign::note::first_number;
pub use splat_content_ui::session_notes::*;

/// Only the bytes that the DM saw can receive a new identity.
struct CheckedCopy<'a> {
    path: &'a Path,
    before: String,
}

impl<'a> CheckedCopy<'a> {
    fn read(
        path: &'a Path,
        name: &str,
        expected: Uuid,
        seen: Option<file_batch::Print>,
    ) -> Result<Self, String> {
        let before =
            fs::read_to_string(path).map_err(|error| format!("{name}: {}", not_read(&error)))?;
        if SessionNote.note_id(path, &before) != Some(expected) {
            return Err(format!(
                "{name} no longer belongs to that session. Nothing was changed."
            ));
        }
        if Some(file_batch::Print::of(before.as_bytes())) != seen {
            return Err(format!(
                "{name} changed on disk. Check the files and try again."
            ));
        }
        Ok(Self { path, before })
    }

    fn new_identity(self, id: Uuid) -> Result<WriteUndo, String> {
        let after = patch_fields(&self.before, &[("session_id", Some(id.to_string().into()))])?;
        #[allow(clippy::disallowed_methods, reason = "the bytes are checked here")]
        splat_content_ui::file_act::replace_session(self.path, &self.before, &after)
    }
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

pub struct NewNote<'a> {
    pub number: u32,
    pub title: &'a str,
    pub date: &'a str,
    pub campaign: &'a str,
    pub template: &'a str,
}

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

/// Session notes have already been read. Avoid reading large recordings for a folder review.
#[derive(PartialEq)]
enum StorageFile {
    Note(file_batch::Print),
    Other(file_batch::Identity),
    Index(file_batch::Identity),
}

/// Count a link once without reading its contents. Only a move needs to refuse it.
#[derive(Default, PartialEq)]
struct StorageFiles {
    paths: std::collections::BTreeMap<PathBuf, StorageFile>,
    links: Vec<PathBuf>,
    visible: usize,
    missing: bool,
}

#[derive(Clone, Copy)]
struct StorageCount {
    files: usize,
    links: usize,
}

impl StorageFiles {
    // Move and recheck every file, but ask only about the ones the DM can see.
    fn shown(&self) -> impl Iterator<Item = (&PathBuf, &StorageFile)> {
        self.paths
            .iter()
            .filter(|(_, file)| !matches!(file, StorageFile::Index(_)))
    }

    fn same_question(&self, other: &Self) -> bool {
        self.links == other.links && self.shown().eq(other.shown())
    }

    fn count(&self) -> StorageCount {
        StorageCount {
            files: self.visible,
            links: self.links.len(),
        }
    }

    fn link_warning(&self) -> Option<String> {
        let name = self.links.first()?.display();
        if self.links.len() > 1 {
            let links = crate::design::grouped_number(self.links.len());
            return Some(format!(
                "Move {links} symbolic links by hand first. Start with {name}."
            ));
        }
        Some(format!(
            "{name} is a link to another file or folder. Move it by hand first."
        ))
    }
}

fn storage_files(folder: &Path, campaign: Option<&Campaign>) -> Result<StorageFiles, String> {
    fn files(
        folder: &Path,
        root: &Path,
        folders: &mut CampaignFolders,
        all: bool,
        out: &mut StorageFiles,
    ) -> Result<(), String> {
        use splat_campaign::timeline::FILE as TIMELINE;
        use splat_content::file_fault::on_read;
        let relative = root.strip_prefix(folder).unwrap_or(root);
        let shown = if root == folder { root } else { relative };
        let entries = fs::read_dir(root).map_err(on_read(shown))?;
        if !folders.owns_folder(root) {
            return Ok(());
        }
        for item in entries {
            let item = item.map_err(on_read(shown))?;
            let name = item.file_name();
            let own = all
                || root == folder
                    && matches!(
                        name.to_str(),
                        Some(TEMPLATES | RECORDINGS | TIMELINE | NOTE_PATHS)
                    );
            if !own && !note_entry(&name) {
                continue;
            }
            let path = item.path();
            let relative = path.strip_prefix(folder).unwrap_or(&path);
            let kind = item.file_type().map_err(on_read(relative))?;
            let note = splat::content::is_note_file(&path);
            if kind.is_symlink() {
                // Check only the target type. A folder or an unavailable target may hold notes.
                if own || note || !path.is_file() {
                    out.links.push(relative.to_owned());
                }
            } else if kind.is_dir() {
                files(folder, &path, folders, own, out)?;
            } else if own {
                let id = file_batch::Identity::of(&path).map_err(on_read(relative))?;
                let file = if relative == Path::new(NOTE_PATHS) {
                    StorageFile::Index(id)
                } else {
                    StorageFile::Other(id)
                };
                out.paths.insert(path, file);
            } else if kind.is_file() && note {
                let text = fs::read_to_string(&path).map_err(on_read(relative))?;
                let ours = |line: &str| {
                    line.starts_with("session_id:") || line.starts_with("timeline_version:")
                };
                if parse_note(&path, &text).is_some() || text.lines().any(ours) {
                    let print = file_batch::Print::of(text.as_bytes());
                    out.paths.insert(path, StorageFile::Note(print));
                }
            }
        }
        Ok(())
    }
    let mut out = StorageFiles::default();
    let mut folders = CampaignFolders::new(campaign.map(|c| c.files_in(folder)));
    files(folder, folder, &mut folders, false, &mut out)?;
    out.visible = out.shown().count();
    out.links.sort();
    Ok(out)
}

#[cfg(test)]
fn move_storage(campaign: &Campaign, name: &str) -> Result<PathBuf, String> {
    let document = CampaignDocument::load(campaign)?;
    let old = folder_of(&document)?;
    let files = storage_files(&old, Some(campaign)).map_err(|why| format!("Not moved. {why}"))?;
    move_reviewed(&document, &old, name, &files).map(|(folder, _)| folder)
}

fn move_reviewed(
    document: &CampaignDocument,
    old: &Path,
    name: &str,
    files: &StorageFiles,
) -> Result<(PathBuf, usize), String> {
    let campaign = &document.campaign;
    let new = resolve(campaign, name)?;
    if let Some(why) = files.link_warning() {
        return Err(format!("Not moved. {why}"));
    }
    let mut pairs = Vec::new();
    for source in files.paths.keys() {
        let relative = source
            .strip_prefix(old)
            .map_err(|_| "The session folder changed. Review its files again.")?;
        let target = new.join(relative);
        if target.exists() {
            let target = target.display();
            return Err(format!(
                "Not moved. {target} already exists. Choose another folder."
            ));
        }
        pairs.push((source, target));
    }
    campaign
        .files_in(old)
        .check_files(pairs.iter().map(|(path, _)| path.as_path()))?;
    if let Some(files) = destination(campaign, &new) {
        files.check_files(pairs.iter().map(|(_, path)| path.as_path()))?;
    }
    let mut moved = 0;
    let result = pairs.iter().try_for_each(|(source, target)| {
        transfer_file(source, target)?;
        moved += 1;
        Ok(())
    });
    let result = result.and_then(|()| save_folder_in(document, name));
    result
        .map(|folder| (folder, files.visible))
        .map_err(|mut why| {
            for (source, target) in pairs[..moved].iter().rev() {
                if let Err(stuck) = transfer_file(target, source) {
                    let old = old.display();
                    why.push_str(&format!(" {stuck} Move it back to {old} by hand."));
                }
            }
            why
        })
}

fn transfer_file(source: &Path, target: &Path) -> Result<(), String> {
    use crate::world::file_fault::FileFault;
    let not_moved = |error: std::io::Error| {
        let fault = FileFault::write("", &error);
        let (cause, recovery) = (fault.cause(), fault.recovery());
        format!("{} was not moved. {cause}. {recovery}", source.display())
    };
    fs::create_dir_all(target.parent().unwrap_or(target)).map_err(not_moved)?;
    match file_batch::move_new(source, target) {
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {}
        moved => return moved.map_err(not_moved),
    }
    let bytes = fs::read(source).map_err(not_moved)?;
    file_batch::create(target, &bytes).map_err(not_moved)?;
    file_batch::remove_read(source, &bytes).map_err(|refusal| {
        let target = target.display();
        format!(
            "{} A copy is in {target}. Both files were kept.",
            refusal.words(source)
        )
    })?;
    Ok(())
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

#[cfg(any(test, feature = "test-support"))]
pub fn create_note(folder: &Path, new: &NewNote<'_>) -> Result<Note, String> {
    create_note_in(folder, new, None)
}

fn create_note_in(
    folder: &Path,
    new: &NewNote<'_>,
    campaign: Option<&Campaign>,
) -> Result<Note, String> {
    require_folder(folder)?;
    let id = crate::hermetic::new_uuid();
    let path = note_path(folder, new.number, new.title);
    if let Some(campaign) = campaign {
        campaign.files_in(folder).check_note(&path)?;
    }
    let mut front = serde_yaml_ng::Mapping::new();
    front.insert("session_id".into(), id.to_string().into());
    front.insert("session_number".into(), u64::from(new.number).into());
    if !new.title.trim().is_empty() {
        front.insert("session_title".into(), new.title.trim().to_owned().into());
    }
    front.insert("session_date".into(), new.date.to_owned().into());
    let text = splat_content_ui::note_template::note_from(&fill_template(new), &front, "")?;
    write_new_io(&path, &text).map_err(not_created)?;
    if let Some(campaign) = campaign {
        campaign.files_in(folder).note_written(&path);
    }
    parse_note(&path, &text).ok_or_else(|| "The new note could not be read back.".to_owned())
}

fn write_new_io(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Invalid location."))?;
    file_batch::create(path, text.as_bytes())?;
    drop(sync_folder_io(parent));
    Ok(())
}

/// The words of the file with other details, while it still has those of `note`.
fn with_details(
    text: &str,
    note: &Note,
    title: &str,
    date: &str,
    number: u32,
    campaign: Names<'_>,
) -> Result<String, String> {
    let facts = |note: &Note| (note.id, note.number, note.title.clone(), note.date.clone());
    if parse_note(&note.path, text).as_ref().map(facts) != Some(facts(note)) {
        return Err(NOTE_CHANGED.to_owned());
    }
    let (title, date) = (title.trim(), date.trim());
    let fields = [
        ("session_title", (!title.is_empty()).then(|| title.into())),
        ("session_date", Some(date.into())),
        ("session_number", Some(u64::from(number).into())),
    ];
    let mut patched = patch_fields(text, &fields)?;
    if let Some((front, body)) = split_note(&patched)
        && let Some(header) = template_header(body, note, campaign)
        // Only replace the exact heading Splat wrote, even if another spelling reads the same.
        && body[header.heading.clone()] == session_heading(note.number, &note.title)
    {
        let offset = front.len();
        if let Some(at) = header.date {
            patched.replace_range(offset + at..offset + at + note.date.len(), date);
        }
        let (start, end) = (header.heading.start, header.heading.end);
        let heading = session_heading(number, title);
        patched.replace_range(offset + start..offset + end, &heading);
    }
    Ok(patched)
}

#[allow(
    clippy::disallowed_methods,
    reason = "save a session note against its baseline"
)]
fn write_note_over(path: &Path, expected: &str, text: &str) -> Result<(), String> {
    let wrote = splat_content_ui::file_act::write_guarded(None, path, Some(expected), text);
    let words = |words: Option<String>| words.unwrap_or_else(|| NOTE_CHANGED.to_owned());
    wrote
        .map(drop)
        .map_err(|refusal| words(refusal.save_words()))
}

const NOTE_CHANGED: &str = "The note changed on disk. Nothing was written.";

use splat_campaign::file_batch::sync_folder as sync_folder_io;

fn not_created(error: std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::write("", &error);
    format!("Not created. {}. {}", fault.cause(), fault.recovery())
}

fn not_read(error: &std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::read("", error);
    file_batch::not_saved_because(&fault)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub name: String,
    pub path: Option<PathBuf>,
    pub body: Result<TemplateText, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemplateText {
    pub source: String,
    pub preview: String,
    /// Whether the words say that it is for World notes. `None`: they do not say.
    of_world: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TemplateUse {
    Session,
    World,
    Both,
    /// An unmarked file may take its name from one of the campaign’s World types.
    NeedsTypes,
}

impl TemplateUse {
    pub fn for_session(self) -> Result<(), &'static str> {
        match self {
            Self::Session | Self::Both => Ok(()),
            Self::World => Err("This template is now for World notes. Choose another template."),
            Self::NeedsTypes => {
                Err("Splat needs the World types to check this template. You can choose another.")
            }
        }
    }
}

impl Template {
    pub fn purpose(&self, index: Option<&crate::lookup::ContentIndex>) -> TemplateUse {
        let named = self.path.is_some() && world_template(index, &self.name);
        let says = self.body.as_ref().ok().and_then(|text| text.of_world);
        match (says, named) {
            (Some(true), _) | (None, true) => TemplateUse::World,
            (Some(false), true) => TemplateUse::Both,
            (None, false) if self.path.is_some() && self.body.is_ok() && index.is_none() => {
                TemplateUse::NeedsTypes
            }
            _ => TemplateUse::Session,
        }
    }
}

impl TemplateText {
    fn new(source: String) -> Self {
        use crate::world::properties::Properties;
        let body = body_of(&source);
        let found = headings(body);
        let start = after_title(&found, |text| text.contains("{{title}}"));
        let sections = found.iter().filter(|heading| heading.lines.start >= start);
        let names: Vec<_> = sections.map(|heading| heading.words.as_str()).collect();
        let preview = names.join(" · ");
        let front = split_note(&source).map(|(front, _)| front);
        let typed = matches!(Properties::read(front), Properties::Read(own) if own.contains_key("splat_type"));
        let of_world = match typed {
            true => Some(true),
            false => source.contains("{{number}}").then_some(false),
        };
        Self {
            source,
            preview,
            of_world,
        }
    }
}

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

pub fn world_template(index: Option<&crate::lookup::ContentIndex>, name: &str) -> bool {
    index.is_some_and(|index| crate::world::is_own_template(index, name))
        || crate::world::BUILTINS
            .iter()
            .any(|kind| kind.label.eq_ignore_ascii_case(name.trim()))
}

pub fn list_templates(folder: &Path, campaign: Option<&Campaign>) -> Result<Vec<Template>, String> {
    let mut own: Vec<Template> = splat_content_ui::note_template::stored(folder, campaign)?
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
    Ok(own)
}

#[cfg(any(test, feature = "test-support"))]
pub fn create_template(folder: &Path, name: &str, body: &str) -> Result<Template, String> {
    create_template_in(folder, name, body, None)
}

fn create_template_in(
    folder: &Path,
    name: &str,
    body: &str,
    campaign: Option<&Campaign>,
) -> Result<Template, String> {
    require_folder(folder)?;
    let name = file_safe(name);
    if name.is_empty() {
        return Err("Enter a name for the template.".into());
    }
    let templates = folder.join(TEMPLATES);
    let path = templates.join(format!("{name}.md"));
    if let Some(campaign) = campaign {
        campaign.files_in(folder).check_note(&path)?;
    }
    match fs::create_dir(&templates) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(not_created(error)),
    }
    if path.exists() {
        return Err(file_batch::Refusal::Exists.words(&path));
    }
    write_new_io(&path, body).map_err(not_created)?;
    if let Some(campaign) = campaign {
        campaign.files_in(folder).note_written(&path);
    }
    Ok(Template {
        name,
        path: Some(path),
        body: Ok(TemplateText::new(body.to_owned())),
    })
}

fn restore_template(act: &file_batch::DeletedNote) -> Result<(), String> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(not_created(std::io::Error::from_raw_os_error(code)));
    }
    if let Some(folder) = act.path().parent() {
        fs::metadata(folder).map_err(not_created)?;
    }
    act.undo()
}

pub fn file_stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

pub fn path_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub const WHAT_HAPPENED: &str = "What happened";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotShown {
    pub in_code: bool,
}

/// Checks that the note shows the words at `range`, in the section that `place` finds.
pub fn inserted_in(
    body: &str,
    place: impl Fn(&Headings<'_>) -> Option<Section>,
    range: Range<usize>,
) -> Result<(), NotShown> {
    let found = headings(body);
    let in_code = found
        .code()
        .iter()
        .any(|code| code.start < range.start && code.contains(&range.start));
    let inside = place(&found)
        .is_some_and(|found| found.words.start <= range.start && range.end <= found.words.end);
    let in_comment = crate::note_editor::comments::Commented::of(body).holds(range.start);
    if in_code || in_comment || !inside {
        return Err(NotShown { in_code });
    }
    Ok(())
}

pub fn section(body: &str, name: &str) -> Option<Section> {
    headings(body).section(name)
}

pub fn notes_part_start(body: &str) -> usize {
    section(body, WHAT_HAPPENED).map_or(0, |section| section.heading.start)
}

pub fn bare(line: &str) -> &str {
    let line = line.trim();
    task_parts(line).map_or_else(|| bullet(line).unwrap_or(line).trim(), |(_, words)| words)
}

/// Puts `block` at the end of the section that `place` finds, else under a new `heading`.
pub fn add_below(
    body: &mut String,
    place: impl Fn(&Headings<'_>) -> Option<Section>,
    heading: &str,
    block: &str,
) -> Range<usize> {
    if let Some(section) = place(&headings(body)) {
        return put_below(body, section.words, block);
    }
    let gap = match body.as_str() {
        "" => "",
        body if body.ends_with("\n\n") => "",
        body if body.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    body.push_str(&format!("{gap}## {heading}\n\n{block}\n"));
    let end = body.len() - 1;
    end - block.len()..end
}

fn put_below(body: &mut String, within: Range<usize>, block: &str) -> Range<usize> {
    let last = headings(body)
        .blocks(within.clone())
        .filter(|block| !matches!(block.kind, Kind::Words(line) if line.trim().is_empty()))
        .last()
        .map(|block| block.lines.end);
    let list = block
        .lines()
        .next()
        .is_some_and(|line| bare(line) != line.trim());
    let first = body[within.clone()].find('\n');
    let (at, blank) = match (last, first) {
        (Some(end), _) => (end, !list),
        (None, Some(first)) => (within.start + first + 1, false),
        (None, None) => (within.end, within.end > 0),
    };
    let ends = body[..at].is_empty() || body[..at].ends_with('\n');
    let before = "\n".repeat(usize::from(!ends) + usize::from(blank));
    let closed = last.is_some() || at < within.end || at == body.len();
    let after = if closed { "\n" } else { "\n\n" };
    body.insert_str(at, &format!("{before}{block}{after}"));
    let start = at + before.len();
    start..start + block.len()
}

pub fn insert_in_note(body: &mut String, words: &str) -> usize {
    let within = section(body, WHAT_HAPPENED).map_or(0..body.len(), |section| section.words);
    put_below(body, within, words.trim()).end
}

fn fresh_line_in_note(body: &str) -> FreshLine {
    let end = section(body, WHAT_HAPPENED).map_or(body.len(), |section| section.words.end);
    fresh_line_at(body, end)
}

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
    let plan = plan_section(found).map(|section| section.heading.start);
    empty_sections(found)
        .into_iter()
        .filter(|range| range.start >= start)
        .min_by_key(|range| Some(range.start) != plan)
}

fn new_note_line(found: &Headings<'_>, note: &Note, campaign: Names<'_>) -> FreshLine {
    let body = found.body();
    let start = template_header(body, note, campaign).map_or_else(
        || after_title(found, |text| links::same_name(text, note.title.trim())),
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

pub fn nested_in_note(text: &str) -> String {
    let mut nested = text.to_owned();
    for heading in headings(text).iter().rev() {
        if text[heading.lines.clone()].starts_with('#') {
            nested.insert(heading.lines.start, '#');
        }
    }
    nested
}

/// The names that a campaign has and had. The line of the date in a session note has one of them.
#[derive(Clone, Copy)]
pub struct Names<'a>(&'a str, &'a [String]);

impl<'a> Names<'a> {
    pub fn of(campaign: Option<&'a Campaign>) -> Self {
        campaign.map_or(Self("", &[]), |now| Self(&now.name, &now.old_names))
    }

    fn has(self, name: &str) -> bool {
        !name.is_empty() && (self.0 == name || self.1.iter().any(|old| old == name))
    }
}

impl<'a> From<&'a str> for Names<'a> {
    fn from(name: &'a str) -> Self {
        Self(name, &[])
    }
}

struct TemplateHeader {
    heading: Range<usize>,
    date: Option<usize>,
    content: usize,
}

fn template_header(body: &str, note: &Note, campaign: Names<'_>) -> Option<TemplateHeader> {
    let after_blank = |at: usize| match body[at..].trim_start() {
        "" => body.len(),
        rest => body[..body.len() - rest.len()]
            .rfind('\n')
            .map_or(at, |end| at.max(end + 1)),
    };
    let line = |at: usize| body[at..].split_inclusive('\n').next().unwrap_or_default();
    let start = after_blank(0);
    let heading = line(start).trim_end();
    if !note.is_title_line(heading) {
        return None;
    }
    let at = after_blank(start + line(start).len());
    let words = line(at).trim_end_matches(['\r', '\n']);
    let dated = words.strip_prefix(&note.date).is_some_and(|rest| {
        rest.is_empty() || (rest.strip_prefix(", ")).is_some_and(|name| campaign.has(name))
    });
    let date = (dated && !note.date.is_empty()).then_some(at);
    Some(TemplateHeader {
        heading: start..start + heading.len(),
        date,
        content: date.map_or(at, |at| after_blank(at + line(at).len())),
    })
}

pub fn without_own_heading<'a>(body: &'a str, note: &Note, campaign: Names<'_>) -> &'a str {
    template_header(body, note, campaign).map_or(body, |header| &body[header.content..])
}

/// Where the editor starts below the title and the date, with one empty line between. The DM can
/// write on the empty lines after it. A paragraph that goes on after the date stays in the editor.
fn editor_body_start(body: &str, note: &Note, campaign: Names<'_>) -> usize {
    let Some(header) = template_header(body, note, campaign) else {
        return 0;
    };
    let after = |at: usize| body[at..].find('\n').map_or(body.len(), |end| at + end + 1);
    let last = after(header.date.unwrap_or(header.heading.start));
    let next = after(last);
    let blank = body[last..next].ends_with('\n') && body[last..next].trim().is_empty();
    match header.date {
        _ if blank => next,
        Some(date) => date,
        None => last,
    }
}

pub fn empty_sections(found: &Headings<'_>) -> Vec<Range<usize>> {
    let text = found.body();
    let list = found.as_slice();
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

pub fn without_empty_sections(text: &str) -> String {
    read_sections(text, |_, _| {})
}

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

pub fn section_text(body: &str, heading: &str) -> Option<String> {
    headings(body).section_text(heading)
}

pub const PLAN: &str = "Plan for tonight";

/// The plan of a note: `Plan for tonight`, else the first section with one of the DM's own names
/// for it. A title is no plan, and nor is a heading inside another section that Splat knows.
/// It ends where another section that Splat knows starts, at any level.
/// All that reads or writes the plan takes its place from here.
pub fn plan_section(found: &Headings<'_>) -> Option<Section> {
    const OWN: [&str; 10] = [
        "Plan",
        "The plan",
        "Tonight",
        "Tonight’s plan",
        "Plan for the session",
        "Session plan",
        "Prep",
        "Session prep",
        "Preparation",
        "Scenes",
    ];
    const OTHERS: [&str; 7] = [
        "Recap",
        RECAP,
        SECRETS,
        WHAT_HAPPENED,
        THREAD_HEADINGS[0],
        THREAD_HEADINGS[1],
        REWARDS,
    ];
    let is_in = |names: &[&str], heading: &Heading| {
        let name = heading.words.replace('\'', "’");
        names.iter().any(|one| one.eq_ignore_ascii_case(&name))
    };
    let own = || {
        let mut other_end = 0;
        found.iter().enumerate().find_map(|(at, heading)| {
            if heading.lines.start < other_end {
                return None;
            }
            if is_in(&OTHERS, heading) {
                other_end = found.section_end(at);
            }
            (heading.level > 1 && is_in(&OWN, heading)).then(|| found.section_of(at))
        })
    };
    let mut plan = found.section(PLAN).or_else(own)?;
    let ends =
        |heading: &&Heading| plan.words.contains(&heading.lines.start) && is_in(&OTHERS, heading);
    if let Some(other) = found.iter().find(ends) {
        plan.words.end = other.lines.start;
    }
    Some(plan)
}

/// What an act says after it adds to the plan of `body`: `said`, and the section that it makes.
pub fn said_of_plan(body: &str, said: String) -> String {
    match plan_section(&headings(body)) {
        Some(_) => said,
        None => format!("{said} Splat added the section “{PLAN}”."),
    }
}

pub const RECAP: &str = "Recap of last time";
pub const SECRETS: &str = "Secrets and clues";

pub fn shareable_words(body: &str) -> std::borrow::Cow<'_, str> {
    let found = headings(body);
    let mut kept = String::new();
    let mut at = 0;
    for section in found.sections(SECRETS) {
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

pub fn insert_in_plan(body: &mut String, words: &str) -> Result<Range<usize>, NotShown> {
    let mut out = body.clone();
    let at = add_below(&mut out, plan_section, PLAN, words.trim());
    inserted_in(&out, plan_section, at.clone())?;
    *body = out;
    Ok(at)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskLine {
    pub at: usize,
    pub line: String,
    pub done: bool,
    pub words: String,
}

fn task_range(start: usize, line: &str, words: &str) -> Range<usize> {
    let at = start + line.trim_end().len() - words.len();
    at..at + task_text(words).len()
}

fn task_text(words: &str) -> &str {
    let end = splat_content_ui::note_draft::headings::block_id_start(words).unwrap_or(words.len());
    words[..end].trim_end()
}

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

fn block_id(line: &str) -> Option<&str> {
    use splat_content_ui::note_draft::headings::block_id_start;

    block_id_start(line).map(|i| &line[i..])
}

fn block_counts(body: &str) -> std::collections::HashMap<&str, usize> {
    let mut counts = std::collections::HashMap::new();
    for id in body.lines().map(str::trim_end).filter_map(block_id) {
        *counts.entry(id).or_insert(0) += 1;
    }
    counts
}

fn story_owners(body: &str) -> std::collections::HashMap<String, Option<usize>> {
    let counts = block_counts(body);
    let mut owners = std::collections::HashMap::new();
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
            format!("0 {}", item.trim_end())
        };
        owners
            .entry(owner)
            .and_modify(|at| *at = None)
            .or_insert(Some(offset));
    }
    owners
}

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

fn task_parts(line: &str) -> Option<(bool, &str)> {
    checkbox(bullet(line)?)
}

fn checkbox(rest: &str) -> Option<(bool, &str)> {
    let (done, words) = if let Some(words) = rest.strip_prefix("[ ]") {
        (false, words)
    } else {
        (true, rest.strip_prefix("[x]").or(rest.strip_prefix("[X]"))?)
    };
    let words = words.strip_prefix(' ')?.trim();
    (!words.is_empty()).then_some((done, words))
}

pub fn plan_lines(body: &str) -> Vec<Option<TaskLine>> {
    plan_entries_in(&headings(body))
        .into_iter()
        .map(|entry| entry.line)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLink {
    pub name: String,
    /// The link within its line. The parent and headings matter without a block ID or road mark.
    key: String,
    copies: usize,
    single: bool,
    mark: Option<crate::timeline::checks::RoadMark>,
    pub line: Range<usize>,
    pub words: String,
    pub link: Range<usize>,
}

impl PlanLink {
    fn holds(&self, copies: Option<usize>, single: bool) -> bool {
        self.single && single || copies.is_some_and(|copies| self.copies >= copies)
    }

    pub fn stands_in(&self, body: &str) -> bool {
        body.get(self.line.clone())
            .is_some_and(|line| line.trim_end_matches(['\n', '\r']) == self.words)
            && body
                .get(self.link.clone())
                .is_some_and(|link| link.starts_with("[["))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanEntry {
    pub at: usize,
    /// The task of the line, when it is one.
    pub line: Option<TaskLine>,
    pub links: Vec<PlanLink>,
}

impl PlanEntry {
    pub fn form(&self) -> splat_session_records::encounters::PlanForm {
        use splat_session_records::encounters::PlanForm;
        let links = self.links.iter().map(|link| link.name.clone()).collect();
        match &self.line {
            None => PlanForm::Links(links),
            Some(task) => {
                let leads = task.words.trim_start().starts_with("[[");
                let lead = each_linked_name(&task.words).into_iter().next();
                let lead = lead.filter(|_| leads);
                PlanForm::Task { lead, links }
            }
        }
    }
}

fn plan_items(body: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    use pulldown_cmark::{Event, Options, Tag};
    let options = Options::ENABLE_TABLES | Options::ENABLE_WIKILINKS;
    splat_content::markdown_events::offset_events(body, options)
        .filter_map(|(event, span)| matches!(event, Event::Start(Tag::Item)).then_some(span))
}

/// Read the plan in file order. A road mark or a unique block ID survives an edit to the
/// directions. Otherwise use the scene, item and directions. Compare list items
/// by the same words as Carry over, regardless of bullets, ticks or outer spaces.
fn plan_keys(headings: &Headings<'_>, start: usize, entries: &mut [PlanEntry]) {
    use sha2::{Digest, Sha256};
    let mut lines = entries
        .iter_mut()
        .filter(|entry| !entry.links.is_empty())
        .peekable();
    if lines.peek().is_none() {
        return;
    }
    let body = headings.body();
    let counts = block_counts(body);
    let mut sections = headings
        .iter()
        .skip_while(|h| h.lines.start < start)
        .peekable();
    let mut levels = Vec::<(u8, Sha256)>::new();
    let mut items = plan_items(body)
        .filter(|item| item.start >= start)
        .peekable();
    let mut parents = Vec::<(Range<usize>, Sha256)>::new();
    let extend = |scope: Sha256, line: &str| scope.chain_update(bare(line)).chain_update([0]);
    let section = |levels: &[(u8, Sha256)]| {
        levels
            .last()
            .map(|(_, key)| key.clone())
            .unwrap_or_default()
    };
    while let Some(entry) = lines.next() {
        let first = &entry.links[0];
        let line = &first.words;
        let at = first.link.start;
        while let Some(heading) = sections.next_if(|h| h.lines.start <= at) {
            while levels
                .last()
                .is_some_and(|(level, _)| *level >= heading.level)
            {
                levels.pop();
            }
            let key = section(&levels)
                .chain_update(heading.words.trim_end())
                .chain_update([0]);
            levels.push((heading.level, key));
        }
        while parents.last().is_some_and(|(span, _)| !span.contains(&at)) {
            parents.pop();
        }
        while let Some(span) = items.next_if(|span| span.start <= at) {
            if !span.contains(&at) {
                continue;
            }
            let above = parents
                .last()
                .map_or_else(|| section(&levels), |(_, key)| key.clone());
            let text = body[span.clone()].lines().next().unwrap_or_default();
            parents.push((span, extend(above, text)));
        }
        let key = if let Some(mark) = &first.mark {
            Sha256::new().chain_update(mark.comment())
        } else if let Some(id) = block_id(line.trim_end()).filter(|id| counts[id] == 1) {
            Sha256::new().chain_update(id)
        } else if let Some((item, key)) = parents.last() {
            // Stop at the next linked line. Each direction is read once, including in nested lists.
            let end = lines
                .peek()
                .map_or(item.end, |next| next.links[0].line.start.min(item.end));
            let mut key = extend(key.clone(), line);
            for part in body[first.line.start..end].trim_end().lines().skip(1) {
                key = extend(key, part);
            }
            key
        } else {
            extend(section(&levels), line)
        };
        let owner = format!("{:x}", key.finalize());
        for (nth, link) in entry.links.iter_mut().enumerate() {
            link.key = format!("{owner}-{nth}");
        }
    }
}

pub fn plan_entries_in(headings: &Headings<'_>) -> Vec<PlanEntry> {
    let body = headings.body();
    let Some(plan) = plan_section(headings) else {
        return Vec::new();
    };
    let start = plan.words.start;
    let comments = crate::note_editor::comments::Commented::of(body);
    let mut entries: Vec<_> = headings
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
            if line.trim().is_empty() {
                return None;
            }
            let end = body[start..].find('\n');
            let span = start..end.map_or(body.len(), |at| start + at + 1);
            let links = each_link(line);
            let mark = links
                .first()
                .and_then(|_| crate::timeline::checks::marked(line).1);
            let links = links
                .into_iter()
                .map(|(name, link)| PlanLink {
                    name,
                    key: String::new(),
                    copies: 1,
                    single: false,
                    mark: mark.clone(),
                    line: span.clone(),
                    words: line.to_owned(),
                    link: span.start + link.start..span.start + link.end,
                })
                .collect();
            let line = task_parts(line.trim_end()).map(|(done, words)| {
                let (words, _) = crate::timeline::checks::marked(words);
                TaskLine {
                    at: block.number,
                    line: line.to_owned(),
                    done,
                    words: words.trim_end().to_owned(),
                }
            });
            Some(PlanEntry {
                at: block.number,
                line,
                links,
            })
        })
        .collect();
    plan_keys(headings, start, &mut entries);
    // Appending another identical line keeps every earlier choice in place. A smaller
    // set leaves the old choices unassigned because we cannot tell which one went.
    let mut copies = std::collections::HashMap::<String, Vec<&mut PlanLink>>::new();
    for link in entries.iter_mut().flat_map(|entry| &mut entry.links) {
        copies.entry(link.key.clone()).or_default().push(link);
    }
    for (key, links) in copies.into_iter().filter(|(_, links)| links.len() > 1) {
        let total = links.len();
        for (n, link) in links.into_iter().enumerate() {
            link.copies = total;
            if n > 0 {
                link.key = format!("{key}-{n}");
            }
        }
    }
    entries
}

pub fn add_scene(body: &mut String, words: &str) -> Result<Range<usize>, NotShown> {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    insert_in_plan(body, &format!("- [ ] {words}"))
}

/// Where the links to an old name go.
#[derive(Clone, Copy)]
pub enum NewName<'a> {
    Name(&'a str),
    /// The path of the file. A later name leaves the link as it is.
    File(&'a str),
}

pub fn rename_links(body: &mut String, old: &str, new: NewName<'_>) -> bool {
    let named = |new: &str| {
        let named = |name: &str| links::same_name(name.trim(), old).then(|| new.to_owned());
        crate::world::rename_links_with(body, named)
    };
    let (renamed, count) = match new {
        NewName::Name(new) => named(new),
        NewName::File(path) => crate::world::relink(body, old, path),
    };
    *body = renamed;
    count > 0
}

pub fn rename_links_in_file(path: &Path, old: &str, new: NewName<'_>) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
    let (front, body) = split_note(&text).unwrap_or(("", &text));
    let mut renamed = body.to_owned();
    if !rename_links(&mut renamed, old, new) {
        return Ok(false);
    }
    write_note_over(path, &text, &format!("{front}{renamed}"))?;
    Ok(true)
}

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

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionNote;

impl NoteFile for SessionNote {
    const CAN_RECREATE: bool = true;

    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        split_note(text)
    }

    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid> {
        parse_note(path, text).map(|note| note.id)
    }
}

#[derive(Clone)]
pub struct Draft {
    core: FileDraft<SessionNote>,
    pub search_folder: PathBuf,
    pub restored: Option<Uuid>,
    pub dropped: Option<ReloadUndo>,
    /// For the banner only. Recreating the file always checks it again.
    pub recreate_wait: Option<String>,
    rewards: Option<(RewardsRecord, String)>,
}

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

impl Draft {
    pub fn open(path: &Path, note: Uuid) -> Result<Self, String> {
        Self::open_for(path, Some(note)).map_err(|error| error.words())
    }

    pub fn without_id(path: &Path) -> Result<Self, String> {
        Self::open_for(path, None).map_err(|error| error.words())
    }

    fn in_campaign(mut self, campaign: Option<CampaignFiles>, folder: Option<&Path>) -> Self {
        self.core.campaign = campaign;
        if let Some(folder) = folder {
            self.search_folder = folder.to_owned();
        }
        self.check_recreation();
        self
    }

    fn open_for(path: &Path, note: Option<Uuid>) -> Result<Self, Refused> {
        Ok(Self::from_core(FileDraft::open(path, SessionNote, note)?))
    }

    /// The draft of a closed note opens again with its Undo, while the file has its words.
    fn follow_undo(&mut self, note: &Note) -> bool {
        if !note.also.is_empty()
            || self.unsaved()
            || (self.rewards_now().is_none() && self.dropped.is_none())
            || self.file_text().is_none_or(|text| {
                std::fs::read_to_string(&note.path).ok().as_deref() != Some(text)
            })
        {
            return false;
        }
        if self.path != note.path {
            self.path.clone_from(&note.path);
        }
        true
    }

    fn from_core(core: FileDraft<SessionNote>) -> Self {
        Self {
            search_folder: core.path.parent().unwrap_or(&core.path).to_owned(),
            core,
            restored: None,
            dropped: None,
            recreate_wait: None,
            rewards: None,
        }
    }

    pub fn edited(&mut self) {
        self.dropped = None;
        self.core.edited();
    }

    pub fn save(&mut self) -> Option<Wrote> {
        let saved = self.core.save();
        self.look_for_move();
        self.check_recreation();
        saved
    }

    pub fn follow_disk(&mut self) {
        self.core.follow_disk();
        self.check_recreation();
    }

    // Check the destination with the file, never on each draw. A failed write
    // (for example a full disk) stays visible even if the folder changes hands.
    fn check_recreation(&mut self) {
        self.recreate_wait = if !self.state.is_missing() {
            None
        } else if let Err(why) = self.check_owner() {
            Some(why)
        } else if self.path.parent().is_none_or(|parent| !parent.is_dir()) {
            Some("Restore the folder before saving a new file.".into())
        } else if !matches!(self.path.try_exists(), Ok(false)) {
            Some("Check the file at the original path before saving a new file.".into())
        } else {
            None
        };
    }

    /// A changed destination needs its own choice, even when the words still match.
    fn look_for_move(&mut self) -> bool {
        let Some(note) = self.core.owner() else {
            return false;
        };
        let DraftState::Missing { moved_to, .. } = &mut self.core.state else {
            return false;
        };
        let mut found = notes_in(&self.search_folder, self.core.campaign.clone());
        found.retain(|found| found.id == note);
        let path = match found.as_slice() {
            [found] if found.also.is_empty() && found.path != self.core.path => Some(&found.path),
            _ => None,
        };
        if moved_to.as_ref() == path {
            return false;
        }
        *moved_to = path.cloned();
        self.core.revision = splat_content_ui::note_draft::next_revision();
        true
    }

    pub fn save_again(&mut self) {
        if !self.state.is_missing() {
            return;
        }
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
                    self.refuse_save_again(Failure::Write(
                        "Not saved. Its properties cannot be read.".into(),
                    ));
                    return;
                }
            }
        }
        if self.path.parent().is_none_or(|parent| !parent.is_dir()) {
            self.refuse_save_again(Failure::FolderGone(
                "Session folder is gone. Restore it before saving.".into(),
            ));
            return;
        }
        match self.core.recreate(restored, &prefix) {
            Ok(()) => {
                self.recreate_wait = None;
                self.dropped = None;
                if restored.is_some() {
                    self.restored = restored;
                }
            }
            Err(failure) => self.refuse_save_again(failure),
        }
    }

    fn refuse_save_again(&mut self, error: Failure) {
        if let DraftState::Missing { problem, .. } = &mut self.core.state {
            *problem = Some(error);
        }
        self.check_recreation();
    }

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

    pub fn discard(&mut self) -> bool {
        if self.look_for_move() {
            return false;
        }
        let Some(undo) = self.core.discard_missing() else {
            return false;
        };
        let note = self.core.owner();
        let followed = self.take_moved_to().and_then(|path| {
            let moved = Self::open(&path, note?).ok()?;
            Some(moved.in_campaign(self.core.campaign.clone(), Some(&self.search_folder)))
        });
        if let Some(moved) = followed {
            *self = moved;
        }
        if let DraftState::Missing { problem, .. } = &mut self.core.state {
            *problem = None;
        }
        self.dropped = Some(undo);
        self.check_recreation();
        true
    }

    pub fn reload_keeping_undo(&mut self) -> Result<(), String> {
        let undo = self.core.reload_keeping_undo().inspect_err(|_| {
            self.look_for_move();
            self.check_recreation();
        })?;
        self.dropped = Some(undo);
        self.restored = None;
        Ok(())
    }

    /// Missing still describes the file after Discard. The editor then holds
    /// only the last saved text. Undo or a new edit makes it a draft again.
    pub fn pending_words(&self) -> bool {
        self.unsaved() && (!self.state.is_missing() || self.dropped.is_none())
    }

    /// The DM must choose before another note opens in its place.
    pub fn locks(&self) -> bool {
        self.pending_words() && !self.autosaves()
    }

    pub fn undo_dropped(&mut self) {
        if let Some(undo) = self.dropped.take() {
            self.core.undo_reload(undo);
            self.check_recreation();
        }
    }

    pub fn reload(&mut self) -> Result<(), String> {
        self.core.reload()?;
        self.dropped = None;
        self.restored = None;
        Ok(())
    }

    pub fn apply(
        &mut self,
        note: Uuid,
        patch: impl FnOnce(&str) -> Result<String, ActFault>,
    ) -> Result<NoteUndo, ActFault> {
        self.change(note, false, |prefix, body| {
            Ok((prefix.to_owned(), patch(body)?))
        })
    }

    /// `apply` that Ctrl+Z takes back too.
    pub(super) fn insert(
        &mut self,
        note: Uuid,
        patch: impl FnOnce(&str) -> Result<String, ActFault>,
    ) -> Result<NoteUndo, ActFault> {
        self.change(note, true, |prefix, body| {
            Ok((prefix.to_owned(), patch(body)?))
        })
    }

    pub fn apply_with_properties(
        &mut self,
        note: Uuid,
        patch: impl FnOnce(&str) -> Result<String, ActFault>,
    ) -> Result<NoteUndo, ActFault> {
        self.change(note, false, |prefix, body| {
            let text = patch(&SessionNote.join(prefix, body))?;
            let (prefix, body) = split_note(&text).unwrap_or(("", &text));
            Ok((prefix.to_owned(), body.to_owned()))
        })
    }

    /// The details and the heading of `note` change as one act. When the file cannot take it, the
    /// draft keeps the old ones, and the form says why.
    pub fn change_details(
        &mut self,
        note: &Note,
        title: &str,
        date: &str,
        number: u32,
        campaign: Names<'_>,
    ) -> Result<NoteUndo, ActFault> {
        let act = self.apply_with_properties(note.id, |text| {
            with_details(text, note, title, date, number, campaign).map_err(ActFault::Why)
        })?;
        if self.unsaved() {
            let why = self.problem().unwrap_or_default();
            self.reload().map_err(ActFault::Why)?;
            return Err(ActFault::Why(why));
        }
        Ok(act)
    }

    /// The words of an act that cannot be saved wait in the draft, which says so.
    fn change(
        &mut self,
        note: Uuid,
        typed: bool,
        patch: impl FnOnce(&str, &str) -> Result<(String, String), ActFault>,
    ) -> Result<NoteUndo, ActFault> {
        self.check_for_act(note)?;
        let (prefix, after) = patch(self.header(), &self.body)?;
        let act = self.core.act(Some(prefix), &after, typed);
        self.dropped = None;
        self.save();
        Ok(NoteUndo {
            path: self.path.as_path().into(),
            note,
            act,
        })
    }

    fn rewards_now(&self) -> Option<&RewardsRecord> {
        let (record, text) = self.rewards.as_ref()?;
        (self.text() == *text).then_some(record)
    }

    fn save_notice(&self) -> Option<String> {
        self.unsaved().then(|| self.problem().unwrap_or_default())
    }

    pub fn add_rewards(
        &mut self,
        note: Uuid,
        block: impl FnOnce(&str) -> Option<RewardsBlock>,
    ) -> Result<(usize, Option<String>), ActFault> {
        self.check_for_act(note)?;
        let mut record = self
            .rewards_now()
            .cloned()
            .unwrap_or_else(|| RewardsRecord {
                base: self.text(),
                live: Vec::new(),
            });
        let block = block(&self.body).ok_or(ActFault::LineChanged)?;
        record.live.push(block);
        let at = self.write_rewards(record)?;
        Ok((at, self.save_notice()))
    }

    pub fn undo_rewards(&mut self, note: Uuid, id: &str) -> Result<Option<String>, ActFault> {
        if !self.unsaved() {
            self.check_for_act(note)?;
        }
        let mut record = self
            .rewards_now()
            .filter(|record| record.live.iter().any(|block| block.id == id))
            .cloned()
            .ok_or(ActFault::LineChanged)?;
        record.live.retain(|block| block.id != id);
        self.write_rewards(record)?;
        Ok(self.save_notice())
    }

    fn write_rewards(&mut self, record: RewardsRecord) -> Result<usize, ActFault> {
        let (text, at) = rewards_file(&record.base, &record.live)
            .map_err(|why| ActFault::Why(why.to_owned()))?;
        let (prefix, body) = split_note(&text).unwrap_or(("", &text));
        let _undo = self.core.act(Some(prefix.to_owned()), body, false);
        self.dropped = None;
        self.rewards = Some((record, self.text()));
        self.save();
        Ok(at)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActFault {
    Changed,
    Missing,
    OtherNote,
    Unreadable,
    LineChanged,
    Why(String),
    NotShown(NotShown),
}

impl ActFault {
    pub fn words(&self) -> &str {
        match self {
            Self::Changed => "The note changed on disk. Choose in the note first.",
            Self::Missing => "The note is gone from its folder.",
            Self::OtherNote => "The file now holds another note.",
            Self::Unreadable => "The note cannot be read.",
            Self::LineChanged => "That line changed on disk.",
            Self::Why(why) => why,
            Self::NotShown(NotShown { in_code: true, .. }) => {
                "A code block in the note is not closed, so nothing was written."
            }
            Self::NotShown(_) => "The note would not show these lines, so nothing was written.",
        }
    }

    /// As `words`, for a place that does not show the note: a note that waits has its name.
    pub fn words_of(&self, note: Option<&str>) -> String {
        match (self, note) {
            (Self::Changed | Self::Missing, Some(note)) => {
                let named = format!("The note of {note}");
                self.words().replacen("The note", &named, 1)
            }
            _ => self.words().to_owned(),
        }
    }
}

impl From<Refused> for ActFault {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Changed => Self::Changed,
            Refused::Missing(_) => Self::Missing,
            Refused::OtherNote => Self::OtherNote,
            Refused::Unreadable(_) => Self::Unreadable,
            Refused::FolderRead(error) | Refused::NotSaved(error) => Self::Why(error),
        }
    }
}

impl From<NotShown> for ActFault {
    fn from(why: NotShown) -> Self {
        Self::NotShown(why)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteUndo {
    path: Box<Path>,
    note: Uuid,
    act: ActUndo,
}

#[derive(Clone, Debug)]
pub struct RewardsRecord {
    base: String,
    live: Vec<RewardsBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardsBlock {
    pub id: String,
    pub block: String,
}

impl NoteUndo {
    /// A moved note keeps its step. A second file with the same id cannot take it.
    pub fn undo(&self, draft: &mut Draft) -> Result<Self, ActFault> {
        if draft.note_id() != Some(self.note)
            || (*draft.path != *self.path && self.path.try_exists().unwrap_or(true))
        {
            return Err(ActFault::OtherNote);
        }
        let waits = draft.unsaved();
        if !waits {
            draft.core.check_for_act(self.note)?;
        } else {
            draft.check_owner().map_err(ActFault::Why)?;
            if draft.state.is_conflict() || !draft.file_unchanged() {
                return Err(ActFault::Changed);
            }
        }
        let act = draft.core.undo_act(&self.act).map_err(ActFault::Why)?;
        draft.dropped = None;
        if !waits {
            draft.save();
        }
        Ok(Self {
            path: draft.path.as_path().into(),
            note: self.note,
            act,
        })
    }
}

pub const REWARDS: &str = "Loot and rewards";

#[derive(Default)]
struct Block<'a> {
    id: &'a str,
    range: Range<usize>,
    words: Option<usize>,
    xp: Option<&'a str>,
    loot: Vec<&'a str>,
    review: bool,
}

fn reference(words: &str) -> Option<(&str, bool)> {
    let (at, inside) = link_spans(words, "[[Timeline#^").next()?;
    let id = Inside::of(inside).target.trim();
    (at.start == 0).then(|| (id, words[at.end..].trim().is_empty()))
}

fn outline(text: &str) -> Vec<Block<'_>> {
    use pulldown_cmark::{Event, Options, Tag, TagEnd};
    let line_at = |at: usize| text[at..].lines().next().unwrap_or("").trim();
    let mut out = Vec::new();
    let mut items: Vec<Block> = Vec::new();
    let rewards = section(text, REWARDS);
    let options = Options::ENABLE_TABLES | Options::ENABLE_WIKILINKS;
    for (event, range) in splat_content::markdown_events::offset_events(text, options) {
        match event {
            Event::Start(Tag::Item) => items.push(Block {
                range,
                ..Block::default()
            }),
            Event::Start(Tag::Paragraph | Tag::CodeBlock(_)) => {}
            Event::End(TagEnd::Item) => {
                let Some(mut item) = items.pop() else {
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
                let start = item.range.start;
                let section = rewards.as_ref();
                let under_rewards = section.is_some_and(|section| section.words.contains(&start));
                if let Some((id, bare)) = reference(words)
                    && (item.xp.is_some() || !item.loot.is_empty() || (bare && under_rewards))
                {
                    let end = start + text[item.range.clone()].trim_end().len();
                    item.range.end = text[end..].find('\n').map_or(text.len(), |n| end + n + 1);
                    item.review = !under_rewards && item.xp.is_none();
                    item.id = id;
                    out.push(item);
                }
            }
            _ => {
                if let Some(item) = items.last_mut() {
                    item.words.get_or_insert(range.start);
                }
            }
        }
    }
    out.sort_by_key(|block| block.range.start);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedRewards {
    pub review: bool,
    pub xp: Option<String>,
    pub loot: Vec<String>,
}

type ListedLoot = std::collections::BTreeMap<String, std::sync::Arc<RecordedRewards>>;

fn listed_loot(text: &str) -> ListedLoot {
    listed_blocks(outline(text))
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

pub fn rewards_with_xp(text: &str, fight: &dyn Fn(&str) -> bool) -> Option<bool> {
    let blocks = outline(text);
    let mut blocks = blocks.iter().rev();
    let block = blocks.find(|block| !block.review && fight(block.id))?;
    Some(block.xp.is_some())
}

pub fn xp_in_note(text: &str, fight: &dyn Fn(&str) -> bool) -> (u64, usize) {
    outline(text)
        .iter()
        .filter(|block| fight(block.id))
        .filter_map(|block| first_number(block.xp?))
        .fold((0, 0), |(sum, count), xp| {
            (sum.saturating_add(xp), count + 1)
        })
}

pub const REWARDS_IN_CODE: &str =
    "A code block in the note is not closed, so nothing was written. Close it, then add rewards.";
pub const REWARDS_NOT_READ: &str =
    "The note would not show these rewards as a list, so nothing was written.";

fn add_rewards(text: &str, id: &str, block: &str) -> Result<(String, usize), &'static str> {
    let mut after = text.to_owned();
    let place = |found: &Headings<'_>| found.section(REWARDS);
    let block_at = add_below(&mut after, place, REWARDS, block.trim_end()).start;
    let read = outline(&after);
    let mut matching = read.iter().filter(|found| !found.review && found.id == id);
    let ours = matching
        .next()
        .is_some_and(|found| found.range == (block_at..block_at + block.len()))
        && matching.next().is_none();
    match inserted_in(&after, place, block_at..block_at + block.len()) {
        Err(NotShown { in_code: true, .. }) => return Err(REWARDS_IN_CODE),
        Err(_) => return Err(REWARDS_NOT_READ),
        Ok(()) if !ours => return Err(REWARDS_NOT_READ),
        Ok(()) => {}
    }
    Ok((after, block_at))
}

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

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]

    #[test]
    fn a_failed_note_save_says_plain_words_from_the_error_kind() {
        let raw = std::io::Error::new(std::io::ErrorKind::Interrupted, "raw words (os error 99)");
        let plain = "Not saved. File cannot be saved. Check that the disk that holds it is connected, then try again. (The system said: Raw words.)";
        assert_eq!(not_saved(&raw), plain);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Session 1.md");
        fs::write(&path, "---\nsession_id: 1\n---\n# One\n").unwrap();
        let mut draft = Draft::without_id(&path).unwrap();
        FAILING_WRITES.set(Some(28));
        typed(&mut draft, "More words.\n");
        draft.save();
        FAILING_WRITES.set(None);
        let full = "Not saved. Disk is full. Free some space on the disk, then try again.";
        assert!(draft.save_notice().unwrap().contains(full));
        fs::write(&path, [0xff]).unwrap();
        draft.save();
        assert!(draft.save_notice().unwrap().contains("UTF-8"));
        fs::remove_file(&path).unwrap();
        draft.save();
        assert!(draft.state.is_missing(), "and only then it is missing");
    }
    use super::*;

    fn listed_references(text: &str) -> std::collections::BTreeSet<String> {
        listed_loot(text).into_keys().collect()
    }

    fn typed(draft: &mut Draft, words: &str) {
        draft.body.own(|body| body.push_str(words));
        draft.edited();
    }

    fn replace_draft(draft: &mut Draft, words: &str) {
        let _ = draft.body.own(|body| body.replace(words));
        draft.edited();
    }

    /// A block goes at the end of `## Loot and rewards`, or under that heading added at the
    /// end. Undo in any order is exact, and the last one puts back the note's own bytes.
    #[test]
    fn a_rewards_block_and_its_undo_are_exact_fragments() {
        let a = "- [[Timeline#^t-a|Bridge]]\n  - XP 200 for 1 at 0 HP\n  - 30 gp\n";
        let b = "- [[Timeline#^t-b|Shrine]]\n  - Iron key\n";
        let c = "- [[Timeline#^t-c|Salt path]]\n  - A wax seal\n";
        let blocks = [("t-a", a), ("t-b", b), ("t-c", c)].map(|(id, block)| RewardsBlock {
            id: id.into(),
            block: block.into(),
        });
        let with = |note: &str| rewards_file(note, &blocks[..1]);
        let template =
            "# Session 2\n\n## What happened\n\n## Loot and rewards\n\n## Open threads\n\n";
        let (one, at) = with(template).unwrap();
        assert_eq!(&one[at..at + a.len()], a);
        let new_heading = format!("## {REWARDS}\n\n{a}");
        for note in ["# S\n\nWords.\n", "# S\n\nWords.", "", "# S\n\n"] {
            assert!(with(note).unwrap().0.ends_with(&new_heading), "{note:?}");
        }
        for note in ["# S\n\n## loot and rewards", "## Loot and rewards\n\nTyped"] {
            let text = with(note).unwrap().0;
            let second = text.contains(&format!("\n\n## {REWARDS}\n\n"));
            assert!(text.ends_with(&format!("\n{a}")) && !second, "{text:?}");
        }
        // The DM's own words about the fight are no award. An award that moved still is one.
        let nested = "## What happened\n- [[Timeline#^t-a|Bridge]]\n  - the captain escaped\n";
        assert!(listed_loot(nested)["t-a"].review && listed_loot(b)["t-b"].review);
        let newest = rewards_with_xp(&format!("{a}{nested}"), &|_| true);
        assert_eq!(newest, Some(true));
        let added = with(nested).unwrap().0;
        assert_eq!(added, format!("{nested}\n{new_heading}"));
        let renamed = added.replace("|Bridge]]\n  - XP", "|Bridge]] shared\n  - XP");
        assert!(with(&renamed).is_err(), "no second award for a new title");
        let fenced = format!("```markdown\n## {REWARDS}\n{a}```\n");
        assert!(listed_references(&fenced).is_empty());
        let text = with(&fenced).unwrap().0;
        assert!(text.ends_with(&format!("\n{new_heading}")));
        // A place that would not show the block is refused.
        for (note, why) in [
            ("# Session\n\n```\nunfinished example\n", REWARDS_IN_CODE),
            ("## Loot and rewards\n\n~~~\nopen\n", REWARDS_IN_CODE),
            ("# Session\n\n<!-- a draft\n", REWARDS_NOT_READ),
        ] {
            assert_eq!(with(note), Err(why), "{note:?}");
        }

        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(2, "", template)).unwrap();
        let read = || fs::read_to_string(&note.path).unwrap();
        let original = read();
        let head = original.strip_suffix(template).unwrap();
        let open = |text: &str| {
            fs::write(&note.path, text).unwrap();
            Draft::open(&note.path, note.id).unwrap()
        };
        let add =
            |draft: &mut Draft, at: usize| draft.add_rewards(note.id, |_| Some(blocks[at].clone()));
        let undo = |draft: &mut Draft, at: usize| draft.undo_rewards(note.id, &blocks[at].id);
        let (before, after) = template.split_at(template.find("\n## Open").unwrap());
        let before: &str = &format!("{before}\n");
        let added = "# Fen watch\n\n## Loot and rewards\n\n";
        for (body, before, after) in [(template, before, after), ("# Fen watch\n", added, "")] {
            for ending in ["\n", "\r\n"] {
                // Adds and Undos in each order. The file is always the live blocks in add order.
                for order in ["ABab", "ABba", "ABaCAbac", "CAcBCabc"] {
                    let mut live = Vec::new();
                    let mut draft = open(&format!("{head}{body}").replace('\n', ending));
                    for step in order.chars() {
                        let one = step.to_ascii_uppercase() as usize - 'A' as usize;
                        if step.is_ascii_uppercase() {
                            assert!(matches!(add(&mut draft, one), Ok((_, None))));
                            live.push(one);
                        } else {
                            assert_eq!(undo(&mut draft, one), Ok(None));
                            live.retain(|&kept| kept != one);
                        }
                        let listed = live.iter().map(|&one| blocks[one].block.as_str());
                        let listed: String = listed.collect();
                        let expected = match live.is_empty() {
                            true => format!("{head}{body}"),
                            false => format!("{head}{before}{listed}{after}"),
                        };
                        assert_eq!(read(), expected, "{order} at {step}, {ending:?}");
                        assert_eq!(draft.text(), expected);
                    }
                }
            }
        }
        // Waiting words are saved with the act.
        let mut draft = open(&original);
        typed(&mut draft, "A kite landed.\n");
        let words = draft.text();
        add(&mut draft, 0).unwrap();
        assert!(read().contains("A kite landed."));
        assert_eq!(undo(&mut draft, 0), Ok(None));
        assert_eq!(read(), words);
        // An Undo while the add waits for the disk.
        let mut draft = open(&original);
        FAILING_WRITES.set(Some(28));
        assert!(matches!(add(&mut draft, 0), Ok((_, Some(_)))));
        assert!(matches!(undo(&mut draft, 0), Ok(Some(_))));
        FAILING_WRITES.set(None);
        draft.save();
        assert_eq!(read(), original);
    }

    #[test]
    fn the_newest_rewards_block_says_whether_the_next_has_xp() {
        let fight = |id: &str| id != "t-rest";
        let with = "## Loot and rewards\n\n- [[Timeline#^t-1|One]]\n  - XP 1,250 for 3 at 0 HP · 250 each for 5\n";
        let without = "## Loot and rewards\n\n- [[Timeline#^t-2|Two]]\n  - 30 gp\n";
        let rest = "- [[Timeline#^t-rest|Short rest]]\n";
        let story = "- [[Timeline#^t-3|Three]] the captain escaped";
        let both = format!("{without}{with}{rest}");
        // The last block of a note is its newest; an event's line is not a block.
        for (note, expected) in [
            (story, None),
            ("", None),
            (without, Some(false)),
            (with, Some(true)),
            (&both, Some(true)),
            (rest, None),
        ] {
            assert_eq!(rewards_with_xp(note, &fight), expected);
        }
        let by_hand = with.replace("1,250 for 3 at 0 HP · 250 each for 5", "900 by agreement");
        let xp = &listed_loot(&by_hand)["t-1"].xp;
        assert_eq!(xp.as_deref(), Some("XP 900 by agreement"));
        // The sum reads the first number of each block's XP line, as the note stands.
        let three = "- [[Timeline#^t-3|Three]]\n  - XP 400 for 2 at 0 HP · 1 stood (XP 200)\n";
        let sum = xp_in_note(&format!("{with}{three}{rest}"), &fight);
        assert_eq!(sum, (1650, 2));

        // The scan answers for a note: its own block does not count, an earlier one does.
        let dir = tempfile::tempdir().unwrap();
        let mut book = crate::timeline::Book::default();
        let fight = book.add(crate::timeline::Kind::Encounter, None);
        book.edit_event(&fight, |event| event.run = Some(Uuid::new_v4()));
        let with = with.replace("t-1", &fight);
        let ids = [(1, ""), (2, with.as_str()), (3, ""), (4, "")].map(|(number, body)| {
            let note = create_note(dir.path(), &new_note(number, "", body));
            note.unwrap().id
        });
        let read = |book: &crate::timeline::Book| {
            let folder = scanned(dir.path());
            ids.map(|id| folder.prior_xp(id, book))
        };
        assert_eq!(read(&book), [None; 4]);
        book.edit_event(&fight, |event| {
            event.record_play(None, 1);
        });
        assert_eq!(read(&book), [None, None, Some(true), Some(true)]);
        fs::create_dir(dir.path().join("Archive")).unwrap();
        let broken = dir.path().join("Archive/Session 2.md");
        fs::write(broken, "---\nsession_id: [\n---\n").unwrap();
        assert_eq!(
            read(&book),
            [None; 4],
            "an unreadable note stops the search"
        );
        let archive = dir.path().join("Archive");
        fs::remove_file(archive.join("Session 2.md")).unwrap();
        let mode = |mode| {
            let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
            fs::set_permissions(&archive, mode).unwrap();
        };
        mode(0o300);
        assert_eq!(
            read(&book),
            [None; 4],
            "and a folder that Splat cannot list"
        );
        mode(0o700);
    }

    #[test]
    fn integrity_d10_new_notes_and_templates_refuse_a_gone_folder() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("Gone");
        assert!(create_note(&gone, &new_note(1, "", "Words")).is_err());
        assert!(create_template(&gone, "Notes", "Words").is_err());
        assert!(!gone.exists());
        FAILING_WRITES.set(Some(28));
        let refused = [
            create_template(dir.path(), "Notes", "Words").unwrap_err(),
            create_note(dir.path(), &new_note(13, "Full", "Words")).unwrap_err(),
        ];
        FAILING_WRITES.set(None);
        let full = "Not created. Disk is full. Free some space on the disk, then try again.";
        assert_eq!(refused, [full, full]);
        assert!(!dir.path().join(TEMPLATES).join("Notes.md").exists());
        assert!(list_notes(dir.path()).is_empty());
    }

    #[test]
    fn integrity_d9_new_identity_and_undo_keep_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(3, "Meeting", "DM's words")).unwrap();
        let copy = dir.path().join("Session 3 - Meeting (conflict).md");
        fs::copy(&note.path, &copy).unwrap();
        let listed = |also: &Path| {
            let notes = list_notes(dir.path());
            let row = notes.first().unwrap();
            notes.len() == 1 && row.path == note.path && row.also == [also.to_owned()]
        };
        assert!(listed(&copy), "the plain name");
        fs::remove_file(&copy).unwrap();
        scanned(dir.path()).remember().unwrap();
        let copy = dir.path().join("Session 4.md");
        fs::copy(&note.path, &copy).unwrap();
        assert!(listed(&copy), "a shorter name does not take the session");
        let before = fs::read(&copy).unwrap();
        let print = file_batch::Print::of(&before);
        let checked = CheckedCopy::read(&copy, "Session 4.md", note.id, Some(print)).unwrap();
        let undo = checked.new_identity(Uuid::new_v4()).unwrap();
        assert_eq!(list_notes(dir.path()).len(), 2);
        assert!(fs::read_to_string(&copy).unwrap().contains("DM's words"));
        undo.restore_session().unwrap();
        assert_eq!(fs::read(&copy).unwrap(), before);
        assert!(listed(&copy));
    }

    /// Only links to the thing change: not code, another path, a longer name, an event of the
    /// Timeline or the properties of a note.
    #[test]
    fn a_new_name_follows_every_link_and_leaves_other_words() {
        for (from, to, body, expected) in [
            (
                "Ash Pack",
                "Cinder Pack",
                "[[ash pack#Members|the pack]] `[[Ash Pack]]`\n```md\n[[Ash Pack]]\n```\n[[Places/Ash Pack]]\nAsh Pack\n- [[Ash Packs]]\n[[Ash Pack",
                "[[Cinder Pack#Members|the pack]] `[[Ash Pack]]`\n```md\n[[Ash Pack]]\n```\n[[Places/Ash Pack]]\nAsh Pack\n- [[Ash Packs]]\n[[Ash Pack",
            ),
            (
                "Crew",
                "Ash Crew",
                "[the map][map]\n\n[^1]: [[Crew]]\n[map]: Maps/Keep.md\n",
                "[the map][map]\n\n[^1]: [[Ash Crew]]\n\n[map]: Maps/Keep.md\n",
            ),
            (
                "Timeline",
                "Day",
                "[[Timeline]] [[Timeline#^t|A]]",
                "[[Day]] [[Timeline#^t|A]]",
            ),
        ] {
            let mut words = body.to_owned();
            assert!(rename_links(&mut words, from, NewName::Name(to)));
            assert_eq!(words, expected);
            assert!(!rename_links(&mut words, from, NewName::Name("Other")));
            // The same in a note that is not open.
            let front = format!("---\nsession_title: '[[{from}]]'\n---\n\n");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Session 1.md");
            fs::write(&path, format!("{front}{body}")).unwrap();
            assert!(rename_links_in_file(&path, from, NewName::Name(to)).unwrap());
            let written = fs::read_to_string(&path).unwrap();
            assert_eq!(written, format!("{front}{expected}"));
        }
        // A link to a file keeps the words that the DM reads, in a table too.
        let row = "- [[burned mill]] [[Burned Mill|the mill]] [[Burned Mill#Tactics]] [[Burned Mills]]\n\n";
        let mut words = format!("{row}| a |\n| --- |\n| [[Burned Mill]] |\n");
        let file = NewName::File("Encounters/Mill");
        assert!(rename_links(&mut words, "Burned Mill", file));
        assert_eq!(
            words,
            "- [[Encounters/Mill|burned mill]] [[Encounters/Mill|the mill]] \
             [[Encounters/Mill#Tactics|Burned Mill#Tactics]] [[Burned Mills]]\n\n\
             | a |\n| --- |\n| [[Encounters/Mill\\|Burned Mill]] |\n"
        );
    }

    fn scanned(folder: &Path) -> folder_read::SessionFolder {
        let mut read = folder_read::SessionFolder::default();
        read.scan(folder, std::time::SystemTime::now());
        read
    }

    fn file_of(id: Uuid, title: &str) -> String {
        format!(
            "---\nsession_id: {id}\nsession_number: 1\nsession_title: {title}\nsession_date: 2026-11-01\n---\n\n## What happened\n\nWords.\n"
        )
    }

    fn campaign_in(dir: &Path) -> Campaign {
        let campaign = Campaign::local(Uuid::from_u128(9), "Marches", dir);
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        campaign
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
        let create = |number, title, template: &str| {
            create_note(dir.path(), &new_note(number, title, template))
        };
        let template = "# {{number}} {{title}}\n{{date}} {{campaign}} {{unknown}}\n";
        let note = create(12, "The Bridge: at dusk?", template).unwrap();
        assert_eq!(note.link(), "Session 12 - The Bridge at dusk");
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(text.ends_with("# 12 The Bridge: at dusk?\n2026-11-01 The Marches {{unknown}}\n"));
        assert_eq!(list_notes(dir.path()), [note]);
        // A template keeps its own properties.
        let dated = "---\ntags: [session]\n---\n{{date:dddd D MMM}}\n";
        let own = create(14, "", dated).unwrap();
        let text = fs::read_to_string(&own.path).unwrap();
        let front = "---\ntags: [session]\nsession_id: ";
        assert!(text.starts_with(front) && text.ends_with("---\nSunday 1 Nov\n"));
        // A template that is a copy of a note would make two notes with one id.
        let copied = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\n---\n# Rook\n",
            own.id
        );
        let refused = create(15, "", &copied).unwrap_err();
        assert!(refused.contains("is a copy of a note"), "{refused}");
        // Two notes with one name both stay. The newest is first, and other files are no rows.
        let again = create(14, "", "B").unwrap();
        assert_ne!(again.path, own.path);
        for (name, text) in [("Ideas.md", "---\ntag: x\n---\nA"), ("Plain.md", "A")] {
            fs::write(dir.path().join(name), text).unwrap();
        }
        let notes = list_notes(dir.path());
        let numbers: Vec<_> = notes.iter().map(|note| note.number).collect();
        assert_eq!(numbers, [14, 14, 12]);
    }

    #[test]
    fn a_note_that_cannot_be_read_is_named_and_a_stranger_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            fs::write(dir.path().join(name), text).unwrap();
            dir.path().join(name)
        };
        create_note(dir.path(), &new_note(1, "", "Fine")).unwrap();
        write("Broken.md", "---\nsession_id: [\n---\nWords");
        write("Plain.md", "Mentions session_id in passing");
        fs::create_dir(dir.path().join("Archive")).unwrap();
        write("Archive/Session 2.md", "---\nsession_id: [\n---\nWords");
        write("Archive/Plain.md", "No session");
        let mut folder = scanned(dir.path());
        let files = folder.unreadable().iter();
        let names: Vec<_> = files.map(|file| &*file.name).collect();
        assert_eq!(names, ["Archive/Session 2.md", "Broken.md"]);
        // Two copies: the plainer name is the row. The other breaks and the row's file goes: the
        // older words do not come back.
        let later = || std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let twin = Uuid::from_u128(77);
        let text = |title: &str| file_of(twin, title);
        let row = write("Twin.md", &text("Ford"));
        write("Twin (copy).md", &text("Old ford"));
        let listed = |folder: &mut folder_read::SessionFolder| -> Vec<String> {
            folder.scan(dir.path(), later());
            let notes = folder.notes().iter().filter(|note| note.id == twin);
            notes.map(|note| note.title.clone()).collect()
        };
        assert_eq!(listed(&mut folder), ["Ford"]);
        write("Twin (copy).md", "---\nsession_id: [\n---\nWords");
        listed(&mut folder);
        fs::remove_file(&row).unwrap();
        assert!(listed(&mut folder).is_empty());
        // A note that the system does not open keeps its row until it opens again.
        let shut = write("Shut.md", &text("Shut"));
        listed(&mut folder);
        for mode in [0o000, 0o000, 0o644] {
            fs::set_permissions(&shut, fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(listed(&mut folder), ["Shut"]);
        }
    }

    #[test]
    fn the_list_and_its_search_follow_each_scan() {
        let dir = tempfile::tempdir().unwrap();
        let ids = [1, 2, 3].map(Uuid::from_u128);
        let path = |at: usize| dir.path().join(format!("Session {at}.md"));
        for (at, id) in ids.into_iter().enumerate() {
            fs::write(path(at), file_of(id, "Ford")).unwrap();
        }
        let later = || std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let mut folder = folder_read::SessionFolder::default();
        let found = |folder: &folder_read::SessionFolder, words: &str| {
            let mut found: Vec<_> = folder.search(words).unwrap().into_iter().collect();
            found.sort();
            found
        };
        assert!(folder.scan(dir.path(), later()));
        assert!(!folder.scan(dir.path(), later()), "a quiet scan");
        assert_eq!(found(&folder, "what happened"), ids);
        assert_eq!(found(&folder, "2026-11"), ids);
        assert_eq!(folder.search("  -- "), None, "no letters or digits");
        // Another note takes the place of a removed one: its words are its own.
        fs::write(path(1), file_of(ids[1], "Ford at night")).unwrap();
        fs::remove_file(path(2)).unwrap();
        let quiet = Uuid::from_u128(9);
        fs::write(path(3), file_of(quiet, "Quiet road")).unwrap();
        folder.scan(dir.path(), later());
        assert_eq!(found(&folder, "night"), [ids[1]]);
        assert_eq!(found(&folder, "ford"), ids[..2]);
        assert_eq!(found(&folder, "quiet"), [quiet]);
        // A change with the same stamp, in the tick of the last read, is still read.
        let now = std::time::SystemTime::now();
        fs::write(path(1), file_of(ids[1], "Ford at noon1")).unwrap();
        folder.scan(dir.path(), now);
        let stamp = fs::metadata(path(1)).unwrap().modified().unwrap();
        fs::write(path(1), file_of(ids[1], "Ford at dawn1")).unwrap();
        let file = fs::File::options().write(true).open(path(1)).unwrap();
        file.set_modified(stamp).unwrap();
        folder.scan(dir.path(), now);
        assert_eq!(found(&folder, "dawn1"), [ids[1]]);
        // Each copy can supply a match. Two copies cannot share the words of one match.
        let copy = dir.path().join("Session 1 (copy).md");
        fs::write(&copy, file_of(ids[1], "Midnight")).unwrap();
        folder.scan(dir.path(), later());
        assert_eq!(found(&folder, "midnight"), [ids[1]]);
        assert!(found(&folder, "midnight dawn1").is_empty());
        fs::write(
            &copy,
            file_of(ids[1], "Midnight").replace("Words.", "Distant stars."),
        )
        .unwrap();
        let revision = folder.words_revision();
        assert!(
            !folder.read_checked(&copy, later()),
            "the list is unchanged"
        );
        assert_ne!(folder.words_revision(), revision, "the words changed");
        assert_eq!(found(&folder, "stars midnight"), [ids[1]]);
        assert!(found(&folder, "stars dawn1").is_empty());
        fs::remove_file(copy).unwrap();
        folder.scan(dir.path(), later());
        assert!(found(&folder, "stars").is_empty());
        assert_eq!(found(&folder, "dawn1"), [ids[1]]);

        // Many different words in a file need only the offsets within a word.
        use crate::matching::{COLUMN_LOOKUPS, POSTINGS_READ};
        let places: String = (0..512).map(|n| format!("landing{n} ")).collect();
        let text = format!("{places}Étoile du nord. 18942. {}", "ab".repeat(80));
        fs::write(
            path(4),
            file_of(ids[1], "Midnight").replace("Words.", &text),
        )
        .unwrap();
        folder.scan(dir.path(), later());
        let before = COLUMN_LOOKUPS.get();
        assert_eq!(found(&folder, "nord"), [ids[1]]);
        let lookups = COLUMN_LOOKUPS.get() - before;
        let before = POSTINGS_READ.get();
        assert_eq!(found(&folder, "n"), [ids[0], ids[1], quiet]);
        let lists = POSTINGS_READ.get() - before;
        assert_eq!(found(&folder, "é"), [ids[1]]);
        assert_eq!(found(&folder, "éto 894 894"), [ids[1]]);
        assert_eq!(found(&folder, &"ba".repeat(48)), [ids[1]]);
        assert!(found(&folder, "nord dawn1").is_empty());
        fs::write(path(4), file_of(quiet, "Watchtower")).unwrap();
        folder.read_checked(&path(4), later());
        assert!(found(&folder, "nord").is_empty());
        assert_eq!(found(&folder, "watchtower"), [quiet]);
        assert!((1..=256).contains(&lookups), "{lookups} column lookups");
        assert_eq!(lists, 2, "one list for each copy slot");
    }

    /// As the form saves them.
    fn update_details(
        note: &Note,
        title: &str,
        date: &str,
        number: u32,
        campaign: &str,
    ) -> Result<Note, String> {
        let mut draft = Draft::open(&note.path, note.id)?;
        let act = draft.change_details(note, title, date, number, campaign.into());
        act.map_err(|fault| fault.words().to_owned())?;
        Ok(parse_note(&note.path, &draft.text()).unwrap())
    }

    #[test]
    fn details_change_and_the_dms_own_properties_and_words_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Session 1.md");
        let id = Uuid::from_u128(5);
        let text = format!(
            "---\nsession_id: {id}\nsession_number: 1\nsession_title: Old\nsession_date: 2026-01-01\ntags: [dnd]\n---\n\nMy words\n"
        );
        fs::write(&path, &text).unwrap();
        let note = parse_note(&path, &text).unwrap();
        let update = |note: &Note, title: &str, date: &str| {
            update_details(note, title, date, 4, "The Marches")
        };
        let note = update(&note, " New ", "2026-02-02").unwrap();
        let shown = (note.number, note.title.as_str(), note.date.as_str());
        assert_eq!(shown, (4, "New", "2026-02-02"));
        let before = fs::read_to_string(&path).unwrap();
        assert!(before.contains("tags: [dnd]") && before.ends_with("My words\n"));
        FAILING_WRITES.set(Some(13));
        let refused = update(&note, "Other", "2026-02-03").unwrap_err();
        FAILING_WRITES.set(None);
        assert!(refused.starts_with("Not saved. No permission to save."));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        // An outside edit of the details, or another session at the path.
        let other = "This file now holds another note.";
        for (old, new, why) in [
            ("2026-02-02", "2026-03-03".to_owned(), NOTE_CHANGED),
            (&*id.to_string(), Uuid::from_u128(6).to_string(), other),
        ] {
            let outside = before.replace(old, &new);
            fs::write(&path, &outside).unwrap();
            let refused = update(&note, "Other", "2026-02-03").unwrap_err();
            assert_eq!(refused, why);
            assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        }
    }

    #[test]
    fn a_blank_title_leaves_no_colon_and_a_rename_moves_the_heading() {
        let dir = tempfile::tempdir().unwrap();
        let read = |note: &Note| fs::read_to_string(&note.path).unwrap();
        // A line that is no heading keeps its colon.
        let rest = "\n\nNote: stays.\n#todo:\n\n```\n# Example:\n```\n";
        let template = format!("# Session {{{{number}}}}: {{{{title}}}}{rest}");
        let note = create_note(dir.path(), &new_note(3, "", &template)).unwrap();
        assert!(!read(&note).contains("session_title:"));
        assert!(read(&note).ends_with(&format!("# Session 3{rest}")));
        let titled = fill_template(&new_note(4, "Watch:", &template));
        assert_eq!(titled, format!("# Session 4: Watch:{rest}"));
        let rename = |note: &Note, title: &str| {
            update_details(note, title, "2026-11-01", 3, "The Marches").unwrap()
        };
        let note = rename(&note, "The Bridge");
        assert!(read(&note).ends_with(&format!("# Session 3: The Bridge{rest}")));
        // Even a change of case belongs to the DM.
        let lower = read(&note).replace("# Session 3: The Bridge", "# Session 3: the bridge");
        let changed = with_details(
            &lower,
            &note,
            "Crossing",
            &note.date,
            3,
            "The Marches".into(),
        )
        .unwrap();
        assert!(changed.ends_with(&format!("# Session 3: the bridge{rest}")));
        // A heading the DM wrote stays.
        let own = read(&note).replace("# Session 3: The Bridge", "# Our own heading");
        fs::write(&note.path, own).unwrap();
        let note = rename(&note, "Another");
        assert!(read(&note).contains("# Our own heading"));
        assert_eq!(note.title, "Another");
        assert!(!read(&rename(&note, "")).contains("session_title:"));
    }

    #[test]
    fn a_new_date_moves_the_date_line_and_only_that() {
        let dir = tempfile::tempdir().unwrap();
        let template = "# Session {{number}}\n\n{{date}}, The Marches\n\nOn 2026-11-01 we met.\n";
        let note = create_note(dir.path(), &new_note(1, "", template)).unwrap();
        let note = update_details(&note, "", "2026-11-07", 1, "The Marches").unwrap();
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(text.contains("\n2026-11-07, The Marches\n\nOn 2026-11-01 we met."));
        // An outside editor put two facts at the place of the date line. The reader and a change
        // of the details keep them.
        let facts = "2026-11-07 — I sent the players the map.\n2026-11-07 — Brin replied.\n";
        let prose = "2026-11-07, The Marches met at dusk.\n";
        let (front, _) = split_note(&text).unwrap();
        for (first, read, saved) in [
            ("", "", ""),
            (prose, prose, prose),
            ("2026-11-07\n", "", "2026-11-09\n"),
        ] {
            let body = format!("# Session 1\n\n{first}{facts}");
            let shown = without_own_heading(&body, &note, "The Marches".into());
            assert_eq!(shown, format!("{read}{facts}"));
            fs::write(&note.path, format!("{front}{body}")).unwrap();
            update_details(&note, "The map", "2026-11-09", 2, "The Marches").unwrap();
            let written = fs::read_to_string(&note.path).unwrap();
            let expected = format!("# Session 2: The map\n\n{saved}{facts}");
            assert_eq!(body_of(&written), expected);
        }
        // The campaign has another name now, which Splat keeps beside the old one.
        let mut campaign = Campaign::local(Uuid::nil(), "The Reach", dir.path());
        campaign.old_names = vec!["The Marches".into()];
        for (first, moved) in [
            ("2026-11-07, The Marches\n", "2026-11-09, The Marches\n"),
            ("2026-11-07, The Reach\n", "2026-11-09, The Reach\n"),
            // The words of the DM.
            (
                "2026-11-07, we met the baron\n",
                "2026-11-07, we met the baron\n",
            ),
        ] {
            let body = format!("# Session 1\n\n{first}\nRain.\n");
            fs::write(&note.path, format!("{front}{body}")).unwrap();
            let names = Names::of(Some(&campaign));
            let shown = without_own_heading(&body, &note, names);
            assert_eq!(shown.starts_with(first), first == moved);
            let mut draft = Draft::open(&note.path, note.id).unwrap();
            let act = draft.change_details(&note, "", "2026-11-09", 1, names);
            assert!(act.is_ok());
            let written = fs::read_to_string(&note.path).unwrap();
            assert!(written.ends_with(&format!("# Session 1\n\n{moved}\nRain.\n")));
        }
    }

    #[test]
    fn a_draft_saves_only_the_body_after_its_pause() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let source = fs::read_to_string(&note.path).unwrap();
        // Another line ending on the first line keeps the note's identity.
        fs::write(&note.path, source.replacen("---\n", "---\r\n", 1)).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        assert_eq!(draft.state, DraftState::Clean);
        draft.body.own(|body| body.push_str("More\n"));
        let first = Instant::now();
        draft.edited_at(first);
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
        assert!(draft.state == DraftState::Saved && draft.deadline().is_none());
        let recovered = FileDraft::recover(None, &note.path, SessionNote, Some(note.id), backup);
        assert!(!recovered.unsaved(), "the write already reached disk");
        let text = fs::read_to_string(&note.path).unwrap();
        assert!(text.starts_with("---\nsession_id:") && text.ends_with("\nStart\nMore\n"));
    }

    #[test]
    fn joining_a_note_keeps_fenced_prose_in_the_body() {
        let tags = "---\ntags: [coast]\n---\n";
        for (head, words, front) in [
            ("", "Plan\n", ""),
            (tags, "Plan\n", tags),
            ("", "---\nLocation: Coast\n---\nPlan\n", "---\n{}\n---\n"),
        ] {
            for ending in ["\n", "\r\n"] {
                let [head, words] = [head, words].map(|text| text.replace('\n', ending));
                let joined = SessionNote.join(&head, &words);
                let (kept, body) = SessionNote.split(&joined).unwrap_or(("", &joined));
                assert_eq!(kept.replace("\r\n", "\n"), front);
                assert_eq!(body, words);
            }
        }
    }

    #[test]
    fn a_draft_stops_at_a_change_made_elsewhere_and_the_dm_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let read = || fs::read_to_string(&note.path).unwrap();
        let write = |text: &str| fs::write(&note.path, text).unwrap();
        let original = read();
        let outside = original.replace("Start", "From Obsidian");
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        write(&outside);
        replace_draft(&mut draft, "Mine\n");
        draft.follow_disk();
        assert_eq!(draft.body.as_str(), "Mine\n");
        let act = |words: &str| Ok(format!("{words}- [[Act]]\n"));
        let refused = draft.apply(note.id, act);
        assert_eq!(refused, Err(ActFault::Changed));
        draft.save();
        typed(&mut draft, "And more\n");
        draft.save();
        assert!(draft.state.is_conflict(), "typing does not hide the choice");
        assert_eq!(read(), outside);
        // The file changes again, or goes back, before the press: Overwrite shows it first.
        for unseen in [format!("{outside}Second edit.\n"), original.clone()] {
            write(&unseen);
            assert!(draft.overwrite().is_err());
            assert_eq!(read(), unseen);
            assert_eq!(draft.disk(), Some(unseen.as_str()));
        }
        assert!(draft.overwrite().is_ok());
        assert_eq!(read(), original.replace("Start\n", "Mine\nAnd more\n"));

        write(&outside);
        replace_draft(&mut draft, "Kept for one step\n");
        draft.save();
        draft.reload_keeping_undo().unwrap();
        assert!(draft.body.contains("From Obsidian"));
        draft.undo_dropped();
        assert_eq!(draft.body.as_str(), "Kept for one step\n");
        draft.save();
        assert_eq!(draft.disk(), Some(&*outside), "Undo gives back the choice");
        let backup = draft.backup();
        let mut recovered =
            FileDraft::recover(None, &note.path, SessionNote, Some(note.id), backup);
        drop(recovered.save());
        assert_eq!(recovered.disk(), Some(&*outside), "also after a crash");
        assert_eq!(read(), outside);
        draft.reload().unwrap();
        // A clean draft follows the disk.
        for text in [&original, &outside] {
            write(text);
            draft.follow_disk();
            assert_eq!(draft.text(), *text);
        }

        // Another session's bytes at the path are not this note.
        let other = create_note(dir.path(), &new_note(2, "", "Theirs\n")).unwrap();
        let theirs = fs::read_to_string(&other.path).unwrap();
        write(&theirs);
        draft.follow_disk();
        assert!(draft.body.contains("From Obsidian"), "not theirs");
        replace_draft(&mut draft, "Mine again\n");
        draft.save();
        assert_eq!(draft.state, DraftState::MISSING);
        assert!(draft.overwrite().is_err() && draft.reload().is_err());
        assert!(draft.body.as_str() == "Mine again\n" && read() == theirs);

        // Overwrite takes the words of a template's draft and the properties of its file, also
        // when an outside editor removed them. Words that look like properties stay words.
        let path = dir.path().join("Journey.md");
        for words in ["Mine\n", "---\nLocation: Coast\n---\nPlan\n"] {
            fs::write(&path, "---\ntags: [coast]\n---\nStart\n").unwrap();
            let mut template = Draft::without_id(&path).unwrap();
            replace_draft(&mut template, words);
            fs::write(&path, "From Obsidian\n").unwrap();
            template.save();
            template.overwrite().unwrap();
            assert_eq!(Draft::without_id(&path).unwrap().body.as_str(), words);
            assert!(!fs::read_to_string(&path).unwrap().contains("coast"));
        }
    }

    #[test]
    fn a_note_act_follows_the_disk_saves_at_once_and_keeps_its_undo() {
        let dir = tempfile::tempdir().unwrap();
        let plan = "## Plan for tonight\n\n- [[Bridge]]\n\n## What happened\n";
        let make = |number| create_note(dir.path(), &new_note(number, "", plan)).unwrap();
        let (note, other) = (make(1), make(2));
        let act = |draft: &mut Draft, line: &str| {
            let owner = draft.owner().unwrap();
            draft.apply(owner, |words| {
                let mut words = words.to_owned();
                insert_in_plan(&mut words, line)?;
                Ok(words)
            })
        };
        let read = |note: &Note| fs::read_to_string(&note.path).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        let outside = read(&note).replace("happened\n", "happened\n\nFrom Obsidian.\n");
        fs::write(&note.path, outside.replace('\n', "\r\n")).unwrap();
        let a = act(&mut draft, "- [[Wolf Pack]]").unwrap();
        let bridge = "- [[Bridge]]\n";
        let added = outside.replace(bridge, &format!("{bridge}- [[Wolf Pack]]\n"));
        assert_eq!(read(&note), added);
        // The Undo belongs to its own file and note.
        let copy = dir.path().join("Copy.md");
        fs::copy(&note.path, &copy).unwrap();
        let mut copied = Draft::open(&copy, note.id).unwrap();
        assert_eq!(a.undo(&mut copied), Err(ActFault::OtherNote));
        fs::remove_file(&copy).unwrap();
        let mut second = Draft::open(&other.path, other.id).unwrap();
        let b = act(&mut second, "- [[Toll Gang]]").unwrap();
        a.undo(&mut draft).unwrap();
        assert_eq!(read(&note), outside);
        let with_b = read(&other);
        assert!(with_b.contains("- [[Toll Gang]]"));
        typed(&mut second, "Typed.\n");
        let redo = b.undo(&mut second).unwrap();
        assert_eq!(
            second.text(),
            with_b.replace("- [[Toll Gang]]\n", "") + "Typed.\n"
        );
        let b = redo.undo(&mut second).unwrap();
        assert_eq!(second.text(), with_b.clone() + "Typed.\n");
        // Two unsaved versions need a choice. Neither one changes.
        let later = format!("{with_b}From Obsidian again.\n");
        fs::write(&other.path, &later).unwrap();
        assert_eq!(b.undo(&mut second), Err(ActFault::Changed));
        assert_eq!((read(&other), second.text()), (later, with_b + "Typed.\n"));

        // An Undo that cannot be saved waits with the words typed before and after it. So does an
        // act, and the next save writes both.
        typed(&mut draft, "A cairn marks the fork.\n");
        let words = draft.text();
        let cairn = act(&mut draft, "- [[Cairn]]").unwrap();
        FAILING_WRITES.set(Some(28));
        cairn.undo(&mut draft).unwrap();
        assert!(draft.problem().is_some());
        typed(&mut draft, "The raft held.\n");
        draft.save();
        let before = read(&note);
        let failed = act(&mut draft, "- [[Ash Pack]]");
        assert!(matches!(failed, Err(ActFault::Why(_))), "{failed:?}");
        assert_eq!(read(&note), before);
        FAILING_WRITES.set(None);
        draft.save();
        assert_eq!(read(&note), format!("{words}The raft held.\n"));

        let gone = draft.apply(note.id, |_| Err(ActFault::LineChanged));
        assert_eq!(gone, Err(ActFault::LineChanged));
        fs::rename(&note.path, dir.path().join("Away.txt")).unwrap();
        assert_eq!(act(&mut draft, "- [[Lost]]"), Err(ActFault::Missing));
        fs::copy(&other.path, &note.path).unwrap();
        draft.follow_disk();
        assert_eq!((draft.owner(), draft.note_id()), (Some(note.id), None));
        assert!(Draft::open(&note.path, note.id).is_err());
        assert_eq!(act(&mut draft, "- [[Lost]]"), Err(ActFault::OtherNote));
        assert_eq!(read(&note), read(&other));
        let malformed = read(&other).replacen("---\n", "---\nweather: [\n", 1);
        fs::write(&note.path, &malformed).unwrap();
        assert_eq!(act(&mut draft, "- [[Lost]]"), Err(ActFault::Unreadable));
        assert_eq!(read(&note), malformed);

        // A conflict between the check and save leaves both versions for the DM to choose.
        let third = make(3);
        let mut pending = Draft::open(&third.path, third.id).unwrap();
        let outside = read(&third).replace("happened\n", "happened\n\nOutside.\n");
        let undo = pending.apply(third.id, |words| {
            fs::write(&third.path, &outside).unwrap();
            Ok(format!("{words}Pending\n"))
        });
        assert!(pending.state.is_conflict());
        let mine = pending.text();
        assert_eq!(undo.unwrap().undo(&mut pending), Err(ActFault::Changed));
        assert_eq!(pending.text(), mine);
        assert!(pending.body.contains("Pending") && pending.state.is_conflict());
        assert_eq!(read(&third), outside);
    }

    /// Words go to the end of `What happened`, else to the end of the note.
    #[test]
    fn words_go_under_what_happened_or_at_the_end() {
        let recap = nested_in_note("> A draft.\n\n## Recap\n\nA rest.\n");
        let recap = recap.as_str();
        let met = "## What happened\n\nWe met.\n";
        for (note, words, expected) in [
            ("@\n\n## Next\n", "A", "@\nA\n\n\n## Next\n"),
            ("## What happened\n", "A", "## What happened\n\nA\n"),
            ("Free text\n\n", "A", "Free text\n\nA\n\n"),
            ("", "A", "A\n"),
            // A longer heading that starts the same way is not this one.
            (
                "## What happened later\n\nX\n",
                "A",
                "## What happened later\n\nX\n\nA\n",
            ),
            // The headings of a summary go one level down, so the sections of the note stay.
            (
                "@\n## Next\n",
                recap,
                "@\n> A draft.\n\n### Recap\n\nA rest.\n\n## Next\n",
            ),
        ] {
            let mut written = note.replace('@', met);
            insert_in_note(&mut written, words);
            assert_eq!(written, expected.replace('@', met));
        }
        let nested = format!("{met}\n### Recap\n\nA rest.\n\n## Open threads\n\n");
        let line = fresh_line_in_note(&nested);
        let before = format!("{}{}", &nested[..line.at], line.before);
        assert!(before.ends_with("A rest.\n\n"), "{before}");
    }

    #[test]
    fn a_table_note_starts_on_a_fresh_line_under_what_happened() {
        use splat_note_editor::{NoteModel, Taken, ViewSelection};
        let write = |body: &str, words: &str| {
            let mut note = NoteModel::new(body);
            let revision = note.revision();
            note.open_line(fresh_line_in_note(body));
            note.settle();
            assert_eq!((note.source(), note.revision()), (body, revision));
            let view = note.display().unwrap();
            let range = view.selection.range();
            let after = range.start + words.len();
            let mut text = view.text.to_owned();
            text.replace_range(range.clone(), words);
            let selection = ViewSelection::of(after..after, false);
            let taken = note.type_display(&text, selection, Some(range));
            assert!(matches!(taken, Taken::Edited(_)));
            let caret = note.selection().unwrap().head.get();
            assert!(note.source()[..caret].ends_with(words));
            note.source().to_owned()
        };
        // A code block in the section is its words, and no note joins the next heading.
        let first = "## What happened\n\n```python\n# Read the dial\n```\n\nThe dial broke.\n";
        let mut note = format!("{first}\n## Open threads\n");
        for words in ["One.", "Two.", "Three."] {
            note = write(&note, words);
        }
        let expected = format!("{first}\nOne.\n\nTwo.\n\nThree.\n\n## Open threads\n");
        assert_eq!(note, expected);
        for blanks in ["\n", "\n\n", "\n\n\n", "\n\n\n\n"] {
            let tight = format!("## What happened{blanks}## Next\n");
            assert_eq!(write(&tight, "Été"), "## What happened\n\nÉté\n\n## Next\n");
        }
        for (plain, expected) in [
            ("Été", "Été\n\n水"),
            ("Été\n", "Été\n\n水"),
            ("Été\n\n", "Été\n\n水"),
            ("Été  \n", "Été  \n\n水"),
            ("", "水"),
        ] {
            assert_eq!(write(plain, "水"), expected);
        }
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
        let reader = |body| without_own_heading(body, &note, "The Marches".into());
        let editor =
            |body: &'static str| &body[editor_body_start(body, &note, "The Marches".into())..];
        let body = "# Session 2: Bridge\n\n2026-11-01, The Marches\n\n## What happened\n";
        assert_eq!(reader(body), "## What happened\n");
        assert_eq!(editor(body), "## What happened\n");
        // A paragraph that goes on after the date stays in the editor.
        let joined = "# Session 2: Bridge\n\n2026-11-01\nMara found the key.\n";
        assert_eq!(editor(joined), "2026-11-01\nMara found the key.\n");
        // The DM can write on the empty lines after the first one.
        let blanks = "# Session 2: Bridge\n\n\n\nAsh";
        assert_eq!((reader(blanks), editor(blanks)), ("Ash", "\n\nAsh"));
        // A heading the DM wrote stays, and so does a date line under it.
        let own = "# Our night\n\n2026-11-01\n";
        assert_eq!((reader(own), editor(own)), (own, own));

        let note = Note {
            title: "Élan".into(),
            ..note
        };
        let names = Names::from("The Marches");
        for title in ["# élan", "# Session 2: élan"] {
            let body = format!("{title}\n\nA clue.\n");
            assert_eq!(without_own_heading(&body, &note, names), "A clue.\n");
            let start = editor_body_start(&body, &note, names);
            assert_eq!(&body[start..], "A clue.\n");
        }
    }

    #[test]
    fn reading_leaves_out_empty_headings_and_keeps_filled_ones() {
        let text = "## Recap\n\n\n## Plan\n\nGo north.\n\n## People\n\n### Friends\n\n## Loot\n\n";
        assert_eq!(without_empty_sections(text), "## Plan\n\nGo north.\n");
        // A heading whose subheading has words is not empty.
        let nested = "## People\n\n### Friends\n\nHobb.\n";
        assert_eq!(without_empty_sections(nested), nested);
    }

    #[test]
    fn a_section_is_found_by_its_heading() {
        let shown = "What happened";
        let two = "## What happened\n\nA.\n\n## Loot\n\nB.\n";
        let traps = "## Traps\n\nPit.\n\n## `*Traps*`\n\nGlyph.\n";
        let code = "```\n# Dial\n```\n> # Quoted\n- # Listed";
        let coded = format!("## Loot\n\n{code}\n\nNext\n---\nB.\n");
        for (body, name, expected) in [
            (two, shown, "A."),
            (two, "Loot", "B."),
            (two, "Gold", ""),
            ("## What happened\n\n\n", shown, ""),
            ("## What happened later\nA.\n", shown, ""),
            // Any level. The section ends at a heading of its level or higher.
            (
                "### Loot ##\nA.\n#### S\nB.\n## Next\n",
                "Loot",
                "A.\n#### S\nB.",
            ),
            // No `#` line of a code block, a quote, a list or a comment is a heading.
            (&coded, "Loot", code),
            (&coded, "Dial", ""),
            (&coded, "Next", "B."),
            ("## Loot\n\nA.\n\n%%\n## Next\n%%\n\nB.\n", "Next", ""),
            // The words as they are shown, in any case.
            ("## **What  happened**\n\nA.\n", shown, "A."),
            ("## What\u{a0}happened\t\n\nA.\n", shown, "A."),
            ("## plan FOR tonight\n\nA.\n", PLAN, "A."),
            (
                "What happened ##\n---\nNo.\n\n# What happened\nA.",
                shown,
                "A.",
            ),
            (traps, "*Traps*", "Glyph."),
            (traps, "Traps", "Pit."),
        ] {
            let found = section_text(body, name);
            let expected = (!expected.is_empty()).then_some(expected);
            assert_eq!(found.as_deref(), expected, "{name:?} in {body:?}");
        }
        assert_eq!(notes_part_start("Plan.\n\n## *What* happened\n\nA.\n"), 7);
    }

    use proptest::strategy::Strategy as _;

    proptest::proptest! {
        /// For any note: headings and sections lie inside it, on character boundaries; two
        /// sections of one level do not overlap; no lookup and no insert panics; and a scene or
        /// a rewards block that an act writes is one that its reader lists.
        #[test]
        fn sections_lie_inside_the_note(parts in proptest::collection::vec(
            proptest::prop_oneof![
                proptest::sample::select(vec![
                    "# What happened", "## What happened", "### What happened ##", "## Plan for tonight",
                    "## Plan for tonight ", "# Prep", "## Prep", "### The plan", "## Secrets and clues", "#", "##", "What happened", "---", "===", "```", "~~~",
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
            let mut scened = body.clone();
            if add_scene(&mut scened, "A scene").is_ok() {
                let mut tasks = plan_lines(&scened).into_iter().flatten();
                proptest::prop_assert!(tasks.any(|task| task.words == "A scene"));
            }
            let mut inserted = body.clone();
            if insert_in_plan(&mut inserted, "- [ ] A scene").is_err() {
                proptest::prop_assert_eq!(&inserted, &body);
            }
            let _ = fresh_line_in_note(&body);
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
        let text = "See [[Ashfall Crossing]], [[Hobb|the miller]] and [[Timeline#^t-1|Day 1]]. [[Hobb]], [[open";
        assert_eq!(linked_names(text), ["Ashfall Crossing", "Hobb"]);
        assert_eq!(each_linked_name(text), ["Ashfall Crossing", "Hobb", "Hobb"]);
        let plain = "See Ashfall Crossing, the miller and Day 1. Hobb, [[open";
        assert_eq!(plain_links(text), plain);
    }

    #[test]
    fn a_plan_line_goes_under_the_plan_heading() {
        let mut body = "## Plan for tonight\n\n\n\n## What happened\n\n".to_owned();
        insert_in_plan(&mut body, "- [[A]]").unwrap();
        insert_in_plan(&mut body, "- [[B]]").unwrap();
        let both = "## Plan for tonight\n\n- [[A]]\n- [[B]]\n\n\n## What happened\n\n";
        assert_eq!(body, both);
        // The first of the DM's own names for the plan is the plan. A title, a story heading and
        // a heading inside another section are not. The plan ends at the next section, at any level.
        let secret = "## Secrets and clues\n\n### The plan\n\n- [ ] Betray them\n\n";
        for (before, heading, next) in [
            (
                "# Prep\n\n## History\n\n- [ ] Old\n\n",
                "## Prep",
                "## Prep",
            ),
            (
                "## The duke’s plan\n\n## Scenes from the war\n\n",
                "### TONIGHT’S plan",
                "## Prep",
            ),
            (secret, "## Tonight's plan", "## Prep"),
            (
                "## Prep\n\n- [ ] Old\n\n",
                "### Plan for tonight",
                "## Prep",
            ),
            ("", "## Prep", "### Secrets and clues"),
            (
                secret,
                "## Plan for tonight",
                "### Open threads\n\n### Scenes",
            ),
        ] {
            let note = |lines| format!("{before}{heading}\n\n{lines}\n{next}\n\n- [ ] Z\n");
            let mut own = note("- [ ] A\n");
            insert_in_plan(&mut own, "- [[B]]").unwrap();
            assert_eq!(own, note("- [ ] A\n- [[B]]\n"));
            assert_eq!(plan_lines(&own).len(), 2, "{own}");
            assert_eq!(said_of_plan(&own, "Added.".into()), "Added.");
        }
        // Without a plan the act makes the section, and says so.
        for none in [
            "",
            "The ferry leaves.\n",
            "## On the road\n\n- [ ] A\n",
            secret,
        ] {
            let mut made = none.to_owned();
            insert_in_plan(&mut made, "- [[B]]").unwrap();
            assert!(made.starts_with(none) && made.ends_with("## Plan for tonight\n\n- [[B]]\n"));
            let said = "Added. Splat added the section “Plan for tonight”.";
            assert_eq!(said_of_plan(none, "Added.".into()), said);
        }
        // The line would be in a code block or a comment that is open: nothing changes.
        for (open, in_code) in [
            (
                "## Recap of last time\n\n```\nsignal\n\n## Plan for tonight\n\n- [[Bridge]]\n",
                true,
            ),
            ("## Plan for tonight\n\n```\nsignal\n", true),
            ("## Prep\n\n%% private draft\n", false),
        ] {
            let mut words = open.to_owned();
            let refused = Err(NotShown { in_code });
            assert_eq!(insert_in_plan(&mut words, "- [[Hobb]]"), refused);
            assert_eq!(add_scene(&mut words, "Meet Hobb"), refused);
            assert_eq!(words, open);
        }
    }

    /// A task line is a scene line, a plain or nested line is not, and a tick, a removal and a
    /// new scene change only their own line.
    #[test]
    fn a_task_line_of_the_plan_is_a_scene_line_and_changes_alone() {
        // Each line as the plan reads it. A line in a code block is no plan line.
        let listed = |body: &str| {
            let entries = plan_entries_in(&headings(body)).into_iter();
            let lines = entries.map(|entry| match entry.line {
                Some(task) => format!("{} {} {}", task.at, task.done, task.words),
                None => Vec::from_iter(entry.links.into_iter().map(|link| link.name)).join(","),
            });
            lines.collect::<Vec<_>>().join("|")
        };
        let body = "## Plan for tonight\n\n- [[Bridge]]\n- [ ] [[Captain Varra]]\n  - [ ] nested\n* [x] The miller is the informer\n- [] not a box\n1. [ ] numbered\n\n## What happened\n\n- [ ] Not the plan\n";
        let expected = "Bridge|3 false [[Captain Varra]]||5 true The miller is the informer||";
        assert_eq!(listed(body), expected);
        let fenced = "## Plan for tonight\n\n- [ ] Ride north\n```\n- [ ] Meet Wren\n```\n~~~md\n- [x] Bell checked\n~~~\n- [ ] Ride south\n";
        assert_eq!(listed(fenced), "2 false Ride north|9 false Ride south");

        let varra = "- [ ] [[Captain Varra]]";
        let tick = change_line(body, 3, varra, &ticked(varra, true));
        let ticked_body = body.replace(varra, "- [x] [[Captain Varra]]");
        assert_eq!(tick.unwrap(), ticked_body);
        assert_eq!(ticked("* [x] The miller", false), "* [ ] The miller");
        // Two lines with the same words: the act changes the one at its own place, and a place
        // that holds other words now changes nothing.
        let once = "## Plan for tonight\n\n- [ ] A\n- [[Bridge]]\n";
        let twice = format!("{once}- [ ] A\n");
        let second = change_line(&twice, 4, "- [ ] A", "- [x] A");
        assert_eq!(second.unwrap(), format!("{once}- [x] A\n"));
        for (at, words) in [(2, "- [ ] B"), (3, "- [ ] A"), (9, "- [ ] A")] {
            assert_eq!(change_line(&twice, at, words, ""), None);
        }
        let plan = "## Plan for tonight\n\n";
        for (before, heading, after) in [
            (format!("{plan}- [[Bridge]]\n"), "", "\n## What happened\n"),
            ("# Session 1\n\nWords.\n".into(), &*format!("\n{plan}"), ""),
        ] {
            let mut scened = format!("{before}{after}");
            add_scene(&mut scened, "  Meet\nHobb ").unwrap();
            assert_eq!(scened, format!("{before}{heading}- [ ] Meet Hobb\n{after}"));
        }
        // The same scene already above an open code block does not make the new one show.
        let doubled = "## Plan for tonight\n\n- [ ] Meet Wren\n\n```\nMap key\n";
        assert!(add_scene(&mut doubled.to_owned(), "Meet Wren").is_err());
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
    fn templates_list_the_campaigns_own_first_and_replace_a_built_in_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            list_templates(dir.path(), None).unwrap().len(),
            BUILT_IN_TEMPLATES.len()
        );
        create_template(dir.path(), "Downtime", "Between adventures").unwrap();
        create_template(dir.path(), "Short notes", "My version").unwrap();
        let templates = list_templates(dir.path(), None).unwrap();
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
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let campaign = campaign_in(dir.path());
        let old = open_folder(&campaign).unwrap();
        let note = create_note(&old, &new_note(1, "The Bridge", "My words.")).unwrap();
        let own = note.path.strip_prefix(&old).unwrap().to_path_buf();
        let mut files = vec![(own, fs::read(&note.path).unwrap())];
        for path in [
            "Timeline.md",
            "Templates/Own.md",
            "Recordings/session/audio.wav",
            "Recordings/session/audio.transcript.md",
        ] {
            splat_campaign::file_batch::outside::create(old.join(path), path).unwrap();
            files.push((path.into(), path.into()));
        }
        // A note that Splat cannot read moves too, also from a subfolder.
        let broken = "---\nsession_id: [\n---\nOlder words.";
        fs::create_dir(old.join("Archive")).unwrap();
        fs::write(old.join("Archive/Session 2.md"), broken).unwrap();
        files.push(("Archive/Session 2.md".into(), broken.into()));
        let all_in = |place: &Path| {
            let mut files = files.iter();
            folder(&campaign).unwrap() == place
                && files
                    .all(|(path, bytes)| fs::read(place.join(path)).ok().as_ref() == Some(bytes))
        };
        fs::write(old.join("Other.md"), "Not a session note.").unwrap();
        let picture = old.join("Map.png");
        fs::write(&picture, [0xff]).unwrap();
        let alias = old.join("Map copy.png");
        std::os::unix::fs::symlink(&picture, &alias).unwrap();

        // A linked archive is one link. No file below it is part of the scan.
        let archive = dir.path().join("Older sessions");
        fs::create_dir(&archive).unwrap();
        let unreadable = archive.join("Bad.md");
        fs::write(&unreadable, [0xff]).unwrap();
        let link = old.join("Archive/Older");
        std::os::unix::fs::symlink(&archive, &link).unwrap();
        let why =
            move_storage(&campaign, "Nights").expect_err("A linked archive must stop the move");
        assert!(why.contains("Archive/Older is a link"), "{why}");
        assert!(all_in(&old) && !dir.path().join("Nights").exists());
        assert!(link.is_symlink() && unreadable.exists());
        let other = old.join("One.md");
        std::os::unix::fs::symlink(&note.path, &other).unwrap();
        let why = move_storage(&campaign, "Nights").unwrap_err();
        assert_eq!(
            why,
            "Not moved. Move 2 symbolic links by hand first. Start with Archive/Older."
        );
        assert!(all_in(&old) && !dir.path().join("Nights").exists());
        assert!(link.is_symlink() && other.is_symlink());
        fs::remove_file(other).unwrap();
        fs::remove_file(link).unwrap();

        let new = dir.path().join("Evenings");
        fs::create_dir_all(new.join("Templates")).unwrap();
        let taken = new.join("Templates/Own.md");
        fs::write(&taken, "Existing template").unwrap();
        let refused = move_storage(&campaign, "Evenings").unwrap_err();
        assert!(refused.contains("already exists") && all_in(&old));
        assert_eq!(fs::read_to_string(&taken).unwrap(), "Existing template");
        fs::remove_file(&taken).unwrap();
        assert_eq!(move_storage(&campaign, "Evenings").unwrap(), new);
        assert!(all_in(&new) && !files.iter().any(|(path, _)| old.join(path).exists()));
        assert!(old.join("Other.md").exists());
        assert!(alias.is_symlink() && picture.exists());

        // A move that stops half-way puts back what it moved.
        let recordings = new.join("Recordings/session");
        let lock =
            |mode| fs::set_permissions(&recordings, fs::Permissions::from_mode(mode)).unwrap();
        lock(0o555);
        let refused = move_storage(&campaign, "Mornings");
        lock(0o755);
        let why = refused.unwrap_err();
        assert!(why.contains("was not moved. No permission"), "{why}");
        assert!(all_in(&new));
        fs::write(new.join("Bad.md"), [0xff, 0xfe, b'\n']).unwrap();
        let refused = move_storage(&campaign, "Nights").unwrap_err();
        assert!(refused.starts_with("Not moved. Splat cannot read Bad.md as text."));
        assert_eq!(fs::read(new.join("Bad.md")).unwrap(), [0xff, 0xfe, b'\n']);
        assert!(all_in(&new) && !dir.path().join("Nights").exists());

        fs::rename(new.join("Bad.md"), new.join("Archive/Bad.md")).unwrap();
        fs::write(new.join("Bad.md"), "Other words.").unwrap();
        let refused = move_storage(&campaign, "Nights").unwrap_err();
        assert!(
            refused.starts_with("Not moved. Splat cannot read Archive/Bad.md as text."),
            "{refused}"
        );
        assert!(all_in(&new) && !dir.path().join("Nights").exists());

        fs::remove_file(new.join("Archive/Bad.md")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let other = Campaign::local(Uuid::from_u128(27), "Other", outside.path());
        CampaignDocument::new(&other).unwrap().save().unwrap();
        // A campaign above the chosen folder does not claim it. One below it can.
        let nights = outside.path().join("Nights");
        let setting = nights.to_str().unwrap();
        let manifest = nights.join("Recordings/Game.md");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::copy(other.path.join("Campaign.md"), &manifest).unwrap();
        assert!(
            move_storage(&campaign, setting).is_err(),
            "A foreign destination took recordings"
        );
        assert!(all_in(&new));
        fs::remove_file(manifest).unwrap();
        move_storage(&campaign, setting).unwrap();
        assert!(all_in(&nights));
        let archive = nights.join("Archive");
        fs::copy(other.path.join("Campaign.md"), archive.join("Game.md")).unwrap();
        let next = outside.path().join("Later");
        move_storage(&campaign, next.to_str().unwrap()).unwrap();
        assert_eq!(
            fs::read_to_string(archive.join("Session 2.md")).unwrap(),
            broken
        );
        assert!(!next.join("Archive/Session 2.md").exists());
        assert_eq!(
            fs::read(next.join("Templates/Own.md")).unwrap(),
            b"Templates/Own.md"
        );
    }

    #[test]
    fn the_folder_comes_from_the_manifest_and_stays_inside_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = campaign_in(dir.path());
        assert_eq!(folder(&campaign).unwrap(), dir.path().join(DEFAULT_FOLDER));
        let path = dir.path().join("D20.42.22 Sessions");
        assert_eq!(save_folder(&campaign, "D20.42.22 Sessions").unwrap(), path);
        assert_eq!(folder_setting(&campaign).unwrap(), "D20.42.22 Sessions");
        assert!(save_folder(&campaign, "../outside").is_err());
        assert!(save_folder(&campaign, "  ").is_err());
        // The folder moved away: Splat names it and makes no new one.
        assert_eq!(folder(&campaign).unwrap(), path);
        fs::rename(&path, dir.path().join("Moved meetings")).unwrap();
        let fault = folder_typed(&campaign).unwrap_err();
        assert_eq!(fault, page::FolderFault::Missing(path.clone()));
        let error = folder(&campaign).unwrap_err();
        let start = format!("Splat cannot find the session folder {}", path.display());
        assert!(error.starts_with(&start), "{error}");
        assert!(!path.exists());
    }

    /// A note's file goes away. The draft stays, nothing is written at the old place, and the DM
    /// chooses: follow the moved file, make a new note, or drop the words.
    #[test]
    fn a_missing_file_keeps_the_draft_until_the_dm_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        let note = create_note(dir.path(), &new_note(1, "", "Start\n")).unwrap();
        let mut draft = Draft::open(&note.path, note.id).unwrap();
        let start = read(&note.path);
        fs::remove_file(&note.path).unwrap();
        replace_draft(&mut draft, "My words\n");
        draft.save();
        let mut returned = draft.clone();
        fs::write(&note.path, &start).unwrap();
        returned.discard();
        assert_eq!(
            returned.body.as_str(),
            "My words\n",
            "the missing file came back"
        );
        assert_eq!(returned.disk(), Some(start.as_str()));
        assert_eq!(read(&note.path), start);
        fs::remove_file(&note.path).unwrap();
        draft.discard();
        assert_eq!(draft.body.as_str(), "Start\n");
        assert_eq!(draft.state, DraftState::MISSING);
        for file in [&start, &start.replace('\n', "\r\n")] {
            let mut back = draft.clone();
            fs::write(&note.path, file).unwrap();
            back.follow_disk();
            assert_eq!(back.file_text(), Some(file.as_str()));
            back.undo_dropped();
            assert_eq!(
                back.body.as_str(),
                "My words\n",
                "Undo after the file returns"
            );
            assert_eq!(read(&note.path), *file);
            fs::remove_file(&note.path).unwrap();
        }
        draft.undo_dropped();
        assert_eq!(draft.body.as_str(), "My words\n");
        assert!(!note.path.exists(), "neither Discard nor its Undo writes");
        // Another file arrives at the place: Save again and Save keep it.
        fs::write(&note.path, "Arrived outside").unwrap();
        draft.save_again();
        draft.save();
        assert_eq!(read(&note.path), "Arrived outside");
        assert!(draft.unsaved() && draft.restored.is_none());

        // The file moved.
        fs::create_dir(dir.path().join("Past")).unwrap();
        let moved = dir.path().join("Past/Moved.md");
        fs::remove_file(&note.path).unwrap();
        fs::write(&moved, &start).unwrap();
        draft.save();
        assert_eq!(draft.clone().take_moved_to().as_ref(), Some(&moved));
        let elsewhere = dir.path().join("Moved again.md");
        let mut twice = draft.clone();
        fs::rename(&moved, &elsewhere).unwrap();
        twice.discard();
        assert_eq!(twice.body.as_str(), "My words\n", "the file moved again");
        assert_eq!(twice.take_moved_to(), Some(elsewhere.clone()));
        fs::rename(&elsewhere, &moved).unwrap();
        let mut followed = draft.clone();
        followed.save_moved();
        assert_eq!(read(&moved), start.replace("Start", "My words"));
        // Discard follows the moved file. Its Undo never writes over words that came later.
        let later = start.replace("Start", "Edited in Obsidian");
        fs::write(&moved, &later).unwrap();
        let mut dropped = draft.clone();
        dropped.discard();
        assert!(dropped.path == moved && dropped.body.as_str() == "Edited in Obsidian\n");
        dropped.undo_dropped();
        assert_eq!(dropped.body.as_str(), "My words\n");
        dropped.save();
        assert!(dropped.state.is_conflict());
        let backup = dropped.backup();
        let mut recovered = FileDraft::recover(None, &moved, SessionNote, Some(note.id), backup);
        drop(recovered.save());
        assert_eq!(recovered.disk(), Some(later.as_str()), "also after a crash");
        assert_eq!(read(&moved), later);
        assert!(dropped.overwrite().is_ok() && read(&moved).contains("My words"));
        // The file at the new place is another note: Discard does not follow it.
        let theirs = later.replace(&note.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&moved, theirs).unwrap();
        let mut other = draft.clone();
        other.discard();
        assert!(other.path == note.path && other.state.is_missing());

        // Save again makes a new note with an id of its own, and goes on in it.
        fs::write(&moved, &later).unwrap();
        draft.save_again();
        let id = draft.restored.expect("a new identity");
        typed(&mut draft, "A second bell.\n");
        draft.save();
        assert!(read(&note.path).ends_with("My words\nA second bell.\n"));
        let ids: Vec<_> = list_notes(dir.path()).iter().map(|note| note.id).collect();
        assert!(ids.len() == 2 && ids.contains(&id) && ids.contains(&note.id));
        // Also when the id has a quoted key.
        let quoted = format!("---\n\"session_id\": '{}'\n---\nOriginal", note.id);
        fs::write(&moved, &quoted).unwrap();
        let mut draft = Draft::open(&moved, note.id).unwrap();
        fs::remove_file(&moved).unwrap();
        let prose = "---\nLocation: Coast\n---\nPlan\n";
        replace_draft(&mut draft, prose);
        draft.save();
        draft.save_again();
        let saved = read(&moved);
        assert!(parse_note(&moved, &saved).is_some_and(|new| new.id != note.id));
        assert_eq!(body_of(&saved), prose);
    }
}
