//! Plain notes and typed entries in the campaign's World share one text editor.
//! Plain notes use their path for identity. Giving a note a type adds an ID and
//! makes its structured fields available in Edit.
//! See `docs/design/world-and-house-rules.md`.
#[path = "world/attach.rs"]
pub mod attach;
#[path = "world/canvas.rs"]
pub mod canvas;
#[path = "world/checks.rs"]
pub mod checks;
#[path = "world/creation.rs"]
pub mod creation;
#[path = "world/details.rs"]
mod details;
pub use details::*;
#[path = "world/edit.rs"]
pub mod edit;
#[path = "world/fields.rs"]
mod fields;
#[path = "world/file_fault.rs"]
pub mod file_fault;
#[path = "world/files.rs"]
pub mod files;
#[path = "world/inline.rs"]
mod inline;
use inline::InlineDraft;
#[path = "world/kept.rs"]
mod kept;
#[path = "world/lines.rs"]
pub mod lines;
#[path = "world/model.rs"]
pub mod model;
#[path = "world/owned.rs"]
mod owned;
#[path = "world/passage.rs"]
pub mod passage;
pub use passage::Passage;
#[path = "world/properties.rs"]
pub mod properties;
#[path = "world/recovery.rs"]
mod recovery;
#[path = "world/related.rs"]
pub mod related;
#[path = "world/rename_file.rs"]
mod rename_file;
#[path = "world/repair.rs"]
pub mod repair;
#[path = "world/sections.rs"]
mod sections;
#[path = "world/stories.rs"]
pub mod stories;
#[path = "world/texts.rs"]
pub mod texts;

use crate::{
    content_workspace::{DuplicateCopy, EntryRef, patch_fields},
    design::{
        self,
        outcome::{
            Choice, Fault, FaultMessage, KeptOutcome, MessageChoice, Messages, Notice, Outcome,
            PaneFrame, Said, Sentence, Severity, UndoStep, Verb,
        },
        reader as style,
    },
    library::note_path,
    lookup::{ContentIndex, Item},
    markdown_view::{FILE_LINK, NOTE_LINK},
    persistence::Campaign,
    roster::{GroupMember, RunGroup},
    session_notes as sessions,
};
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use serde_yaml_ng::{Mapping, Value};
use splat::character::stable_id;
use splat::content::{
    Entry, Reference,
    art::FORMATS,
    layout::{Field, FlagKind},
    overrides::Overrides,
};
use splat_campaign::file_batch as batch;
use splat_campaign::timeline;
use std::{
    collections::HashMap,
    fs,
    hash::Hash,
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

pub use owned::{OfCampaign, Owned, owned};

/// The kind of a plain note's Lookup item. No file holds this kind.
pub const NOTE_KIND: &str = "world_note";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    World,
    Session,
    Transcript,
}

#[derive(Debug)]
pub struct PlainNote {
    /// Relative to the campaign root, with forward slashes.
    pub path: String,
    pub name: String,
    pub role: Role,
    pub body: String,
    /// The exact file the row commands and the reader saw, including its properties.
    pub(crate) source_text: u64,
    /// A change to a session's front matter can change the labels used by links in other notes.
    pub(crate) session_front: Option<u64>,
    /// A World note's front matter, as Splat read it (`properties`). Other roles keep none.
    pub(crate) properties: Option<Arc<properties::Cached>>,
}

#[derive(Default)]
pub struct Scan {
    pub notes: Vec<PlainNote>,
    /// The campaign's images, found by an embed's path as Obsidian finds them (`Images::find`).
    pub images: Images,
}

/// The images under a campaign, read once per scan, so each embed is found by one look-up.
#[derive(Clone, Debug, Default)]
pub struct Images {
    /// A nested campaign's path from the vault root, with slashes on both ends.
    vault_prefix: Option<String>,
    /// Each image by its path from the campaign's folder, as the file system spells it
    /// (`Maps/Cellar/map.png`). Two paths that differ only in case are two images.
    exact: HashMap<String, PathBuf>,
    /// Each image under every lower-case tail of its path that starts at a folder edge
    /// (`maps/cellar/map.png`, `cellar/map.png`, `map.png`): a short link's matches.
    tails: HashMap<String, Vec<PathBuf>>,
    /// The lower-case names of the images in the vault's attachment folder when it is outside the
    /// campaign (`attach::vault_attachments`): an embed of one says why it does not show.
    outside: std::collections::HashSet<String>,
}

/// What an embed such as `![[Cellar/map.png]]` shows.
#[derive(Debug, PartialEq, Eq)]
pub enum ImageFound<'a> {
    Found(&'a Path),
    /// More than one image matches the embed: the file name and how many have it. Splat shows
    /// none of them, as no one image is the one the DM meant.
    Several(String, usize),
    /// No image of the campaign matches, but the vault's attachment folder outside the campaign
    /// holds one of the name (`Images::outside`): Splat shows only the campaign's images.
    Outside(String),
    Missing,
}

impl Images {
    /// `path` is the image's place under the campaign's folder, `file` the file itself.
    pub fn add(&mut self, path: &str, file: PathBuf) {
        let path = path.replace('\\', "/");
        self.add_tails(&path, &file);
        self.exact.insert(path, file);
    }

    /// An external sessions folder can supply a short link, but can never take the
    /// place of a campaign image with the same path.
    fn add_tails(&mut self, path: &str, file: &Path) {
        let lower = path.to_lowercase();
        let starts = std::iter::once(0).chain(lower.match_indices('/').map(|(at, _)| at + 1));
        for start in starts {
            self.tails
                .entry(lower[start..].to_owned())
                .or_default()
                .push(file.to_path_buf());
        }
    }

    /// A rooted vault link in a nested campaign names just that file, never a suffix.
    /// Otherwise take the path as written from the campaign's folder, else the one
    /// image whose path ends with the written words in any
    /// case. Two or more such images are a named state, never a silent pick.
    pub fn find(&self, target: &str) -> ImageFound<'_> {
        let target = target.trim().replace('\\', "/");
        if target.starts_with('/')
            && let Some(prefix) = &self.vault_prefix
        {
            return target
                .strip_prefix(prefix)
                .and_then(|path| self.exact.get(path))
                .map_or(ImageFound::Missing, |path| ImageFound::Found(path));
        }
        let wanted = target.trim_start_matches('/');
        if let Some(file) = self.exact.get(wanted) {
            return ImageFound::Found(file);
        }
        match self.tails.get(&wanted.to_lowercase()).map(Vec::as_slice) {
            None | Some([]) => {
                let name = wanted.rsplit('/').next().unwrap_or(wanted);
                if self.outside.contains(&name.to_lowercase()) {
                    ImageFound::Outside(name.to_owned())
                } else {
                    ImageFound::Missing
                }
            }
            Some([file]) => ImageFound::Found(file),
            Some(many) => {
                let name = wanted.rsplit('/').next().unwrap_or(wanted).to_owned();
                ImageFound::Several(name, many.len())
            }
        }
    }

    /// The image at `path` under the campaign's folder is gone: the one change `add` undoes.
    pub fn remove(&mut self, path: &str) {
        let path = path.replace('\\', "/");
        let Some(file) = self.exact.remove(&path) else {
            return;
        };
        let lower = path.to_lowercase();
        let starts = std::iter::once(0).chain(lower.match_indices('/').map(|(at, _)| at + 1));
        for start in starts {
            let tail = &lower[start..];
            if let Some(files) = self.tails.get_mut(tail) {
                files.retain(|other| *other != file);
                if files.is_empty() {
                    self.tails.remove(tail);
                }
            }
        }
    }

    /// An image file named `name` in the vault's attachment folder outside the campaign.
    pub fn add_outside(&mut self, name: &str) {
        self.outside.insert(name.to_lowercase());
    }

    #[cfg(test)]
    fn from_paths(paths: &[(&str, &str)]) -> Self {
        let mut images = Self::default();
        for (path, file) in paths {
            images.add(path, PathBuf::from(file));
        }
        images
    }
}

/// Whether a `![[…]]` embed's target is an image file, by its extension.
pub fn is_image(target: &str) -> bool {
    let file = target.rsplit('/').next().unwrap_or(target).to_lowercase();
    FORMATS
        .iter()
        .any(|extension| file.ends_with(&format!(".{extension}")))
}

/// What an image embed shows in place of the image when no one image is found: `name` writes
/// a file name or the target into the words (the Markdown rewrite escapes them). Every reader
/// of a note says this the same way: the saved rewrite and Lookup's live reader.
pub fn image_words(found: &ImageFound, target: &str, name: impl Fn(&str) -> String) -> String {
    match found {
        ImageFound::Several(file, count) => format!(
            "({} images are named {}. Write the folder in the link.)",
            match count {
                2 => "Two".to_owned(),
                3 => "Three".to_owned(),
                many => many.to_string(),
            },
            name(file)
        ),
        ImageFound::Outside(file) => format!(
            "(Image outside the campaign: {}. Move it into the campaign folder to show it here.)",
            name(file)
        ),
        ImageFound::Found(_) | ImageFound::Missing => {
            format!("(Image not found: {})", name(target))
        }
    }
}

/// Whether the scan reads the file or folder at `path`, and what it is: not a hidden name (a
/// vault's `.obsidian` and `.trash` hold Markdown that is nobody's world), not a symbolic link.
/// The rule `splat::content::walk_files` keeps for `walk`, which `scan_reaches` reads.
fn scanned(path: &Path) -> Option<fs::Metadata> {
    if hidden(path) {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    (!meta.file_type().is_symlink()).then_some(meta)
}

/// Whether `path`'s name is hidden (starts with `.`).
fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// Whether the scan of the campaign at `root` reads the images of `folder`, now or once it is
/// made: it is under `root`, and the scan enters each folder from `root` down to it
/// (`scanned`). A part not made yet is entered once made, as a folder of its own. So a folder
/// the scan does not reach is never where Splat saves an image (`attach::folder_for`).
pub fn scan_reaches(root: &Path, folder: &Path) -> bool {
    let Ok(inside) = folder.strip_prefix(root) else {
        return false;
    };
    let mut at = root.to_path_buf();
    for part in inside.components() {
        let std::path::Component::Normal(part) = part else {
            return false;
        };
        at.push(part);
        if hidden(&at) {
            return false;
        }
        if fs::symlink_metadata(&at).is_ok() && !scanned(&at).is_some_and(|meta| meta.is_dir()) {
            return false;
        }
    }
    true
}

fn walk(root: &Path, files: &mut Vec<PathBuf>) {
    let _ = splat::content::walk_files(root, &mut |file| files.extend(file));
}

/// What a note is for. The test is its role and not its folder, because a session folder can be
/// the campaign root, and a DM can keep world notes beside sessions.
fn role_of(relative: &str, front: Option<&str>, inside_sessions: Option<&Path>) -> Option<Role> {
    let has = |name: &str| front.is_some_and(|front| front.lines().any(|l| l.starts_with(name)));
    if has("splat_")
        || has("timeline_version:")
        || has("trackers_version:")
        || has(crate::sheet_writer::KEY)
        // Only the root ledger has this exact campaign-relative path.
        || splat_campaign::trackers::ledger::is_ledger(relative, front)
    {
        return None;
    }
    // Keep a broken session out of World, and recognise valid YAML spellings
    // such as a quoted key that the session editor also accepts.
    if has("session_id:")
        || front.is_some_and(|yaml| {
            yaml.contains("session_id") && sessions::parse_note(Path::new(""), yaml).is_some()
        })
    {
        return Some(Role::Session);
    }
    if let Some(inside) = inside_sessions
        && let Some(Component::Normal(first)) = inside.components().next()
        && (first == sessions::TEMPLATES || first == sessions::RECORDINGS)
    {
        return None;
    }
    Some(Role::World)
}

/// The best words of a recording, and the name to show them under.
fn transcript_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if let Some(stem) = name.strip_suffix(".marked.md") {
        return Some(format!("{stem}, transcript"));
    }
    let stem = name.strip_suffix(".transcript.md")?;
    (!path.with_file_name(format!("{stem}.marked.md")).exists())
        .then(|| format!("{stem}, transcript"))
}

fn timeline_at(path: &Path, sessions_folder: &Path) -> bool {
    path.parent() == Some(sessions_folder)
        && path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(timeline::FILE))
}

/// The plain note at `path` as a scan reads it: None for a file that is not one (an image, a
/// Splat file, a recording's other files). The one reading of a plain note, for the scan of the
/// campaign and for one changed file (`ContentIndex::followed`).
/// A scan skips non-notes before opening a file. A patch parses the bytes it already stamped.
pub(crate) fn plain_note(
    root: &Path,
    sessions_folder: &Path,
    path: &Path,
    before: Option<&ContentIndex>,
    read: impl FnOnce() -> Option<String>,
) -> Option<PlainNote> {
    let recordings = sessions_folder.join(sessions::RECORDINGS);
    if !splat::content::is_note_file(path) || timeline_at(path, sessions_folder) {
        return None;
    }
    // A recording leaves several files. Only one is worth reading.
    let transcript = if path.starts_with(&recordings) {
        Some(transcript_name(path)?)
    } else {
        None
    };
    let text = read()?;
    let source_text = crate::lookup::text_hash(&text);
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (front, body) =
        sessions::split_note(&text).map_or((None, text.as_str()), |(f, b)| (Some(f), b));
    let relative = indexed_path(root, path);
    let (name, role) = match transcript {
        Some(name) => (name, Role::Transcript),
        None => {
            let role = role_of(&relative, front, path.strip_prefix(sessions_folder).ok())?;
            let stem = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (stem, role)
        }
    };
    let path = relative;
    let properties = front.filter(|_| role == Role::World).map(|front| {
        let previous = before.and_then(|index| index.plain_properties(&path));
        properties::Cached::read(front, previous)
    });
    Some(PlainNote {
        path,
        name,
        role,
        body: body.to_owned(),
        source_text,
        session_front: front
            .filter(|_| role == Role::Session)
            .map(crate::lookup::text_hash),
        properties,
    })
}

/// The key a World reader or index uses for a note. Sessions outside the
/// campaign folder keep their absolute path.
pub fn indexed_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn scan(root: &Path, sessions_folder: &Path) -> Scan {
    scan_after(root, sessions_folder, None)
}

pub(crate) fn scan_after(
    root: &Path,
    sessions_folder: &Path,
    before: Option<&ContentIndex>,
) -> Scan {
    let mut scan = Scan::default();
    scan.images.vault_prefix = attach::vault_prefix(root);
    let mut files = Vec::new();
    walk(root, &mut files);
    // A session folder can be an absolute path outside the campaign.
    if !sessions_folder.starts_with(root) {
        walk(sessions_folder, &mut files);
    }
    // The vault's attachments outside the campaign: their names only, one folder, so an embed
    // of one says why it does not show.
    if let Some(folder) = attach::vault_attachments(root)
        && let Ok(entries) = fs::read_dir(folder)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let extension = name.rsplit_once('.').map(|(_, tail)| tail).unwrap_or("");
            if attach::shown_extension(extension).is_some()
                && entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                scan.images.add_outside(&name);
            }
        }
    }
    for path in files {
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if FORMATS.contains(&extension.as_str()) {
            if let Ok(place) = path.strip_prefix(root) {
                scan.images.add(&place.to_string_lossy(), path.clone());
            } else if let Ok(place) = path.strip_prefix(sessions_folder) {
                scan.images
                    .add_tails(&place.to_string_lossy().replace('\\', "/"), &path);
            }
            continue;
        }
        scan.notes
            .extend(plain_note(root, sessions_folder, &path, before, || {
                fs::read_to_string(&path).ok()
            }));
    }
    scan
}

/// Changes when a note is edited, so returning from Obsidian can refresh what Splat shows.
/// What one file looked like: its length and its last change. The content index keeps one for
/// each file it read, taken with the read (`lookup::FilesSeen`), and reads a file again when its
/// stamp moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    /// The modification time, at the precision the file system keeps.
    modified: Option<std::time::SystemTime>,
    /// On Unix, the file's inode and its change time (seconds and nanoseconds): a write to a
    /// new file and a rename over the old one (a sync tool's way) changes both, even when the
    /// length and the modification time stay. No byte of the file is read for a stamp.
    #[cfg(unix)]
    node: (u64, i64, i64),
}

impl Stamp {
    /// The file's stamp now; `None` when it cannot be read.
    pub fn of(path: &Path) -> Option<Self> {
        fs::metadata(path)
            .ok()
            .map(|meta| Self::from_metadata(&meta))
    }

    fn from_metadata(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        let node = {
            use std::os::unix::fs::MetadataExt;
            (meta.ino(), meta.ctime(), meta.ctime_nsec())
        };
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            node,
        }
    }
}

/// Each file under `root` whose change the content index must see, with its stamp: notes, run
/// files (`.json`) and images.
pub fn stamps(root: &Path, into: &mut HashMap<PathBuf, Stamp>) {
    let mut files = Vec::new();
    walk(root, &mut files);
    for path in files {
        // Images count too: an image that sync adds, moves or removes changes what a short
        // embed finds (`Images`).
        let counted = splat::content::is_note_file(&path)
            || path.extension().is_some_and(|e| {
                e == "json" || FORMATS.contains(&e.to_string_lossy().to_lowercase().as_str())
            });
        if counted && let Some(stamp) = Stamp::of(&path) {
            into.insert(path, stamp);
        }
    }
}

/// A note has no UUID. This one is stable for its path, and it never reaches a file.
pub fn note_id(path: &str) -> Uuid {
    stable_id(&format!("splat:world_note:{path}"))
}

pub fn note_entry(path: &str, name: &str, body: String) -> Entry {
    Entry::from(splat::content::EntryData {
        path: path.to_owned(),
        id: note_id(path),
        key: None,
        name: name.to_owned(),
        kind: NOTE_KIND.to_owned(),
        fields: Mapping::new().into(),
        body: body.into(),
        body_line: 1,
        inventory: Vec::new(),
        inventory_containers: Vec::new(),
        flags: Vec::new(),
    })
}

fn outside_code(body: &str, mut plain: impl FnMut(&str, &mut String)) -> String {
    outside_code_at(body, |part, _, output| plain(part, output))
}

/// `outside_code`, with each plain part's first byte in `body`.
fn outside_code_at(body: &str, mut plain: impl FnMut(&str, usize, &mut String)) -> String {
    let mut output = String::with_capacity(body.len());
    let mut fence = false;
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let start = at;
        at += line.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
            output.push_str(line);
            continue;
        }
        if fence {
            output.push_str(line);
            continue;
        }
        let mut part_start = start;
        for (index, part) in line.split('`').enumerate() {
            if index > 0 {
                output.push('`');
                part_start += 1;
            }
            if index % 2 == 0 {
                plain(part, part_start, &mut output);
            } else {
                output.push_str(part);
            }
            part_start += part.len();
        }
    }
    output
}

/// Wiki links as the reader sees them, with their byte offset and embed flag.
/// Code examples and comments must never create a connection or a prompt.
pub fn visible_links(text: &str) -> impl Iterator<Item = (usize, bool, String)> + '_ {
    let comments = crate::note_editor::comments::Commented::of(text);
    text.contains("[[")
        .then(|| crate::note_editor::parse(text))
        .into_iter()
        .flatten()
        .filter_map(move |(event, range)| {
            let embed = match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::WikiLink { .. },
                    ..
                }) => false,
                Event::Start(Tag::Image {
                    link_type: LinkType::WikiLink { .. },
                    ..
                }) => true,
                _ => return None,
            };
            if comments.holds(range.start) {
                return None;
            }
            let (_, _, target, _) = each_link(&text[range.clone()]).into_iter().next()?;
            Some((range.start, embed, target))
        })
}

/// Every `[[link]]` in a text, as (is an embed, target, words).
pub fn each_link(text: &str) -> Vec<(std::ops::Range<usize>, bool, String, Option<String>)> {
    splat::content::uses::link_spans(text, "[[")
        .filter_map(|(range, inner)| {
            let embed = text[..range.start].ends_with('!');
            let inside = splat::content::links::Inside::of(inner);
            let target = inside.target.trim();
            if target.is_empty() || target.contains('\n') {
                return None;
            }
            let start = range.start - usize::from(embed);
            let words = inside.label.map(|words| words.trim().to_owned());
            Some((start..range.end, embed, target.to_owned(), words))
        })
        .collect()
}

/// The first image the note `body` shows, as the reader parses it (`note_editor::parse`): an
/// embed (`![[ana.png]]`) or a Markdown image (`![Ana](ana.png)`), never one in code or in a
/// comment (`%% … %%`), and only a local file (no address with a scheme). The target is the
/// image's name as written: only the campaign's image index resolves it (`world::Images`), so
/// no path outside the campaign is read. A party member's portrait (`ContentIndex::portrait`).
pub fn first_image(body: &str) -> Option<String> {
    let comments = crate::note_editor::comments::comments(body);
    crate::note_editor::parse(body)
        .into_iter()
        .find_map(|(event, range)| {
            let Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) = event
            else {
                return None;
            };
            if comments
                .iter()
                .any(|comment| comment.start <= range.start && range.start < comment.end)
            {
                return None;
            }
            let target = match link_type {
                LinkType::WikiLink { .. } => dest_url.to_string(),
                _ if dest_url.contains(':') => return None,
                _ => splat::content::links::percent_decoded(&dest_url)
                    .unwrap_or_else(|| dest_url.to_string()),
            };
            is_image(&target).then_some(target)
        })
}

/// The file or note each link in a body names, in lower case, without its heading.
pub fn links_in(body: &str) -> Vec<String> {
    if !body.contains("[[") {
        return Vec::new();
    }
    let mut links = Vec::new();
    outside_code(body, |part, _| {
        for (_, _, target, _) in each_link(part) {
            // A Timeline event's link names no note (`LinkText::event`).
            if splat::content::links::LinkText::of(&target)
                .event()
                .is_some()
            {
                continue;
            }
            let name = target.split('#').next().unwrap_or("").trim().to_lowercase();
            if !name.is_empty() {
                links.push(name);
            }
        }
    });
    links
}

/// Redirect explicit links when their named dependency is copied. Keep their display words.
pub(crate) fn redirect_links(text: &str, target_id: impl Fn(&str) -> Option<Uuid>) -> String {
    outside_code(text, |part, output| {
        let mut copied = 0;
        for (range, embed, target, words) in each_link(part) {
            output.push_str(&part[copied..range.start]);
            let (name, heading) = target
                .split_once('#')
                .map_or((target.as_str(), String::new()), |(name, heading)| {
                    (name, format!("#{heading}"))
                });
            if !embed && let Some(new_id) = target_id(name) {
                output.push_str(&format!(
                    "[[{new_id}{heading}|{}]]",
                    words.as_deref().unwrap_or(&target)
                ));
            } else {
                output.push_str(&part[range.clone()]);
            }
            copied = range.end;
        }
        output.push_str(&part[copied..]);
    })
}

/// Rename note links and embeds outside code. Keep headings, blocks, aliases, and unrelated
/// words. `link_rename` is its one caller that writes.
pub fn rename_note_links(text: &str, old: &str, new: &str) -> (String, usize) {
    let (front, body) = crate::session_notes::split_note(text).unwrap_or(("", text));
    let (after, count) = rename_links_in_words(body, old, new);
    (format!("{front}{after}"), count)
}

/// `rename_note_links` of `words` whole, with no front matter split off.
pub fn rename_links_in_words(words: &str, old: &str, new: &str) -> (String, usize) {
    rename_links_with(words, |name| {
        name.eq_ignore_ascii_case(old).then(|| new.to_owned())
    })
}

/// `words` with each `[[link]]` and `![[embed]]` outside code whose name part (`name` in
/// `[[name#heading|words]]`) `new_name` gives a new name for: its heading, words and embed mark
/// stay. With how many changed.
pub fn rename_links_with(
    words: &str,
    mut new_name: impl FnMut(&str) -> Option<String>,
) -> (String, usize) {
    let mut count = 0;
    let after = outside_code(words, |part, output| {
        let mut copied = 0;
        for (range, embed, target, words) in each_link(part) {
            output.push_str(&part[copied..range.start]);
            let (name, heading) = target
                .split_once('#')
                .map_or((target.as_str(), String::new()), |(name, heading)| {
                    (name, format!("#{heading}"))
                });
            // A Timeline event's link names no note (`LinkText::event`): it keeps its name.
            let event = splat::content::links::LinkText::of(&target)
                .event()
                .is_some();
            match (!event).then(|| new_name(name)).flatten() {
                // An embed stays one: its `!` is in the link's range. A table's `\|` stays.
                Some(new) => {
                    let written = part[range.clone()].trim_start_matches('!');
                    let bar =
                        splat::content::links::Inside::of(&written[2..written.len() - 2]).bar();
                    output.push_str(&format!(
                        "{}[[{new}{heading}{}]]",
                        if embed { "!" } else { "" },
                        words.map_or(String::new(), |words| format!("{bar}{words}"))
                    ));
                    count += 1;
                }
                None => output.push_str(&part[range.clone()]),
            }
            copied = range.end;
        }
        output.push_str(&part[copied..]);
    });
    (after, count)
}

/// Obsidian's links, written as links the Markdown reader understands.
pub fn with_links(body: &str, images: &Images) -> String {
    with_named_links(body, images, &HashMap::new())
}

/// The words a link with no words of its own shows: a session note's name as the Sessions page
/// gives it (`Session 1: The Crossing`, from `names`, `ContentIndex::session_names`), else its
/// heading or its target. A link to a heading of a session shows that heading.
pub fn link_words(target: &str, names: &HashMap<String, String>) -> String {
    // By the whole link, folder and all: `[[Notes/Session 1]]` is not the session's
    // `Sessions/Session 1`, and a bare stem is in `names` only when one note has it.
    if !target.contains('#') {
        let link = target.trim_start_matches('/').to_lowercase();
        if let Some(name) = names.get(link.trim_end_matches(".md")) {
            return name.clone();
        }
    }
    target
        .rsplit('#')
        .next()
        .unwrap_or(target)
        .trim_start_matches('^')
        .to_owned()
}

/// `text` with each `[[link]]` as its words (`link_words`), for a line that shows a link as
/// plain text, such as the stamp beside `Add to Log`'s field.
pub(crate) fn plain_named_links(text: &str, names: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (range, _, target, words) in each_link(text) {
        out.push_str(&text[copied..range.start]);
        copied = range.end;
        out.push_str(&words.unwrap_or_else(|| link_words(&target, names)));
    }
    out.push_str(&text[copied..]);
    out
}

/// `with_links`, where a link to a session note shows the session's name (`link_words`).
pub fn with_named_links(body: &str, images: &Images, names: &HashMap<String, String>) -> String {
    with_named_links_recorded(body, images, names, |_| NOTE_LINK).0
}

/// `with_named_links`, with each embed of a note (`![[Note]]`, `![[Note#Heading]]`: not an
/// image) kept as written: the words the index keeps for a note, where a reader finds an embed
/// by its words and draws the note's (`lookup::embed`), and the parse draws one it does not show
/// as a link (`ContentIndex::wiki_link`).
pub fn with_named_links_keeping_embeds(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
) -> String {
    rewrite_links(body, images, names, |_| NOTE_LINK, true).0
}

/// The `[[links]]` that the rewrite writes as Markdown links, by their bytes in `body`: those
/// the one parse of the words finds (`note_editor::parse`), so every view reads a note's blocks
/// as the note editor and Obsidian read them (issue 994). A `|` the parse reads as a table cell's
/// bar makes no link, so the rewrite never takes one away; code holds no link. A link whose `|`
/// keeps its line from being a table's head (the line before a delimiter row) stays as it is
/// too: without that `|` the line could become one. The Reader draws a link left as it is where
/// the parse finds it (`ContentIndex::wiki_link`). So the rewrite changes no block.
fn rewritten_links(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut tables = 0_usize;
    for (event, range) in crate::note_editor::parse(body) {
        match event {
            Event::Start(Tag::Table(_)) => tables += 1,
            Event::End(TagEnd::Table) => tables = tables.saturating_sub(1),
            Event::Start(
                Tag::Link {
                    link_type: LinkType::WikiLink { has_pothole },
                    ..
                }
                | Tag::Image {
                    link_type: LinkType::WikiLink { has_pothole },
                    ..
                },
            ) => {
                if has_pothole && tables == 0 && before_delimiter_row(body, range.end) {
                    continue;
                }
                // An embed's bytes start at its `!`.
                let start = if body[..range.start].ends_with('!')
                    && matches!(event, Event::Start(Tag::Image { .. }))
                    && !body[range.clone()].starts_with('!')
                {
                    range.start - 1
                } else {
                    range.start
                };
                found.push(start..range.end);
            }
            _ => {}
        }
    }
    found
}

/// Whether the line after the one that holds byte `at` of `body` reads as a table's delimiter
/// row: bars, dashes, colons and blanks, with a dash.
fn before_delimiter_row(body: &str, at: usize) -> bool {
    let Some(end) = body[at..].find('\n') else {
        return false;
    };
    let next = body[at + end + 1..].split('\n').next().unwrap_or("").trim();
    next.contains('-')
        && next
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

/// Tests: outside the recorded replacements, every byte of `text` is `source`'s, in order, and
/// the replacements are in order and do not overlap.
#[cfg(test)]
pub(crate) fn assert_records_line_up(
    source: &str,
    text: &str,
    replaced: &[(std::ops::Range<usize>, usize)],
) {
    let (mut from, mut made) = (0, 0);
    for (range, len) in replaced {
        assert!(
            range.start >= from,
            "the replacements are in order: {replaced:?}"
        );
        let same = range.start - from;
        assert_eq!(
            &source[from..range.start],
            &text[made..made + same],
            "the bytes before {range:?} are copied as they are"
        );
        made += same + len;
        from = range.end;
    }
    assert_eq!(
        &source[from..],
        &text[made..],
        "the bytes after the last replacement"
    );
}

/// `with_named_links`, with each replacement it made, in order: the source bytes of the
/// `[[link]]` and the length of what took their place. `prefix` gives a note link's prefix by its
/// target (the Reader marks a link to nothing). Every byte outside a replacement is copied as it
/// is, so the two texts' bytes line up through the replacements alone.
pub fn with_named_links_recorded(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
    prefix: impl Fn(&str) -> &'static str,
) -> (String, Vec<(std::ops::Range<usize>, usize)>) {
    rewrite_links(body, images, names, prefix, false)
}

/// The one rewrite of a body's `[[links]]` (`with_named_links_recorded`); with `keep_embeds`,
/// an embed of a note is kept as written (`with_named_links_keeping_embeds`).
fn rewrite_links(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
    prefix: impl Fn(&str) -> &'static str,
    keep_embeds: bool,
) -> (String, Vec<(std::ops::Range<usize>, usize)>) {
    let mut replaced = Vec::new();
    let mut output = String::with_capacity(body.len());
    let mut copied = 0;
    for source in rewritten_links(body) {
        let Some((_, embed, target, words)) = each_link(&body[source.clone()]).into_iter().next()
        else {
            continue;
        };
        if keep_embeds && embed && !is_image(&target) {
            continue;
        }
        output.push_str(&body[copied..source.start]);
        copied = source.end;
        let made = output.len();
        if embed && is_image(&target) {
            // Plain words: a target's own Markdown makes no link or figure in the message, so
            // the one rewrite stays one control at most.
            let plain = |words: &str| -> String {
                words
                    .chars()
                    .flat_map(|c| {
                        c.is_ascii_punctuation()
                            .then_some('\\')
                            .into_iter()
                            .chain([c])
                    })
                    .collect()
            };
            match images.find(&target) {
                ImageFound::Found(path) => {
                    output.push_str(&format!("[image](<{FILE_LINK}{}>)", path.display()));
                }
                found => output.push_str(&image_words(&found, &target, plain)),
            }
            replaced.push((source, output.len() - made));
            continue;
        }
        let words = words.unwrap_or_else(|| link_words(&target, names));
        let shown = words.replace('[', "\\[").replace(']', "\\]");
        let target = target.replace(['<', '>'], "");
        let tail = format!("](<{}{target}>)", prefix(&target));
        output.push_str(&format!("[{shown}{tail}"));
        // The link's words, when written in it, are copied as they are: only its syntax is
        // replaced, and each escaped bracket is one byte put in.
        match body[source.clone()]
            .rfind(words.as_str())
            .filter(|_| !words.is_empty())
        {
            Some(at) => {
                let label = source.start + at..source.start + at + words.len();
                replaced.push((source.start..label.start, 1));
                for (at, letter) in words.char_indices() {
                    if matches!(letter, '[' | ']') {
                        let at = label.start + at;
                        replaced.push((at..at, 1));
                    }
                }
                replaced.push((label.end..source.end, tail.len()));
            }
            None => replaced.push((source, output.len() - made)),
        }
    }
    output.push_str(&body[copied..]);
    (output, replaced)
}

/// Each heading's words, as the reader shows them.
pub fn headings(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut heading: Option<String> = None;
    for (event, _) in crate::note_editor::parse(body) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => found.extend(heading.take()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = &mut heading {
                    heading.push_str(&text);
                }
            }
            _ => {}
        }
    }
    found.retain(|text| !text.trim().is_empty());
    found
}

// --- World entries.

fn world_field<'a>(entry: &'a Entry, name: &str) -> Option<&'a Value> {
    let world = entry.fields.get("splat_world")?;
    match name {
        "tags" => entry.fields.get("tags").or_else(|| entry.fields.get("tag")),
        "aliases" => world.get(name).or_else(|| entry.fields.get("alias")),
        _ => world.get(name),
    }
}

/// An empty optional value offers a first edit. Other changes keep its source bytes.
fn reader_field<'a>(entry: &'a Entry, key: &str) -> Option<&'a Value> {
    world_field(entry, key).filter(|value| !empty_optional(value))
}

/// Which group a Part of value names. Two spellings of one link (an alias, a folder path, a
/// different case) are one group.
#[derive(PartialEq)]
enum GroupKey {
    /// The entry the value resolves to.
    Found(usize),
    /// A link that resolves to no single entry: its target as Obsidian reads it.
    Link(String),
    /// Any other value, compared as written.
    Text(Value),
}

fn group_key(index: &ContentIndex, value: &Value) -> GroupKey {
    if let Some(at) = index.world_value_target(value) {
        return GroupKey::Found(at);
    }
    value
        .as_str()
        .or_else(|| value.get("link").and_then(Value::as_str))
        .and_then(|raw| raw.trim().strip_prefix("[[")?.strip_suffix("]]"))
        .and_then(|link| link.split(['|', '#']).next())
        .map_or_else(
            || GroupKey::Text(value.clone()),
            |target| GroupKey::Link(target.trim().trim_end_matches(".md").to_lowercase()),
        )
}

/// Each group's key, found once per list: a link to no note can scan the whole catalogue.
fn group_keys(index: &ContentIndex, groups: &[Value]) -> Vec<GroupKey> {
    groups.iter().map(|group| group_key(index, group)).collect()
}

/// True when `groups` has a value that names the same group as `group`.
#[cfg(test)]
fn has_group(index: &ContentIndex, groups: &[Value], group: &Value) -> bool {
    group_keys(index, groups).contains(&group_key(index, group))
}

/// The disk list with only the groups that changed from `before` to `after` added or removed.
/// Groups added outside Splat stay. Groups compare by target, so a link Obsidian respelled is
/// still the same group, and an unchanged group keeps its disk spelling. The Read picker and
/// Edit's Overwrite both use this.
fn merge_groups(
    index: &ContentIndex,
    before: &[Value],
    after: &[Value],
    disk: &[Value],
) -> Vec<Value> {
    let before = group_keys(index, before);
    let after_keys = group_keys(index, after);
    let (mut groups, mut keys): (Vec<_>, Vec<_>) = disk
        .iter()
        .zip(group_keys(index, disk))
        .filter(|(_, key)| !before.contains(key) || after_keys.contains(key))
        .map(|(group, key)| (group.clone(), key))
        .unzip();
    for (group, key) in after.iter().zip(after_keys) {
        if !before.contains(&key) && !keys.contains(&key) {
            groups.push(group.clone());
            keys.push(key);
        }
    }
    groups
}

/// The state part of a missing link, in `Small` after the name.
const NOT_FOUND: &str = " · Not found";

/// The words of a place link that matches more than one note.
fn place_choices_words(name: &str, count: usize) -> String {
    format!("{name} · {count} matches")
}

fn empty_optional(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty())
}

fn reference(value: &Value) -> Option<Reference> {
    serde_yaml_ng::from_value::<EntryRef>(value.clone())
        .ok()?
        .reference()
        .ok()
}

/// The entry's type, read through `WorldType`: `NPC` and `npc` in two files are one type.
/// The only reader of the type field; the file keeps its words as the DM wrote them.
pub fn world_type(entry: &Entry) -> WorldType {
    WorldType::from_words(
        world_field(entry, "type")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )
}

/// A World note's facts for the World list's filter: its type (none for a plain note or a
/// note with no type), its status and its tags, each in one spelling (`fact_word`), so the
/// filter counts, chooses and matches `Missing` and `missing ` as one value.
pub fn facets(entry: &Entry) -> splat::content::creature_filter::Facets {
    use splat::content::creature_filter::{Facet, Facets};
    let kind = (entry.kind == "world")
        .then(|| world_type(entry))
        .filter(|kind| !kind.is_none())
        .map(|kind| (Facet::WorldType, type_label(&kind)));
    let status = fact_word(status(entry)).map(|status| (Facet::WorldStatus, status));
    Facets::from_values(
        kind.into_iter().chain(status).chain(
            properties::tags(&entry.fields)
                .into_iter()
                .filter_map(fact_word)
                .map(|tag| (Facet::WorldTag, tag)),
        ),
    )
}

/// A World fact's words in the one spelling the filter shows: the type's normal form
/// (`WorldType::from_words`: trimmed, single spaces, lower case) as a type is labelled
/// (`type_label`). None for no words.
fn fact_word(words: &str) -> Option<String> {
    let normal = WorldType::from_words(words);
    (!normal.is_none()).then(|| type_label(&normal))
}

pub fn status(entry: &Entry) -> &str {
    world_field(entry, "status")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// A World note's aliases, or another entry's top-level `aliases` (round 28 row 144: a renamed
/// built-in keeps its old name). One reader for both: `formats::aliases`.
pub fn aliases(entry: &Entry) -> Vec<&str> {
    splat::content::formats::aliases(entry)
}

/// What this entry belongs to, as its file wrote each group.
pub fn part_of(entry: &Entry) -> Vec<&Value> {
    world_field(entry, "part_of")
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .collect()
}

/// An event's date, as its file wrote it: `120 years ago`.
pub fn when(entry: &Entry) -> Option<&str> {
    world_field(entry, "when")
        .and_then(Value::as_str)
        .filter(|words| !words.trim().is_empty())
}

pub fn until(entry: &Entry) -> Option<&str> {
    world_field(entry, "until")
        .and_then(Value::as_str)
        .filter(|words| !words.trim().is_empty())
}

/// How long before Day 1 a date is, in minutes of the campaign clock. A date counts from
/// Day 1, so it does not move as the campaign runs.
pub fn ago(date: &str) -> Option<u64> {
    let date = date.trim().to_lowercase();
    let date = date.strip_prefix("about ").unwrap_or(&date);
    timeline::read_duration(date.strip_suffix(" ago")?.trim())
}

fn date_warning(entry: &Entry) -> Option<String> {
    if world_type(entry) != WorldType::EVENT {
        return None;
    }
    let end = until(entry)?;
    let Some(start) = when(entry) else {
        return Some("Add When to show this event in History.".into());
    };
    (ago(end)? > ago(start)?).then(|| "Until is earlier than When. Check the event dates.".into())
}

/// An event's date and its end, for a list: `120 to 90 years ago`.
pub fn date_words(entry: &Entry) -> Option<String> {
    let when = when(entry)?.trim();
    let Some(until) = until(entry).map(str::trim) else {
        return Some(when.to_owned());
    };
    // The same unit is said once.
    let short = when
        .strip_suffix(" ago")
        .and_then(|start| start.rsplit_once(' '))
        .filter(|(_, unit)| until.ends_with(&format!(" {unit} ago")))
        .map(|(number, _)| number);
    Some(match short {
        Some(number) => format!("{number} to {until}"),
        None => format!("{when} to {until}"),
    })
}

/// Any entry with a stat block can join a fight. An NPC can choose one when it does.
pub fn fights(entry: &Entry) -> bool {
    world_type(entry)
        .definition()
        .is_some_and(|definition| definition.suggests("creature"))
        || world_field(entry, "creature").is_some_and(|v| !v.is_null())
}

/// A fight that nobody planned: what a reader's or a scene's `Start fight` asks the app for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFight {
    /// The NPC's or the creature's name, for the encounter `Fight with <name>`.
    pub name: String,
    /// The stat block that joins: the creature itself, or the NPC's. An NPC with none joins
    /// through the run's form for a creature made up at the table.
    pub creature: Option<Uuid>,
    /// The name is an NPC's, which its stat block's row takes.
    pub npc: bool,
}

impl StartFight {
    /// A reader can add immediately only when the stat block is known.
    /// Otherwise the NPC needs the join form before anything changes.
    pub fn addition(&self, entry: Uuid) -> Option<AddToFight> {
        Some(AddToFight {
            entry,
            stat_block: self.creature?,
            npc: self.npc,
        })
    }
}

/// Whether a Lookup item is a World entry: a world note, or a note of kind `world`.
pub fn is_world(item: &Item) -> bool {
    item.entry.kind == "world" || item.is_world_note()
}

/// Whether `Add to Log` can add a line to this entry's Log: a World entry of the campaign,
/// as Edit can change it. A package's entry has no action: its Log would belong to every
/// campaign that uses the package.
pub fn takes_log(item: &Item, index: &ContentIndex) -> bool {
    edit::editable(item, index)
}

/// A creature or an NPC that a fight can start with. A party member's copy is neither.
pub fn start_fight(item: &Item, index: &ContentIndex) -> Option<StartFight> {
    let entry = &item.entry;
    if is_world(item) {
        if !fights(entry) {
            return None;
        }
        return Some(StartFight {
            name: entry.name.clone(),
            creature: index
                .world_target(entry, "creature")
                .filter(|at| index.items[*at].entry.kind == "creature")
                .map(|at| index.items[at].entry.id),
            npc: true,
        });
    }
    (entry.kind == "creature"
        && index.usable_in_play(item)
        && crate::lookup::entry_origin(Some(entry), item.is_private())
            != crate::lookup::Origin::Sheet)
        .then(|| StartFight {
            name: entry.name.clone(),
            creature: Some(entry.id),
            npc: false,
        })
}

pub fn link_name(value: &Value, fallback: &str) -> String {
    value
        .as_str()
        .or_else(|| value.get("link").and_then(Value::as_str))
        .map(|link| {
            link.trim_matches(['[', ']'])
                .split('|')
                .next_back()
                .unwrap_or(link)
                .to_owned()
        })
        .unwrap_or_else(|| fallback.to_owned())
}

fn creature(entry: &Entry) -> Option<Reference> {
    reference(world_field(entry, "creature")?)
}

/// The type a new or changed World note is written with. Only `from_words` and the named types
/// make one, so the words the DM types (`NPC`, ` Faction `) become the stored form (`npc`,
/// `faction`) on every path that writes a type.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(from = "String")]
pub struct WorldType(std::borrow::Cow<'static, str>);

impl From<String> for WorldType {
    fn from(words: String) -> Self {
        Self::from_words(&words)
    }
}

/// Built-in choices in World and the note editor. Other types keep their own words.
/// All types can carry the common fields (place, group and status). The extra
/// suggestions give the reader its empty controls without hiding hand-written fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldDefinition {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub command: &'static str,
    pub prompt: &'static str,
    extra_fields: &'static [&'static str],
    default_status: Option<&'static str>,
    sections: &'static str,
}

impl WorldDefinition {
    pub const fn kind(&self) -> WorldType {
        WorldType(std::borrow::Cow::Borrowed(self.key))
    }

    pub fn suggests(&self, key: &str) -> bool {
        Self::common(key) || self.extra_fields.contains(&key)
    }

    fn common(key: &str) -> bool {
        matches!(
            key,
            "in" | "part_of"
                | "status"
                | "tags"
                | "aliases"
                | "image"
                | "visibility"
                | "relationships"
        )
    }
}

macro_rules! world_types {
    ($($id:ident: $key:literal, $label:literal, $description:literal, $prompt:literal,
        $extra:expr, $status:expr, $sections:expr;)+) => {
        impl WorldType {
            $(pub const $id: Self = WorldDefinition::$id.kind();)+
        }
        impl WorldDefinition {
            $(pub const $id: Self = Self {
                key: $key, label: $label, description: $description,
                command: concat!("Create ", $label), prompt: $prompt,
                extra_fields: $extra, default_status: $status, sections: $sections,
            };)+
        }
        pub const BUILTINS: &[WorldDefinition] = &[$(WorldDefinition::$id,)+];
    };
}

world_types! {
    NPC: "npc", "NPC", "A person you play", "NPC name",
        &["home", "creature", "occupation", "species", "pronouns", "disposition", "role"],
        Some("alive"), sections::NPC;
    LOCATION: "location", "location", "A place", "Location name",
        &["category", "controlled_by", "population", "government", "environment", "connected_locations"],
        None, sections::LOCATION;
    ORGANIZATION: "organization", "organization", "A group or guild", "Organization name",
        &["home", "category", "leader", "disposition", "allies", "rivals", "territory"],
        None, sections::ORGANIZATION;
    EVENT: "event", "event", "World history", "Event name",
        &["when", "until", "category", "participants", "caused_by", "related_storyline", "outcome"],
        None, sections::EVENT;
    STORYLINE: "storyline", "storyline", "A lead or goal", "Storyline title",
        &["category", "priority", "quest_giver", "involved_parties", "relevant_locations",
          "parent_storyline", "reward"], Some("lead"), stories::TEMPLATE;
}

impl WorldType {
    /// A note with no type: it keeps no front matter.
    pub const NONE: Self = Self(std::borrow::Cow::Borrowed(""));

    pub fn definition(&self) -> Option<&'static WorldDefinition> {
        BUILTINS
            .iter()
            .find(|definition| definition.key == self.as_str())
    }

    /// Only the built-in sections, with no words added or headings changed.
    pub fn has_starter_sections(&self, body: &str) -> bool {
        self.definition()
            .is_some_and(|kind| body.trim() == kind.sections.trim())
    }

    /// The type the DM typed: trimmed, in lower case, with single spaces between its words.
    pub fn from_words(words: &str) -> Self {
        let words = words
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        Self(words.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A plain note's: no type.
    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }
}

/// A world entry's type, as a heading and a list say it.
pub fn type_group(kind: &WorldType) -> String {
    match kind.as_str() {
        "npc" => "NPCs".into(),
        "location" => "Locations".into(),
        // These have no plural.
        "lore" | "history" | "news" | "equipment" | "gear" => type_label(kind),
        _ => {
            let label = type_label(kind);
            if label.ends_with('y')
                && !label
                    .chars()
                    .rev()
                    .nth(1)
                    .is_some_and(|c| "aeiou".contains(c))
            {
                format!("{}ies", label.trim_end_matches('y'))
            } else if label.ends_with('s') {
                format!("{label}es")
            } else {
                format!("{label}s")
            }
        }
    }
}

pub fn type_label(kind: &WorldType) -> String {
    match kind.as_str() {
        "npc" => "NPC".to_owned(),
        "" => "World note".to_owned(),
        other => style::human_label(other),
    }
}

/// The template available at the last load, before a note opens for editing.
pub fn uses_template(index: &ContentIndex, kind: &WorldType) -> bool {
    campaign_template(index, kind).is_some()
}

fn campaign_template<'a>(index: &'a ContentIndex, kind: &WorldType) -> Option<&'a str> {
    if kind.is_none() {
        return None;
    }
    index
        .world_lists()
        .templates
        .get(&type_label(kind).to_ascii_lowercase())
        .map(String::as_str)
}

/// Preview the same template choice as `typed_text` without reading files on each key.
/// Saving still reads the current template, including changes made outside Splat.
pub fn template_hint(index: &ContentIndex, kind: &WorldType) -> Option<String> {
    if let Some(name) = campaign_template(index, kind) {
        Some(format!("Template · {name}"))
    } else {
        kind.definition()
            .map(|_| format!("Built-in {} headings", type_label(kind)))
    }
}

/// The fields every new world entry starts with.
fn entry_fields(
    id: Uuid,
    name: &str,
    kind: &WorldType,
    existing: &properties::Properties,
) -> Vec<(&'static str, Value)> {
    let mut fields = vec![
        ("splat_schema", 2.into()),
        ("splat_id", id.to_string().into()),
        ("splat_kind", "world".into()),
        ("splat_name", name.into()),
        ("splat_type", kind.as_str().into()),
    ];
    if let Some(definition) = kind.definition() {
        // A template or a plain note can already set any of these, even to a blank value.
        let mut set_default = |property: &'static str, value| {
            if !matches!(existing, properties::Properties::Read(map) if map.contains_key(property))
            {
                fields.push((property, value));
            }
        };
        if let Some(status) = definition.default_status {
            set_default("splat_status", status.into());
        }
        for (key, property) in [("when", "splat_when"), ("until", "splat_until")] {
            if definition.suggests(key) {
                set_default(property, Value::Null);
            }
        }
    }
    fields
}

/// Use the campaign's template for the type (such as `NPC.md`) when present.
/// Otherwise start with the title and the type's suggested sections.
fn typed_text(
    campaign: &Campaign,
    id: Uuid,
    name: &str,
    kind: &WorldType,
    has_details: bool,
) -> Result<String, String> {
    use crate::note_template::{fill_world, named, note_from};
    // The session folder as the index finds it (`ContentIndex::load`).
    let folder =
        sessions::folder(campaign).unwrap_or_else(|_| campaign.path.join(sessions::DEFAULT_FOLDER));
    let template = named(&folder, &type_label(kind));
    let Some(template) = template else {
        return Ok(format!(
            "{}\n{}{}",
            frontmatter(id, name, kind)?,
            new_body(name),
            kind.definition()
                .filter(|_| !(has_details && *kind == WorldType::NPC))
                .map_or("", |definition| definition.sections)
        ));
    };
    let stamp = crate::hermetic::local_stamp();
    let mut filled = fill_world(template.body?, name, &stamp);
    let (front, body) = sessions::split_note(&filled).unwrap_or(("", &filled));
    let properties = properties::Properties::read(Some(front));
    let titled = body
        .trim_start_matches(['\r', '\n'])
        .lines()
        .next()
        .and_then(|line| line.trim_end().strip_prefix("# "))
        .is_some_and(|title| title.trim().eq_ignore_ascii_case(name));
    if !titled {
        let at = front.len();
        filled.insert_str(at, &format!("# {name}\n\n"));
    }
    let fields: Mapping = entry_fields(id, name, kind, &properties)
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect();
    note_from(&filled, &fields, &template.name)
}

fn frontmatter(id: Uuid, name: &str, kind: &WorldType) -> Result<String, String> {
    let fields: Mapping = entry_fields(id, name, kind, &properties::Properties::None)
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect();
    let yaml = serde_yaml_ng::to_string(&fields).map_err(|e| e.to_string())?;
    Ok(format!("---\n{yaml}---\n"))
}

/// A new World entry from a name typed at the table. Nothing else is required.
#[cfg(any(test, feature = "test-support"))]
pub fn create_entry(campaign: &Campaign, name: &str, kind: &WorldType) -> Result<Uuid, String> {
    create_made(campaign, name, kind, "").map(|made| made.id)
}

/// A link on a world note that the DM must fix: its note is missing, or it waits for a choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkProblem {
    PlaceNotFound,
    HomeNotFound,
    /// The place link matches this many notes, and waits for the DM to choose one.
    PlaceMatches(usize),
    StatBlockNotFound,
    GroupNotFound,
    RelationshipNotFound(&'static str),
    /// The place's `In` chain leads back to this note.
    PlaceLoop,
}

impl std::fmt::Display for LinkProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HomeNotFound => f.write_str("Home base not found"),
            Self::PlaceNotFound => f.write_str("Place not found"),
            Self::PlaceMatches(count) => write!(f, "Place has {count} matches"),
            Self::StatBlockNotFound => f.write_str("Stat block not found"),
            Self::GroupNotFound => f.write_str("Group not found"),
            Self::RelationshipNotFound(label) => write!(f, "{label} link not found"),
            Self::PlaceLoop => f.write_str("Place loop"),
        }
    }
}

/// A list row's words for the links that need fixing. One problem names itself. Several are
/// `broken links` only when every target is missing; a place that waits for a choice, or one in a
/// loop, is not broken.
pub fn link_problem_words(problems: &[LinkProblem]) -> String {
    match problems {
        [one] => one.to_string(),
        many if many.iter().any(|problem| {
            matches!(
                problem,
                LinkProblem::PlaceMatches(_) | LinkProblem::PlaceLoop
            )
        }) =>
        {
            design::count(many.len(), "link needs fixing", "links need fixing")
        }
        many => design::count(many.len(), "broken link", "broken links"),
    }
}

/// The file's own name, when a World note's name is not its file's name (a rename in Obsidian
/// or in the note's heading). The reader shows the warning with its two repairs; the list row
/// and the header count show it too (FI2). A duplicate has its own repair first.
pub(crate) fn renamed_file(item: &Item, index: &ContentIndex) -> Option<String> {
    if item.entry.kind != "world" || index.duplicate_world.contains_key(&item.entry.path) {
        return None;
    }
    let stem = Path::new(&item.entry.path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    (stem != item.entry.name).then(|| stem.into_owned())
}

/// A World note's fault, as its list row says it and the header counts it: the first that
/// holds, in this order. Every kind is a warning (one fault, one tone); a note that cannot be
/// read at all is the header's error count, not one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteFault {
    /// Two files claim the note's identity.
    Duplicate,
    /// Values that could not be read, with their count.
    Unread(usize),
    /// Roll tables with faults, with their count.
    Tables(usize),
    /// Links that need fixing.
    Links(Vec<LinkProblem>),
    /// The note's name is not its file's name (FI2). The reader's warning names both. The
    /// file's name only while another note has the same name: then it tells the rows apart,
    /// as a same-name row's file name does.
    Renamed(Option<String>),
}

impl NoteFault {
    fn of(at: usize, index: &ContentIndex) -> Option<Self> {
        let item = &index.items[at];
        let entry = &item.entry;
        let problems = broken_links(item, index);
        let tables = crate::roll_table::fault_count(&entry.body);
        if index.duplicate_world.contains_key(&entry.path) {
            Some(Self::Duplicate)
        } else if !entry.flags.is_empty() {
            Some(Self::Unread(entry.flags.len()))
        } else if tables > 0 {
            Some(Self::Tables(tables))
        } else if !problems.is_empty() {
            Some(Self::Links(problems))
        } else {
            renamed_file(item, index)
                .map(|stem| Self::Renamed(index.shares_name(at).then(|| format!("{stem}.md"))))
        }
    }

    /// The list row's words after its warning icon.
    pub fn words(&self) -> String {
        match self {
            Self::Duplicate => "Same note in two files".into(),
            Self::Unread(count) => design::count(*count, "value not read", "values not read"),
            Self::Tables(count) => design::count(*count, "table fault", "table faults"),
            Self::Links(problems) => link_problem_words(problems),
            // The row names the fault, not a value the DM must compare with the note's name
            // (SF6); the reader's warning names both names and offers the two renames. The
            // file's name follows only when it tells two same-name rows apart, so the words
            // fit a narrow list whole otherwise.
            Self::Renamed(None) => "File name differs".into(),
            Self::Renamed(Some(file)) => format!("File name differs · {file}"),
        }
    }

    /// The row's words where `words` does not fit whole. A same-name note keeps its file's
    /// name, which tells its row from the other same-name rows (each may have this fault too);
    /// its warning mark and the header count still say there is a fault, and its reader names
    /// both names.
    pub fn narrow_words(&self) -> Option<String> {
        match self {
            Self::Renamed(Some(file)) => Some(file.clone()),
            _ => None,
        }
    }
}

/// The faults of one index's World notes, worked out once per index
/// (`ContentIndex::note_faults`): the list rows, the header's count and the count's menu read
/// these records, so they never disagree and nothing that grows with the notes runs each frame.
#[derive(Clone, Debug, Default)]
pub struct NoteFaults {
    by_position: imbl::HashMap<usize, NoteFault>,
    /// The notes with a fault, in the World list's order: the count's menu.
    listed: imbl::OrdMap<usize, usize>,
    /// Every World note in the list, for the header's note count.
    notes: usize,
    /// Each listed note's row in the World list, so one note's changed fault goes to its place
    /// in `listed` (`changed`). After an insertion only affected rows need a position.
    rows: std::sync::Arc<HashMap<usize, usize>>,
}

impl NoteFaults {
    pub fn of(index: &ContentIndex) -> Self {
        let mut faults = Self::default();
        let mut rows = HashMap::new();
        for &(at, _) in index.world_groups("").values().flatten() {
            rows.insert(at, faults.notes);
            faults.notes += 1;
            if let Some(fault) = NoteFault::of(at, index) {
                faults.by_position.insert(at, fault);
                faults.listed.insert(faults.notes - 1, at);
            }
        }
        faults.rows = std::sync::Arc::new(rows);
        faults
    }

    /// The note at `at` changed, and its row did not move: its fault is read again from
    /// `index`, which holds the changed note.
    pub(crate) fn changed(&mut self, at: usize, index: &ContentIndex) {
        let Some(&row) = self.rows.get(&at) else {
            if let Some(fault) = NoteFault::of(at, index) {
                self.by_position.insert(at, fault);
                self.order(index);
            }
            return;
        };
        match NoteFault::of(at, index) {
            Some(fault) => {
                self.by_position.insert(at, fault);
                self.listed.insert(row, at);
            }
            None => {
                self.listed.remove(&row);
                self.by_position.remove(&at);
            }
        }
    }

    /// A create or move changes the list order, but only the touched notes
    /// can gain or lose a fault. Keep all other records from the last read.
    pub(crate) fn follow(
        &mut self,
        index: &ContentIndex,
        pages: &std::collections::BTreeSet<usize>,
    ) {
        self.notes = index.world_pages().len();
        for &at in pages {
            if index.world_facets_of(at).is_none() {
                continue;
            }
            if let Some(fault) = NoteFault::of(at, index) {
                self.by_position.insert(at, fault);
            } else {
                self.by_position.remove(&at);
            }
        }
        self.order(index);
    }

    fn order(&mut self, index: &ContentIndex) {
        let order = index.fault_order(self.by_position.keys().copied());
        self.listed = order.iter().copied().enumerate().collect();
        self.rows = std::sync::Arc::new(
            order
                .into_iter()
                .enumerate()
                .map(|(row, at)| (at, row))
                .collect(),
        );
    }

    /// The fault of the note at `at` in the index.
    pub fn of_note(&self, at: usize) -> Option<&NoteFault> {
        self.by_position.get(&at)
    }

    /// The notes with a fault, in list order.
    pub fn listed(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.listed.values().copied()
    }

    /// How many World notes the list holds.
    pub fn notes(&self) -> usize {
        self.notes
    }
}

/// The save row's one reason while a Log field of the note waits for a changed form: the
/// campaign switch and the Log line have one cause (ruling Q-t).
pub const LOG_WAITS_FOR_SAVE: &str = "Save or discard to add a Log line or switch campaign.";
/// The same, for a form with no changes: Cancel closes it and opens the field.
pub(crate) const LOG_WAITS_FOR_CANCEL: &str = "Cancel to add a Log line.";

/// The links on this note that need fixing, in the order the reader shows them.
pub fn broken_links(item: &Item, index: &ContentIndex) -> Vec<LinkProblem> {
    let mut problems = Vec::new();
    if reader_field(&item.entry, "in").is_some() && index.place_of(item.entry.id).is_none() {
        problems.push(match index.place_choices(item.entry.id).len() {
            0 => LinkProblem::PlaceNotFound,
            count => LinkProblem::PlaceMatches(count),
        });
    }
    if reader_field(&item.entry, "home").is_some()
        && index.world_target(&item.entry, "home").is_none()
    {
        problems.push(LinkProblem::HomeNotFound);
    }
    if index.in_place_loop(item.entry.id) {
        problems.push(LinkProblem::PlaceLoop);
    }
    if reader_field(&item.entry, "creature").is_some()
        && index.world_target(&item.entry, "creature").is_none()
    {
        problems.push(LinkProblem::StatBlockNotFound);
    }
    // The index found each group when it loaded. Its list follows the file's order; a value it
    // did not see (two files with one id) is looked up again.
    let found = index.groups_of(&item.entry);
    for (at, value) in part_of(&item.entry).into_iter().enumerate() {
        if empty_optional(value) {
            continue;
        }
        let target = match found.get(at) {
            Some((name, target)) if *name == link_name(value, "Group") => *target,
            _ => index.world_value_target(value),
        };
        if target.is_none() {
            problems.push(LinkProblem::GroupNotFound);
        }
    }
    related::each_relationship(&item.entry, index, |key, _, target| {
        if target.is_none() {
            problems.push(LinkProblem::RelationshipNotFound(link_label(key)));
        }
    });
    problems
}

/// A new NPC from the generator, with its attributes as the note's text.
#[cfg(any(test, feature = "test-support"))]
pub fn create_generated(
    campaign: &Campaign,
    npc: &crate::npc_generator::Generated,
) -> Result<Uuid, String> {
    create_made(campaign, &npc.name, &WorldType::NPC, &npc.details()).map(|made| made.id)
}

/// The folder that holds most entries of this type, from each entry's path and type. Folders
/// belong to the DM, so a new entry goes where its kind already is.
pub fn common_folder<'a>(
    entries: impl Iterator<Item = (&'a str, WorldType)>,
    kind: &WorldType,
) -> Option<String> {
    type_folders(entries.filter(|(_, other)| other == kind)).preferred(kind)
}

/// Keep the count and the preferred folder together. A create, rename or
/// restore in another folder can change the destination of the next note.
#[derive(Clone, Default)]
pub(crate) struct TypeFolders(imbl::OrdMap<WorldType, Folders>);

#[derive(Clone, Default)]
struct Folders {
    counts: imbl::HashMap<String, usize>,
    // Highest count wins. A tie goes to the first folder by name.
    order: imbl::OrdSet<(std::cmp::Reverse<usize>, String)>,
}

impl TypeFolders {
    pub(crate) fn change(&mut self, path: &str, kind: WorldType, add: bool) {
        if kind.is_none() {
            return;
        }
        let folder = path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder)
            .to_owned();
        let folders = self.0.entry(kind.clone()).or_default();
        let before = folders.counts.remove(&folder).unwrap_or(0);
        if before > 0 {
            folders
                .order
                .remove(&(std::cmp::Reverse(before), folder.clone()));
        }
        let after = if add {
            before + 1
        } else {
            before.saturating_sub(1)
        };
        if after > 0 {
            folders.counts.insert(folder.clone(), after);
            folders.order.insert((std::cmp::Reverse(after), folder));
        } else if folders.counts.is_empty() {
            self.0.remove(&kind);
        }
    }

    pub(crate) fn kinds(&self) -> impl Iterator<Item = &WorldType> {
        self.0.keys()
    }

    pub(crate) fn preferred(&self, kind: &WorldType) -> Option<String> {
        self.0
            .get(kind)?
            .order
            .iter()
            .next()
            .map(|(_, folder)| folder.clone())
    }
}

pub(crate) fn type_folders<'a>(entries: impl Iterator<Item = (&'a str, WorldType)>) -> TypeFolders {
    let mut folders = TypeFolders::default();
    for (path, kind) in entries {
        folders.change(path, kind, true);
    }
    folders
}

/// A link beginning with ./ or ../ names a file relative to its source. Translate it
/// once, before asking the DM to create it. A leading ./ in the *form* means the
/// campaign root. Keep an invalid path visible so the form can explain the refusal.
pub fn repair_name(name: &str, from: Option<&crate::lookup::NoteFile>) -> String {
    let name = name.trim();
    let Some(link) = splat::content::links::RelativePath::wiki(name) else {
        return name.strip_suffix(".md").unwrap_or(name).to_owned();
    };
    let folder = from
        .and_then(|file| file.path().rsplit_once('/'))
        .map_or("", |(folder, _)| folder);
    if folder.starts_with('/') {
        return format!("{folder}/{name}");
    }
    match link.placed(folder) {
        Some(path) if path.contains('/') => path,
        Some(path) => format!("./{path}"),
        None => name.to_owned(),
    }
}

/// An explicit path names a file, never a title with the slashes removed.
/// Keep invalid components for the same check at preview and at save.
fn path_in(folder: &str, name: &str) -> String {
    let name = name.trim();
    if name.contains('/') {
        let path = name.strip_prefix("./").unwrap_or(name);
        return format!("{}.md", path.strip_suffix(".md").unwrap_or(path));
    }
    let stem = sessions::file_safe(name.strip_suffix(".md").unwrap_or(name));
    if folder.is_empty() {
        format!("{stem}.md")
    } else {
        format!("{folder}/{stem}.md")
    }
}

fn entry_title(name: &str) -> &str {
    let stem = name.trim().rsplit('/').next().unwrap_or_default();
    stem.strip_suffix(".md").unwrap_or(stem)
}

fn invalid_entry_path(
    relative: &str,
    campaign: &Campaign,
    sessions_folder: &Path,
) -> Option<String> {
    let stem = relative.strip_suffix(".md").unwrap_or(relative);
    // Existing folders can contain link punctuation (District #2). Whether a
    // link needs to spell that folder is a separate check on the chosen link.
    let leaf = stem.rsplit('/').next().unwrap_or_default();
    if sessions::file_safe(leaf) != leaf
        || stem.split('/').any(|part| {
            part.trim().is_empty()
                || part.starts_with('.')
                || part.ends_with(['.', ' '])
                || part.chars().any(char::is_control)
                || part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        })
    {
        return Some(INVALID_ENTRY_PATH.to_owned());
    }
    let path = campaign.path.join(relative);
    (timeline_at(&path, sessions_folder)
        || relative.eq_ignore_ascii_case(splat_campaign::trackers::ledger::FILE)
        || role_of(relative, None, path.strip_prefix(sessions_folder).ok()).is_none())
    .then(|| format!("{relative} is reserved. Choose another name."))
}

/// Where a new entry of this kind and name will be written, from the campaign's notes as the
/// index read them. It uses the folder rule of the write, so a card can promise the real path.
pub fn new_entry_path(index: Option<&ContentIndex>, name: &str, kind: &WorldType) -> String {
    let folder = index
        .and_then(|index| index.type_folder(kind))
        .unwrap_or_else(|| default_folder(kind));
    path_in(&folder, name)
}

/// Where a new entry of this kind is written when the campaign has none yet.
fn default_folder(kind: &WorldType) -> String {
    match kind.as_str() {
        "" => "Notes".into(),
        _ => sessions::file_safe(&type_group(kind)),
    }
}

/// Where a new entry of this kind is written, from the files as they are now.
fn folder_for(campaign: &Campaign, kind: &WorldType) -> String {
    let entries = splat::content::read_directory(&campaign.path)
        .map(|(entries, _)| entries)
        .unwrap_or_default();
    common_folder(
        entries
            .iter()
            .filter(|entry| entry.kind == "world")
            .map(|entry| (entry.path.as_str(), world_type(entry))),
        kind,
    )
    .unwrap_or_else(|| default_folder(kind))
}

/// The title New writes before any sections.
pub fn new_body(name: &str) -> String {
    format!("# {name}\n")
}

/// The title and the unedited starter headings are not the DM's own words.
fn is_unwritten(entry: &Entry) -> bool {
    let body = entry.body.trim();
    let (title, sections) = body.split_once('\n').unwrap_or((body, ""));
    body.is_empty()
        || (title.strip_prefix("# ") == Some(entry.name.as_str())
            && (sections.is_empty() || world_type(entry).has_starter_sections(sections)))
}

/// A new note's file as Splat made it (`create_made`): what its Undo checks before it removes
/// the file (`unmake`). Only the create makes one, from the bytes it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeNote {
    pub id: Uuid,
    pub name: String,
    /// Its path from the campaign's root.
    pub relative: String,
    act: batch::FileAct<Option<String>, String>,
}

impl MadeNote {
    pub fn text(&self) -> &str {
        &self.act.files()[0].after
    }
}

/// New and Save NPC return the receipt their Undo needs.
pub fn create_made(
    campaign: &Campaign,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, String> {
    create_placed(campaign, None, None, name, kind, details)
}

/// Why a made note's file is not as Splat made it, in the DM's words.
fn made_changed(made: &MadeNote) -> String {
    batch::Refusal::Changed.explain(
        Path::new(&made.relative),
        batch::Action::RemoveNoteNamed(&made.name),
    )
}

/// Whether the made note's file still holds the bytes Splat wrote: the check before its Undo
/// acts. It reads and changes nothing else.
pub fn made_unchanged(campaign_root: &Path, made: &MadeNote) -> Result<(), String> {
    if !made_here(campaign_root, &made.relative, &made.act)? {
        return Err(made_changed(made));
    }
    made.act
        .file_state()
        .verify(batch::Action::RemoveNoteNamed(&made.name))
}

fn made_here(
    root: &Path,
    relative: &str,
    act: &batch::FileAct<Option<String>, String>,
) -> Result<bool, String> {
    Ok(note_path(root, relative)? == act.files()[0].path)
}

/// Only a confirmed change ends a linked file's Undo. A failed read or a draft
/// can clear while the receipt still names exactly the same file.
#[derive(Debug, PartialEq, Eq)]
pub enum UnmakeError {
    Ended(String),
    Retry(String),
}

impl UnmakeError {
    pub fn host_changed() -> Self {
        Self::Ended("Splat could not verify the note that holds this link. The linked file stays. Check the note first.".into())
    }

    pub fn reason(self) -> String {
        match self {
            Self::Ended(reason) | Self::Retry(reason) => reason,
        }
    }
}

fn removed_creation(
    path: &Path,
    removed: batch::Written<batch::Removed>,
    action: batch::Action<'_>,
) -> Result<Option<String>, UnmakeError> {
    use batch::Written;
    match removed.forget_own(batch::OwnFile::Undone) {
        Written::Done(()) => Ok(None),
        Written::Unsynced((), _) => Ok(Some(format!(
            "Removed {}. The system did not confirm the change to its folder.",
            path.display()
        ))),
        Written::Refused(reason) => {
            let words = reason.explain(path, action);
            if matches!(reason, batch::Refusal::Changed) || reason.missing() {
                Err(UnmakeError::Ended(words))
            } else {
                Err(UnmakeError::Retry(words))
            }
        }
        Written::NotRestored { kept, error } => Err(UnmakeError::Ended(batch::not_restored_words(
            path, &kept, &error,
        ))),
    }
}

/// Take back the single file the receipt created, only while it holds those bytes.
pub fn unmake(
    campaign: &Campaign,
    made: &MadeNote,
    texts: &texts::Texts,
) -> Result<Option<String>, UnmakeError> {
    let boards = crate::canvas::stamps(&campaign.path).map_err(UnmakeError::Retry)?;
    let entry = splat::content::Entry::parse(&made.relative, made.text())
        .unwrap_or_else(|_| note_entry(&made.relative, &made.name, String::new()));
    let mut target = creation::Target::for_links(&entry);
    target.id = made.id;
    crate::canvas::check_removal(&campaign.path, &target, &boards, None)
        .map_err(UnmakeError::Retry)?;
    unmake_checked(campaign, made, texts, None)
}

fn unmake_checked(
    campaign: &Campaign,
    made: &MadeNote,
    texts: &texts::Texts,
    placement: Option<batch::Change>,
) -> Result<Option<String>, UnmakeError> {
    texts
        .guard_rename(campaign.id, made.id)
        .map_err(UnmakeError::Retry)?;
    if !made_here(&campaign.path, &made.relative, &made.act).map_err(UnmakeError::Retry)? {
        return Err(UnmakeError::Ended(made_changed(made)));
    }
    let file = &made.act.files()[0];
    if let Some(placement) = placement {
        return batch::apply(&[
            placement,
            batch::Change {
                path: file.path.clone(),
                before: Some(file.after.as_bytes().to_vec()),
                after: None,
            },
        ])
        .done()
        .map_err(UnmakeError::Retry);
    }
    removed_creation(
        &file.path,
        batch::remove_created(&file.path, file.after.as_bytes()),
        batch::Action::RemoveNoteNamed(&made.name),
    )
}

const EMPTY_ENTRY_NAME: &str = "Type a name first.";
const TAKEN_ENTRY_NAME: &str = " already exists. Change the name, then try again.";
const INVALID_ENTRY_PATH: &str =
    "Use a visible file name in the campaign. Check each folder and the name before .md.";

pub fn entry_name_error(why: &str) -> bool {
    matches!(why, EMPTY_ENTRY_NAME | INVALID_ENTRY_PATH) || why.ends_with(TAKEN_ENTRY_NAME)
}

/// A known collision, shown while typing. The write still checks the file itself.
pub fn entry_path_problem(index: &ContentIndex, relative: &str) -> Option<String> {
    let campaign = index.campaign.as_ref()?;
    let folder = index
        .timeline_folder
        .clone()
        .unwrap_or_else(|| campaign.path.join(sessions::DEFAULT_FOLDER));
    if let Some(problem) = invalid_entry_path(relative, campaign, &folder) {
        return Some(problem);
    }
    index
        .campaign_file(campaign.id, relative)
        .map(|_| format!("{relative}{TAKEN_ENTRY_NAME}"))
}

/// A generated card promises a path only while the campaign index can verify it.
/// Saving still checks the file on disk immediately before creating it.
pub fn npc_destination(index: Option<&ContentIndex>, name: &str) -> Result<String, String> {
    if name.trim().is_empty() {
        return Err(EMPTY_ENTRY_NAME.to_owned());
    }
    let index = index.ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
    let relative = new_entry_path(Some(index), name, &WorldType::NPC);
    match entry_path_problem(index, &relative) {
        Some(reason) => Err(reason),
        None => Ok(relative),
    }
}

/// Where a new entry named `name` of `kind` would go, from the campaign's root: the path
/// `create_entry` writes, or why it would write none (no name, a file there). Writes nothing.
pub fn planned_entry(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    name: &str,
    kind: &WorldType,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EMPTY_ENTRY_NAME.to_owned());
    }
    let relative = match index {
        Some(index) => new_entry_path(Some(index), name, kind),
        None => path_in(&folder_for(campaign, kind), name),
    };
    let folder =
        sessions::folder(campaign).unwrap_or_else(|_| campaign.path.join(sessions::DEFAULT_FOLDER));
    if let Some(problem) = invalid_entry_path(&relative, campaign, &folder) {
        return Err(problem);
    }
    if note_path(&campaign.path, &relative)?.exists() {
        return Err(format!("{relative}{TAKEN_ENTRY_NAME}"));
    }
    Ok(relative)
}

/// The proposed parent belongs to the creation form (or the held card), never to the selection.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SuggestedPlace {
    pub name: String,
    link: Value,
    /// A link can resolve to a different note after a sync. Older drafts need a fresh choice.
    #[serde(default)]
    location: Option<Uuid>,
    /// A place the DM picked keeps an otherwise untouched form as a draft.
    #[serde(default)]
    pub chosen: bool,
}

impl SuggestedPlace {
    pub fn available(index: &ContentIndex) -> bool {
        index.type_folder(&WorldType::LOCATION).is_some()
    }

    pub fn picked(index: &ContentIndex, id: Uuid) -> Option<Self> {
        Self::at(index, index.position(id)?, true)
    }

    pub(crate) fn eligible(index: &ContentIndex, at: usize) -> bool {
        let entry = &index.items[at].entry;
        world_type(entry) == WorldType::LOCATION && Self::at(index, at, true).is_some()
    }

    pub fn id(&self, index: &ContentIndex) -> Option<Uuid> {
        Some(self.resolve(index)?.id)
    }

    fn resolve<'a>(&self, index: &'a ContentIndex) -> Option<&'a Entry> {
        let item = &index.items[index.world_value_target(&self.link)?];
        (item.entry.id == self.location?
            && world_type(&item.entry) == WorldType::LOCATION
            && edit::editable(item, index)
            && !index.in_place_loop(item.entry.id))
        .then_some(&item.entry)
    }

    /// An outside edit can reach the file before the index. Check the location and its
    /// parent again, but let unrelated edits to the note's text stand.
    fn checked_link(&self, campaign: &Campaign, index: &ContentIndex) -> Option<Value> {
        if index.campaign.as_ref() != Some(campaign) {
            return None;
        }
        let entry = self.resolve(index)?;
        let text = file_fault::read_note(&campaign.path, &entry.path).ok()?;
        let live = Entry::parse(&entry.path, &text).ok()?;
        (live.id == entry.id
            && live.kind == "world"
            && world_type(&live) == WorldType::LOCATION
            && live.key == entry.key
            && world_field(&live, "in") == world_field(entry, "in"))
        .then(|| self.link.clone())
    }

    pub fn uses(&self, target: &creation::Target) -> bool {
        target.field(&self.link)
    }

    pub fn of(index: &ContentIndex, id: Uuid) -> Option<Self> {
        let at = index.position(id)?;
        let entry = &index.items[at].entry;
        let place = if world_type(entry) == WorldType::LOCATION {
            at
        } else {
            index.place_of(id)?
        };
        Self::at(index, place, false)
    }

    fn at(index: &ContentIndex, at: usize, chosen: bool) -> Option<Self> {
        let entry = &index.items[at].entry;
        let place = Self {
            name: index.shown_name(at),
            link: stored_link(entry),
            location: Some(entry.id),
            chosen,
        };
        place.resolve(index)?;
        Some(place)
    }
}

pub fn create_placed(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    place: Option<&SuggestedPlace>,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, String> {
    let relative = planned_entry(campaign, index, name, kind)?;
    let field = if let Some(place) = place.filter(|_| !kind.is_none()) {
        let link = index
            .and_then(|index| place.checked_link(campaign, index))
            .ok_or_else(|| {
                format!(
                    "Cannot verify “{}”. Choose a location again or clear the place.",
                    place.name
                )
            })?;
        Some(("in", link))
    } else {
        None
    };
    create_at(campaign, relative, field, name, kind, details)
}

fn create_at(
    campaign: &Campaign,
    relative: String,
    field: Option<(&str, Value)>,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, String> {
    let name = entry_title(name);
    let path = note_path(&campaign.path, &relative)?;
    let id = crate::hermetic::new_uuid();
    let mut text = if kind.is_none() {
        new_body(name)
    } else {
        let text = typed_text(campaign, id, name, kind, !details.is_empty())?;
        match field {
            Some((key, value)) => fields::patch(&text, key, value)?,
            None => text,
        }
    };
    if !details.is_empty() && !kind.is_none() {
        // Keep the source task or the generated NPC's details above any sections.
        // Appending them would put them in the Log.
        let (_, body) = sessions::split_note(&text).ok_or("Cannot find the note’s text.")?;
        let titled = body.trim_start_matches(['\r', '\n']);
        let end = titled.find(['\r', '\n']).unwrap_or(titled.len());
        let details = if end == titled.len() {
            details
        } else {
            details.strip_suffix('\n').unwrap_or(details)
        };
        text.insert_str(text.len() - titled.len() + end, &format!("\n\n{details}"));
    } else if !details.is_empty() {
        text.push('\n');
        text.push_str(details);
    }
    let failed = file_fault::write_error(&relative);
    fs::create_dir_all(path.parent().ok_or("The note has no folder.")?).map_err(&failed)?;
    #[allow(
        clippy::disallowed_methods,
        reason = "create a new World note at a free path"
    )]
    let act = if kind.is_none() {
        batch::FileAct::write_with(
            vec![batch::Change {
                path,
                before: None,
                after: text,
            }],
            |_| batch::Action::CreateNote(&relative),
        )?
    } else {
        crate::file_act::save_entry(&campaign.path, &relative, None, &text)?
            .1
            .into_act()
    };
    drop(failed);
    let id = if kind.is_none() {
        note_id(&relative)
    } else {
        id
    };
    Ok(MadeNote {
        id,
        name: name.to_owned(),
        relative,
        act,
    })
}

/// What giving a note a type gives the DM, in the DM's words. It does not repeat the section
/// heading.
pub const TYPE_HELP: &str = "A type adds the fields for that kind of note, such as an NPC’s place and stat block. Its text stays the same.";
/// How Splat stores the type, for Technical details only.
pub const TYPE_STORAGE: &str = "Splat adds fields that start with splat_ (the type, name and an ID) to the front matter \
     at the top of the file.";

/// Leave an existing entry's ID and all other properties in place. Only
/// a plain note needs an identity and the new type's default fields.
fn make_entry(
    texts: &texts::Texts,
    campaign: &Campaign,
    item: &Item,
    kind: &WorldType,
) -> Result<(Uuid, Change), String> {
    let relative = &item.entry.path;
    let id = if item.is_world_note() {
        texts.guard_identity(campaign.id, item.entry.id)?;
        crate::hermetic::new_uuid()
    } else {
        item.entry.id
    };
    let name = &item.entry.name;
    let written = texts.write(campaign, relative, item.entry.id, |text| {
        if !item.is_world_note() {
            let current = Entry::parse(relative, text)?;
            if current.kind != "world" || world_type(&current) != world_type(&item.entry) {
                return Err("The note’s type changed. Choose the type again.".into());
            }
            return fields::patch(text, "type", kind.as_str().into());
        }
        let converted = if let Some((front, _)) = sessions::split_note(text) {
            // Splat writes nothing over properties it cannot read.
            let properties = properties::Properties::read(Some(front));
            if let Some(words) = properties.unread_words() {
                return Err(words);
            }
            let changes = entry_fields(id, name, kind, &properties)
                .into_iter()
                .map(|(key, value)| (key, Some(value)))
                .collect::<Vec<_>>();
            patch_fields(text, &changes)?
        } else {
            format!("{}\n{text}", frontmatter(id, name, kind)?)
        };
        let checked = Entry::parse(relative, &converted)?;
        if checked.id != id || world_type(&checked) != *kind || kind.is_none() {
            return Err("Use a short type name, such as faction.".into());
        }
        Ok(converted)
    })?;
    let change = written.change(
        campaign.id,
        relative,
        format!("Changed the type of “{name}” to {}.", type_label(kind)),
        ChangeKind::NoteType(item.entry.id),
    )?;
    Ok((id, change))
}

/// What a note keeps to point at an entry: its key, or a link Obsidian can follow too.
fn stored_link(entry: &Entry) -> Value {
    Value::String(
        entry.key.clone().unwrap_or_else(|| {
            format!("[[{}|{}]]", entry.path.trim_end_matches(".md"), entry.name)
        }),
    )
}

/// A short link can be ambiguous even with a folder path, for example when
/// the chosen file is at the campaign root. Store its ID if only that identifies it.
fn picked_link(index: &ContentIndex, at: usize, multiple: bool) -> Value {
    let entry = &index.items[at].entry;
    let link = if multiple {
        index.link_to(at).into()
    } else {
        stored_link(entry)
    };
    if index.world_value_target(&link) == Some(at) {
        link
    } else {
        entry.id.to_string().into()
    }
}

/// The link a field keeps for a note made at `relative` named `name`, before the index reads
/// it: its bare name while that is its file's name and no other note has it, else its file, as
/// the index's own link to a note says it (`ContentIndex::link_to`). A file whose path a link
/// cannot hold (`#`, `|`, `[`, `]`, `^`) is refused, before anything is made.
fn new_note_link(index: &ContentIndex, name: &str, relative: &str) -> Result<String, String> {
    let name = name.trim();
    let stem = sessions::file_safe(name);
    let taken =
        index.has_file_named(&stem) || !matches!(index.resolve_link(name, None), Go::Missing(_));
    if stem == name && !taken && !name.contains(['#', '|', '[', ']', '^']) {
        return Ok(format!("[[{name}]]"));
    }
    let path = relative.trim_end_matches(".md");
    if path.contains(['#', '|', '[', ']', '^']) {
        return Err(format!(
            "A link cannot name {relative}, because its path has #, |, [, ] or ^. Nothing was made."
        ));
    }
    let shown: String = name
        .chars()
        .filter(|c| !matches!(c, '|' | '[' | ']'))
        .collect();
    Ok(format!("[[{path}|{shown}]]"))
}

/// A creation the DM chose in a field or an earlier, recovered draft.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NewNote {
    pub name: String,
    pub kind: WorldType,
}

/// The link can be prepared before checking the original note. Only make the new
/// file after the field write has accepted the original note and its draft text.
struct PlannedNote<'a> {
    note: &'a NewNote,
    relative: String,
    place: Option<Value>,
}

impl NewNote {
    fn plan(
        &self,
        campaign: &Campaign,
        index: &ContentIndex,
    ) -> Result<(Value, PlannedNote<'_>), String> {
        let relative = planned_entry(campaign, Some(index), &self.name, &self.kind)?;
        let link = new_note_link(index, &self.name, &relative)?;
        Ok((
            Value::String(link),
            PlannedNote {
                note: self,
                relative,
                place: None,
            },
        ))
    }

    fn make(
        &self,
        texts: &texts::Texts,
        campaign: &Campaign,
        index: &ContentIndex,
    ) -> Result<(Value, Created), String> {
        let (value, plan) = self.plan(campaign, index)?;
        Ok((value, plan.make(texts, campaign)?))
    }
}

impl PlannedNote<'_> {
    fn make(self, texts: &texts::Texts, campaign: &Campaign) -> Result<Created, String> {
        let made = create_at(
            campaign,
            self.relative,
            self.place.map(|place| ("in", place)),
            &self.note.name,
            &self.note.kind,
            "",
        )?;
        texts.file_written(&campaign.path.join(&made.relative), made.act.warning());
        Ok(Created {
            id: made.id,
            path: made.relative,
            act: made.act,
        })
    }
}

/// A note file that an act made, with the bytes it wrote: the act's Undo removes it while it
/// still holds them.
#[derive(Clone, Debug)]
pub(crate) struct Created {
    id: Uuid,
    path: String,
    act: batch::FileAct<Option<String>, String>,
}

impl Created {
    fn draft_refusal(&self) -> String {
        format!(
            "{} has unsaved changes. Save or discard them before undoing this link.",
            self.path
        )
    }

    /// A failed field write cannot leave a new file behind unless it changed
    /// or the folder refused the guarded removal.
    fn cancel(&self, texts: &texts::Texts, campaign: &Campaign, error: String) -> String {
        match self.remove(texts, campaign) {
            Ok(()) => error,
            Err(why) => format!("{error} {} was made and stays. {why}", self.path),
        }
    }

    /// The file, from the campaign's folder.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// Why Undo cannot remove the file now, or none.
    fn changed(&self, campaign: &Campaign) -> Option<String> {
        match made_here(&campaign.path, &self.path, &self.act) {
            Ok(true) => self
                .act
                .file_state()
                .verify(batch::Action::UndoCreation)
                .err(),
            Ok(false) => Some(
                batch::Refusal::Changed.explain(Path::new(&self.path), batch::Action::UndoCreation),
            ),
            Err(error) => Some(error),
        }
    }

    fn remove(&self, texts: &texts::Texts, campaign: &Campaign) -> Result<(), String> {
        if !made_here(&campaign.path, &self.path, &self.act)? {
            return Err(format!("Splat could not remove {}.", self.path));
        }
        let warning = self.act.undo_with(|_, _| batch::Action::UndoCreation)?;
        texts.file_written(&campaign.path.join(&self.path), warning.as_deref());
        Ok(())
    }
}

/// Change one field of a world entry's `splat_world`, keeping the rest of the note.
fn set_world_field(
    texts: &texts::Texts,
    campaign: &Campaign,
    entry: &Entry,
    name: &str,
    value: Value,
) -> Result<Change, String> {
    let written = texts.write(campaign, &entry.path, entry.id, |text| {
        Entry::parse(&entry.path, text)?;
        fields::patch(text, name, value)
    })?;
    written.change(
        campaign.id,
        &entry.path,
        "World value saved.".into(),
        ChangeKind::of_key(name),
    )
}

fn logged_in_play(key: &str) -> bool {
    matches!(key, "in" | "home" | "part_of" | "status")
}

/// What a Log line says about one changed value. A place and a group are links, so the line
/// also shows on their pages.
fn log_words(index: &ContentIndex, key: &str, before: Option<&Value>, after: &Value) -> String {
    let label = match key {
        "in" => "Place",
        "home" => "Home base",
        "part_of" => "Part of",
        _ => "Status",
    };
    let one = |value: &Value| -> String {
        if key == "status" {
            return match value.as_str().map(str::trim) {
                Some(word) if !word.is_empty() => word.to_owned(),
                _ => "not set".into(),
            };
        }
        if value.is_null() {
            return "not set".into();
        }
        index.world_value_target(value).map_or_else(
            || format!("[[{}]]", link_name(value, label)),
            |at| index.link_to(at),
        )
    };
    let all = |value: &Value| match value.as_sequence() {
        Some(groups) if groups.is_empty() => "not set".into(),
        Some(groups) => groups.iter().map(&one).collect::<Vec<_>>().join(", "),
        None => one(value),
    };
    format!(
        "{label} {} → {}.",
        before.map_or_else(|| "not set".into(), all),
        all(after)
    )
}

/// What `set_value` found in a world entry's bytes: the value they held (`None`: not set), and
/// the bytes after the change, `None` when they already held the value.
struct ValueSet {
    before: Option<Value>,
    /// A malformed Status is repairable, but never equivalent to an empty one.
    unread: bool,
    after: Option<String>,
}

/// `key` set to `stored` (the DM's choice `shown`, as the file keeps it) in the world entry
/// `text`, with its Log line when `stamp` says the change is made in play: the one maker of a Log
/// line or a result that names a prior value. The prior value is read from `text`, the bytes this
/// patches, and comes back with the new bytes, so the Log line and the result line name what the
/// file held; no caller passes one in. When the bytes already hold the value (the same words, the
/// same notes under another spelling, the same groups), nothing changes: no new bytes, no Log
/// line, no Undo.
fn set_value(
    index: &ContentIndex,
    text: &str,
    key: &str,
    shown: &Value,
    stored: Value,
    stamp: Option<&str>,
) -> Result<ValueSet, String> {
    let entry = Entry::parse("World.md", text)?;
    let unread = details::unread_field(&entry, key);
    if let Some(reason) = unread
        && matches!(key, "when" | "until")
    {
        return Err(format!("{reason} Correct the date in Obsidian first."));
    }
    let before = world_field(&entry, key)
        .filter(|value| !empty_optional(value) && !is_empty_list(value))
        .cloned();
    // An omitted malformed value must reach the repair check in fields::patch,
    // including when the DM is clearing a field.
    if unread.is_none() && holds_value(index, key, before.as_ref(), shown, &stored) {
        return Ok(ValueSet {
            before,
            unread: false,
            after: None,
        });
    }
    let mut after = fields::patch(text, key, stored)?;
    if let Some(stamp) = stamp.filter(|_| logged_in_play(key)) {
        let words = log_words(index, key, before.as_ref(), shown);
        after = lines::add_log(&after, &format!("{stamp}: {words}"))?;
    }
    Ok(ValueSet {
        before,
        unread: unread.is_some(),
        after: Some(after),
    })
}

fn is_empty_list(value: &Value) -> bool {
    value.as_sequence().is_some_and(Vec::is_empty)
}

/// Whether a value read from the file (`before`, `None`: not set) already is the new one: a
/// text field by its words, any other value by its bytes or by the notes it names, in order.
fn holds_value(
    index: &ContentIndex,
    key: &str,
    before: Option<&Value>,
    shown: &Value,
    stored: &Value,
) -> bool {
    if let Some(field) = InlineField::of_key(key) {
        return field.words(before).trim() == field.words(Some(shown)).trim();
    }
    let Some(before) = before else {
        return [shown, stored]
            .iter()
            .any(|value| empty_optional(value) || is_empty_list(value));
    };
    let targets = |value: &Value| -> Option<Vec<_>> {
        match value.as_sequence() {
            Some(items) => items
                .iter()
                .map(|item| index.world_value_target(item))
                .collect(),
            None => index.world_value_target(value).map(|at| vec![at]),
        }
    };
    before == stored
        || before == shown
        || targets(before).is_some_and(|then| Some(&then) == targets(shown).as_ref())
}

/// A value change's result starts with the action. The arrow form stays in
/// the note's Log lines only (`log_words`). `None` is a value that is not set.
fn change_words(label: &str, before: Option<&str>, after: Option<&str>) -> String {
    match (before, after) {
        (None, Some(after)) => format!("Set {label} to “{after}”."),
        (Some(before), Some(after)) => format!("Set {label} to “{after}”. It was “{before}”."),
        (Some(before), None) => format!("Cleared {label}. It was “{before}”."),
        (None, None) => format!("Cleared {label}."),
    }
}

/// Keep the NPC's name with the stat block when the creature joins a run.
pub fn npc_definition(mut stat: Entry, name: &str) -> Entry {
    stat.fields.insert("splat_run_npc_name".into(), name.into());
    stat
}

/// One NPC, as an encounter group of one, so a run adds them the way it adds any group.
pub fn npc_group(npc: &Entry, stat_block: &Entry, side: &str) -> Arc<RunGroup> {
    let overrides = Overrides {
        name: Some(npc.name.clone()),
        ..Default::default()
    };
    let problem = match overrides.resolve_for(stat_block, side) {
        Err(error) => Some(error),
        Ok(resolved) if resolved.max_hp.is_none() => Some(format!(
            "{} has no maximum HP, so choose another stat block.",
            stat_block.name
        )),
        Ok(_) => None,
    };
    let frozen = npc_definition(stat_block.clone(), &npc.name);
    let group = RunGroup::empty(npc.id, npc.path.clone(), npc.name.clone());
    Arc::new(RunGroup {
        side: side.to_owned(),
        members: vec![GroupMember {
            entry: Arc::new(frozen),
            count: 1,
            overrides,
        }],
        problem,
        ..group
    })
}

/// Write the creature link with the new note so Undo owns the exact file the DM opens.
pub fn make_npc_note(campaign: &Campaign, entry: &Entry) -> Result<MadeNote, String> {
    let kind = &WorldType::NPC;
    let relative = planned_entry(campaign, None, &entry.name, kind)?;
    let link = serde_yaml_ng::to_value(EntryRef::id(entry.id)).map_err(|e| e.to_string())?;
    create_at(
        campaign,
        relative,
        Some(("creature", link)),
        &entry.name,
        kind,
        "",
    )
}

/// An open value picker: its value's key, and whether its search is still to open (once).
/// The search's words are the kit picker's own (`kit::Picker`).
#[derive(Clone, Default)]
struct Picker {
    key: &'static str,
    stage: PickerStage,
}

#[derive(Clone, Default)]
enum PickerStage {
    #[default]
    Opening,
    Searching,
}

#[derive(Clone)]
pub struct Change {
    /// The campaign whose folder holds the note. The result shows, and Undo acts, only there:
    /// Lookup keeps its reader across a campaign change.
    campaign: Uuid,
    path: String,
    /// What the guarded writer did: the bytes it replaced and wrote (`WriteUndo::of`, made only
    /// from the writer's record).
    undo: crate::file_act::WriteUndo,
    word: String,
    kind: ChangeKind,
    /// The notes the act made for its value (a create row): its Undo removes them too.
    created: Vec<Created>,
    link_refusal: Option<String>,
}

/// What a change touched, which decides its Undo words and the row that shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChangeKind {
    Place,
    Home,
    PartOf,
    /// The NPC owns this change to Part of. Its guild also shows the receipt.
    Member(Uuid),
    StatBlock,
    Inline(InlineField),
    Detail(&'static str),
    PartyStatus,
    Name,
    /// The previous ID can be a plain note's path identity.
    NoteType(Uuid),
    Identity(IdentityNoun),
    /// Everything the edit form saved at once.
    Edit,
    /// One line that `Add to Log` added, in the DM's words.
    Log,
    /// Log an outcome and remove the reminder in the same write.
    LogAndClear(Option<Uuid>),
    /// The marker `Add to roll tables` wrote above a table.
    RollTable,
}

impl ChangeKind {
    fn also_shown_on(self, id: Uuid) -> bool {
        matches!(self, Self::Member(origin) | Self::LogAndClear(Some(origin)) if origin == id)
    }

    /// The kind for one `splat_world` key.
    fn of_key(key: &str) -> Self {
        match key {
            "in" => Self::Place,
            "home" => Self::Home,
            "part_of" => Self::PartOf,
            "creature" => Self::StatBlock,
            _ => {
                InlineField::of_key(key).map_or_else(|| Self::Detail(link_label(key)), Self::Inline)
            }
        }
    }

    /// Its Undo (ruling R16): when one field changed, its object is that field's name on
    /// screen, the name the result's words use (`Part of set to …` has `Undo change to Part
    /// of`); when the edit form saved several fields, the note's name (`Undo change to Ashfall
    /// Faction`). A separate note names the copy's file, as the encounter editor's does
    /// (`Undo separate Rook copy.md`, FG5). `note` is the note's name, `file` its file's.
    fn undo_step(self, note: &str, file: &str) -> UndoStep {
        match self {
            Self::Home => UndoStep::of(Verb::Change, "Home base"),
            Self::Place => UndoStep::of(Verb::Change, "Place"),
            Self::PartOf => UndoStep::of(Verb::Change, "Part of"),
            Self::Member(_) => UndoStep::of(Verb::Add, "member"),
            Self::Inline(field) => UndoStep::of(Verb::Change, field.name()),
            Self::Detail(label) => UndoStep::of(Verb::Change, label),
            Self::PartyStatus => UndoStep::of(Verb::Change, "Party status"),
            Self::StatBlock => UndoStep::of(Verb::Change, "Stat block"),
            Self::Name => UndoStep::of(Verb::Change, "Name"),
            Self::NoteType(_) => UndoStep::of(Verb::Change, "Type"),
            Self::Identity(_) => UndoStep::of(Verb::Separate, file),
            Self::Edit => UndoStep::of(Verb::Change, note),
            Self::Log => UndoStep::of(Verb::Add, "Log line"),
            Self::LogAndClear(_) => {
                const STEP: UndoStep = UndoStep::words("Undo log and clear");
                STEP
            }
            Self::RollTable => UndoStep::of(Verb::Add, "roll table"),
        }
    }
}

impl OfCampaign for Change {
    const REFUSED: &'static str = "This change belongs to another campaign. Nothing was changed.";
    fn campaign(&self) -> Uuid {
        self.campaign
    }
}

impl OfCampaign for FileRename {
    const REFUSED: &'static str = "This rename belongs to another campaign. Nothing was renamed.";
    fn campaign(&self) -> Uuid {
        self.campaign
    }
}

impl OfCampaign for edit::EditDraft {
    const REFUSED: &'static str = "This draft belongs to another campaign. Nothing was saved.";
    fn campaign(&self) -> Uuid {
        self.campaign
    }
}

impl Change {
    /// Its Undo step: the kind's, with the name of the note it changed (`ChangeKind::undo_step`).
    pub fn undo_step(&self, note: &str) -> UndoStep {
        self.kind
            .undo_step(note, self.path.rsplit('/').next().unwrap_or(&self.path))
    }

    pub fn identity_message(&self, file: &str) -> String {
        match self.kind {
            ChangeKind::Identity(noun) => noun.result(file),
            _ => self.word.clone(),
        }
    }

    pub fn message(&self) -> &str {
        &self.word
    }

    /// Put back exactly the bytes the change replaced, through the one World Undo
    /// (`texts::Texts::undo_write`): only while the file holds exactly the bytes the change
    /// wrote, and never while the note holds unsaved words, so an Undo never takes back words
    /// typed after it.
    pub fn undo(&self, texts: &texts::Texts, campaign: &Campaign) -> Result<(), String> {
        let owned = owned(self, campaign)?;
        if !self.created.is_empty() {
            let index = ContentIndex::load(&[], Some(campaign))?;
            let mut checked = self.check_links(campaign, &index)?;
            for target in &checked.target {
                if texts.protects(target, campaign.id) {
                    return Err(target.draft_refusal());
                }
            }
            checked.unchanged(&campaign.path)?;
        }
        owned.undo(texts)
    }

    /// The change, with the notes its act made for its value (`NewNote::make`).
    pub(crate) fn with_created(mut self, created: Vec<Created>) -> Self {
        self.created = created;
        self
    }

    pub fn act(&self) -> &batch::FileAct<String, String> {
        self.undo.act()
    }

    /// The file the change replaced, exactly.
    pub fn before(&self) -> &str {
        self.undo.replaced()
    }

    /// The file the change left, exactly.
    pub fn after(&self) -> &str {
        self.undo.written()
    }
}

impl Owned<'_, '_, Change> {
    /// `Change::undo`, in the change's own campaign.
    fn undo(&self, texts: &texts::Texts) -> Result<(), String> {
        let (change, campaign) = (self.object(), self.campaign());
        if (matches!(change.kind, ChangeKind::Identity(_))
            || matches!(change.kind, ChangeKind::NoteType(previous) if previous == note_id(&change.path)))
            && let Some(id) = texts::file_id(&change.path, change.after())
        {
            texts.guard_identity(campaign.id, id)?;
            crate::canvas::check_retired_id(&campaign.path, id)?;
        }
        for made in &change.created {
            texts.guard_identity(campaign.id, made.id)?;
            if texts.protects_note(campaign.id, made.id, &made.path) {
                return Err(made.draft_refusal());
            }
        }
        // A note the act made goes with it, only while it holds what Splat wrote: checked
        // before the value is put back, so a refusal changes nothing.
        if let Some(reason) = change
            .created
            .iter()
            .find_map(|made| made.changed(campaign))
        {
            return Err(reason);
        }
        texts.undo_write(campaign, &change.path, &change.undo)?;
        for made in &change.created {
            made.remove(texts, campaign)?;
        }
        Ok(())
    }
}

/// A note's file renamed to match its name (FD5), and the links that named its old file now
/// naming the new one (`link_rename`). Undo moves it back and puts back each linking file it
/// still owns. Neither move replaces a file, and each checks that the file still holds the text
/// the DM saw.
pub(crate) struct FileRename {
    moved: Arc<splat_campaign::changes::Receipt>,
    /// The campaign whose folder holds the file. Undo acts only there.
    campaign: Uuid,
    from: String,
    to: String,
    text: String,
    retitled: Option<String>,
    links: crate::link_rename::LinkEdits,
}

impl Owned<'_, '_, FileRename> {
    /// `FileRename::undo`, in the rename's own campaign.
    fn undo(&self, texts: &texts::Texts) -> Result<Option<String>, String> {
        let (rename, campaign) = (self.object(), self.campaign());
        if rename.moved.ended() {
            return Err(
                batch::Refusal::Changed.explain(Path::new(&rename.to), batch::Action::Rename)
            );
        }
        // The move back must be able to work before any link goes back: the old path is free,
        // and the file holds what the rename left in it.
        if campaign.path.join(&rename.from).exists() {
            return Err(
                batch::Refusal::Exists.explain(Path::new(&rename.from), batch::Action::Rename)
            );
        }
        let left = rename
            .links
            .wrote(&campaign.path, &rename.to)
            .unwrap_or_else(|| rename.retitled.as_deref().unwrap_or(&rename.text));
        if let Some(id) = texts::file_id(&rename.to, left) {
            texts.guard_rename(campaign.id, id)?;
        }
        if file_fault::read_note(&campaign.path, &rename.to)? != left {
            return Err(
                batch::Refusal::Changed.explain(Path::new(&rename.to), batch::Action::Rename)
            );
        }
        let title_warning = if let Some(after) = &rename.retitled {
            if texts.writing_files(
                campaign.id,
                rename.links.paths().chain([rename.to.as_str()]),
            ) {
                return Err("Save or discard the unsaved note text before Undo.".into());
            }
            files::move_retitled(
                &campaign.path,
                &rename.to,
                &rename.from,
                after,
                &rename.text,
            )?
        } else {
            None
        };
        let mut report = match rename.links.undo() {
            Ok((_, report)) | Err(report) => report,
        };
        report.warn(&rename.from, title_warning.as_deref());
        let kept = (report.len() > 0).then(|| report.words());
        if rename.retitled.is_none() {
            move_note(
                &campaign.path,
                &rename.to,
                &rename.from,
                &rename.text,
                || {},
            )
            .map_err(|reason| match &kept {
                Some(words) => format!("{reason} {words}"),
                None => reason,
            })?;
        }
        texts.moved(
            campaign,
            splat::content::file_id(&rename.text).whole(),
            &rename.from,
        );
        Ok(kept)
    }
}

/// A file rename decided before any write (`FileRename::plan`): the index it was decided on,
/// the note's text as the check read it, and each note that may link to it with the bytes read.
pub(crate) struct RenamePlan {
    from: String,
    to: String,
    /// The note's file as the check read it: the move refuses unless the file still holds it.
    seen: String,
    retitled: Option<String>,
    /// Each file whose links change, with its exact bytes before and after (the moved note's
    /// own at its new path), and the files kept as they are. Nothing is parsed after the plan.
    edits: crate::link_rename::PlannedEdits,
}

impl RenamePlan {
    /// The note's file as the check read it.
    pub(crate) fn seen(&self) -> &str {
        &self.seen
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The notes a file rename looked at as ones that may link to it, on this thread.
    pub(crate) static LINKING_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The links that a file's move from `from` to `to` changes, by the reader's rules on an index
/// read just before the move (`ContentIndex::checked`): a `[[link]]` that names the file by its
/// file name or path (`[[Old]]`, `[[Folder/Old.md#Part]]`) and leads to it, and a relative
/// Markdown link that leads to it. A link by another name (an alias) still leads to it, and stays.
struct MovedLinks<'a> {
    index: &'a crate::lookup::ContentIndex,
    /// The moved note's place in `index`.
    at: usize,
    /// Its path and file name before and after, without `.md`.
    old_path: &'a str,
    old_stem: &'a str,
    new_path: &'a str,
    new_stem: &'a str,
    /// A bare link stays bare: no other note answers to the new file name.
    bare: bool,
    /// The file each linking file's links resolve from, by its path (the moved one at its new
    /// path, its links resolved from the file the index read).
    sources: HashMap<String, crate::lookup::NoteFile>,
}

/// `path` without `.md`, and its last part.
fn path_and_stem(path: &str) -> (&str, &str) {
    let path = path
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("md"))
        .map_or(path, |(base, _)| base);
    (path, path.rsplit('/').next().unwrap_or(path))
}

impl MovedLinks<'_> {
    /// Resolve from the source file before writing. A relative wiki link
    /// keeps its folder spelling because a rename stays in the same folder.
    fn link(&self, name: &str, from: Option<&crate::lookup::NoteFile>) -> Option<String> {
        use splat::content::links::{RelativePath, same_name};
        let written = name.trim();
        let (bare, md) = match written.len().checked_sub(3) {
            Some(cut)
                if written.is_char_boundary(cut) && written[cut..].eq_ignore_ascii_case(".md") =>
            {
                (&written[..cut], &written[cut..])
            }
            _ => (written, ""),
        };
        let by_path = self.old_path.contains('/') && same_name(bare, self.old_path);
        let relative = RelativePath::wiki(written);
        if bare.is_empty() || !(by_path || relative.is_some() || same_name(bare, self.old_stem)) {
            return None;
        }
        if !matches!(self.index.resolve_link(written, from), Go::Item(at, _) if at == self.at) {
            return None;
        }
        if let Some(relative) = relative {
            let (prefix, stem) = relative.path.rsplit_once('/')?;
            return same_name(stem, self.old_stem)
                .then(|| format!("{prefix}/{}{md}", self.new_stem));
        }
        let new = if by_path || !self.bare {
            self.new_path
        } else {
            self.new_stem
        };
        Some(format!("{new}{md}"))
    }

    /// Only the configured Timeline owns the checks. It is not a searchable note.
    /// Keep its session links and machine data out of the general note writer.
    fn timeline(&self, campaign: &Campaign, edits: &mut crate::link_rename::PlannedEdits) {
        let Some(folder) = &self.index.timeline_folder else {
            return;
        };
        let file = folder.join(timeline::FILE);
        if matches!(file.try_exists(), Ok(false)) {
            return;
        }
        let (root, path) = match file.strip_prefix(&campaign.path) {
            Ok(relative) => (
                campaign.path.as_path(),
                relative.to_string_lossy().into_owned(),
            ),
            Err(_) => (folder.as_path(), timeline::FILE.to_owned()),
        };
        let edit = file_fault::read_note(root, &path).and_then(|before| {
            if !before.contains("[[") {
                return Ok(None);
            }
            let source = indexed_path(&campaign.path, &file);
            let from = crate::lookup::NoteFile::new(note_id(&source), &source);
            timeline::check_version(&before)?;
            let after = timeline::formats::map_check_words(&before, |words| {
                rename_links_with(words, |name| self.link(name, Some(&from))).0
            });
            Ok(after.map(|after| (before, after)))
        });
        edits.include(root, path, edit);
    }

    /// Whether a relative Markdown link in the file at `path` leads to the moved file.
    fn markdown(&self, path: &str, destination: &str) -> bool {
        use crate::lookup::RelativeLink;
        let Some(from) = self.sources.get(path) else {
            return false;
        };
        match self.index.relative_link(destination, Some(from)) {
            Some(RelativeLink::Note(at, _)) => at == self.at,
            Some(RelativeLink::Name(name, _)) => {
                splat::content::links::same_name(path_and_stem(&name).1, self.old_stem)
                    && matches!(self.index.resolve_link(&name, Some(from)), Go::Item(at, _) if at == self.at)
            }
            _ => false,
        }
    }

    /// Whether a property value names the moved note by its old name, with no link, where the
    /// name is its file name (a plain note's): the move takes that name away.
    fn names_in_properties(&self, value: &serde_yaml_ng::Value) -> bool {
        use serde_yaml_ng::Value;
        match value {
            Value::String(words) => {
                !words.contains("[[")
                    && splat::content::links::same_name(words.trim(), self.old_stem)
                    && self.index.world_value_target(value) == Some(self.at)
            }
            Value::Sequence(values) => values.iter().any(|value| self.names_in_properties(value)),
            Value::Mapping(map) => map.values().any(|value| self.names_in_properties(value)),
            Value::Tagged(tagged) => self.names_in_properties(&tagged.value),
            _ => false,
        }
    }
}

impl FileRename {
    /// The rename of `from` to `to`, decided on `index`: the index the files check made after
    /// the press (`ContentIndex::checked`). The notes that may link to the file are the ones
    /// whose words or properties name its file name, found in the index's link words
    /// (`ContentIndex::linking_candidates`), not by a read of every note. Each is read now: one
    /// that changed since the check read it refuses the rename, and one that cannot be read is
    /// named in the result. The note's own file must also hold what the check read. Nothing is
    /// written here, so it runs away from the frame (`RenameFile`).
    pub(crate) fn plan(
        campaign: &Campaign,
        (from, to): (&str, &str),
        index: &crate::lookup::ContentIndex,
    ) -> Result<RenamePlan, String> {
        Self::plan_move(campaign, (from, to), index, false)
    }

    fn plan_move(
        campaign: &Campaign,
        (from, to): (&str, &str),
        index: &crate::lookup::ContentIndex,
        retitle: bool,
    ) -> Result<RenamePlan, String> {
        use crate::link_rename::{Kept, LinkEdits, Linking, Renames};
        let changed = |path: &str| {
            format!("{path} changed while the files were checked. Nothing was renamed.")
        };
        let at = index
            .at_path(from)
            .filter(|&at| index.items[at].entry.path == from && !index.items[at].is_heading())
            .ok_or_else(|| {
                batch::Refusal::Changed.explain(Path::new(from), batch::Action::Rename)
            })?;
        let seen = index.read_as_seen(from)?.ok_or_else(|| changed(from))?;
        let (old_path, old_stem) = path_and_stem(from);
        let (new_path, new_stem) = path_and_stem(to);
        // A note whose words name the old file name, by link, path or escaped link, in any
        // case: the link words say which notes may, then a cheap test of what the index holds,
        // then a read of each one.
        let candidates = index.linking_candidates(&old_stem.to_lowercase());
        let mut seen_paths = std::collections::HashSet::new();
        let mut sources = HashMap::from([(
            to.to_owned(),
            crate::lookup::NoteFile::of(&index.items[at].entry),
        )]);
        let mut linking = Vec::new();
        let mut kept = Vec::new();
        let links = MovedLinks {
            index,
            at,
            old_path,
            old_stem,
            new_path,
            new_stem,
            bare: false,
            sources: HashMap::new(),
        };
        for source in candidates {
            let item = &index.items[source];
            let path = item.entry.path.as_str();
            if source == at || !item.is_campaign_file() || path == from {
                continue;
            }
            #[cfg(any(test, feature = "test-support"))]
            LINKING_READ.with(|count| count.set(count.get() + 1));
            if !seen_paths.insert(path) {
                continue;
            }
            let in_properties = item
                .entry
                .fields
                .iter()
                .any(|(key, value)| match key.as_str() {
                    Some("splat_world") if item.entry.kind == "world" => {
                        splat::content::uses::world_references(value)
                            .any(|reference| links.names_in_properties(reference))
                    }
                    Some("tags" | "tag" | "aliases" | "alias") => false,
                    _ => links.names_in_properties(value),
                });
            if in_properties && retitle {
                return Err(format!(
                    "{path} uses {old_stem} as a name. Change it to [[{old_stem}]] before renaming the note."
                ));
            }
            if in_properties && index.items[at].is_note() {
                kept.push(Kept {
                    path: path.to_owned(),
                    reason: format!(
                        "Its properties name {old_stem} without a link. Change them to {new_stem} in Obsidian."
                    ),
                });
            }
            sources.insert(path.to_owned(), crate::lookup::NoteFile::of(&item.entry));
            match index.read_as_seen(path) {
                Ok(Some(text)) => linking.push(Linking {
                    root: campaign.path.clone(),
                    path: path.to_owned(),
                    text,
                }),
                Ok(None) => return Err(changed(path)),
                Err(reason) => kept.push(Kept {
                    path: path.to_owned(),
                    reason,
                }),
            }
        }
        // The links decided on this index, and each file's bytes after them: the moved
        // note's own links at its new path, with its bytes from before for the Undo.
        let links = MovedLinks {
            sources,
            bare: index.names_only(new_stem, at),
            ..links
        };
        linking.push(Linking {
            root: campaign.path.clone(),
            path: to.to_owned(),
            text: seen.clone(),
        });
        let link = |path: &str, name: &str| links.link(name, links.sources.get(path));
        let markdown = |path: &str, destination: &str| links.markdown(path, destination);
        let renames = Renames {
            link: &link,
            markdown: Some((&markdown, new_stem)),
        };
        let mut edits = LinkEdits::plan(linking, kept, renames);
        links.timeline(campaign, &mut edits);
        canvas::plan(
            &campaign.path,
            from,
            to,
            index.items[at].entry.id,
            &mut edits,
        );
        Ok(RenamePlan {
            from: from.to_owned(),
            to: to.to_owned(),
            retitled: None,
            seen,
            edits,
        })
    }

    /// The writes of a rename that `plan` decided: the file moves while it holds the bytes the
    /// check read, its text draft follows it, and each linking file is written while it holds
    /// the bytes read (`LinkEdits::write`). The moved file's own links change too, at its new
    /// path, with its bytes from before for the Undo. The work grows with the linking notes, not
    /// with the campaign.
    pub(crate) fn write(
        texts: &texts::Texts,
        campaign: &Campaign,
        plan: RenamePlan,
    ) -> Result<Self, String> {
        let RenamePlan {
            from,
            to,
            seen,
            retitled,
            edits,
        } = plan;
        let title_warning = if let Some(after) = &retitled {
            files::move_retitled(&campaign.path, &from, &to, &seen, after)?
        } else {
            move_note(&campaign.path, &from, &to, &seen, || {})?;
            None
        };
        // The note's text draft follows its file.
        texts.moved(campaign, splat::content::file_id(&seen).whole(), &to);
        let mut links = edits.write(|| Ok(()))?;
        links.report.warn(&to, title_warning.as_deref());
        Ok(Self {
            moved: splat_campaign::changes::Receipt::watch(&campaign.path.join(&to)),
            campaign: campaign.id,
            from,
            to,
            text: seen,
            retitled,
            links,
        })
    }

    /// `plan`, then `write` when the note still holds `seen`: the whole rename at once, for a
    /// test of its rules.
    #[cfg(test)]
    fn apply(
        texts: &texts::Texts,
        campaign: &Campaign,
        (from, to): (&str, &str),
        seen: &str,
        index: Arc<crate::lookup::ContentIndex>,
    ) -> Result<Self, String> {
        let plan = Self::plan(campaign, (from, to), &index)?;
        if plan.seen != seen {
            return Err(batch::Refusal::Changed.explain(Path::new(from), batch::Action::Rename));
        }
        Self::write(texts, campaign, plan)
    }

    /// The words the rename left at the new path, including any link edits.
    fn written(&self, root: &Path) -> &str {
        self.links
            .wrote(root, &self.to)
            .or(self.retitled.as_deref())
            .unwrap_or(&self.text)
    }

    /// The files were read again: each linking file that holds other bytes leaves its Undo.
    pub(crate) fn links_read_again(&mut self) {
        let _ = self.links.check(&crate::design::results::FileEvent::Reload);
    }

    /// Puts back each linking file that still holds what the rename wrote (the moved file's own
    /// links first), then moves the file back. Ok: the words that name each linking file that
    /// changed since, which keeps its words.
    fn undo(&self, texts: &texts::Texts, campaign: &Campaign) -> Result<Option<String>, String> {
        owned(self, campaign)?.undo(texts)
    }

    fn message(&self) -> String {
        let file = self.to.rsplit('/').next().unwrap_or(&self.to);
        let mut words = if self.retitled.is_some() {
            format!(
                "Renamed “{}” to “{}”. Moved the file to {}.",
                path_and_stem(&self.from).1,
                path_and_stem(&self.to).1,
                self.to
            )
        } else {
            format!("The file is now {file}.")
        };
        let boards = self.links.canvases();
        match self.links.files() - boards {
            0 => {}
            1 => words.push_str(" Links in 1 file now name it."),
            files => words.push_str(&format!(" Links in {files} files now name it.")),
        }
        match boards {
            0 => {}
            1 => words.push_str(" Updated 1 canvas."),
            _ => words.push_str(&format!(" Updated {boards} canvases.")),
        }
        // Only one detail belongs on the result line. Copy the full list on demand.
        if let Some(first) = self.links.report.details().next() {
            words.push(' ');
            words.push_str(&first);
            let rest = self.links.report.len() - 1;
            if rest > 0 {
                words.push_str(&format!(" {rest} more."));
            }
        }
        words
    }
}

/// A bare note name must also work in a link.
pub fn valid_note_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains([
            '/', '\\', ':', '*', '?', '"', '<', '>', '|', '#', '^', '[', ']',
        ])
}

/// The file beside `path` for a note named `name`, when the name can be a file name.
fn renamed_path(path: &str, name: &str) -> Option<String> {
    let name = name.trim();
    if !valid_note_name(name) {
        return None;
    }
    let to = match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}.md"),
        None => format!("{name}.md"),
    };
    (to != path && crate::library::note_path_rule(&to).is_none()).then_some(to)
}

/// How a note file moves. `rename` never replaces a file; `link` makes a second name and fails
/// when the target exists; `remove` takes a name away only while its file holds the bytes
/// printed (`file_batch::remove_seen_bytes`). Tests give other ones to stand in for a file system.
struct Moves {
    rename: fn(&Path, &Path) -> std::io::Result<()>,
    link: fn(&Path, &Path) -> std::io::Result<()>,
    /// The removed name's bytes stay at the other name of the same file (`OwnFile::Moved`).
    remove: fn(&Path, &batch::BytesPrint) -> batch::Written,
}

const SYSTEM_MOVES: Moves = Moves {
    rename: |source, target| batch::move_new(source, target),
    link: |source, target| batch::link_new(source, target),
    remove: |path, seen| batch::remove_seen_bytes(path, seen).forget_own(batch::OwnFile::Moved),
};

/// The words when this folder's file system has no move that is safe for an existing file.
const NO_SAFE_MOVE: &str = "Splat cannot rename files safely in this folder, so nothing was moved.";

/// A sync can replace either name after the link. The two files may now differ.
fn two_names(from: &str, to: &str) -> String {
    format!(
        "Splat could remove neither {from} nor {to}. Compare the files. Delete {to} in your file manager only if both files are the same."
    )
}

/// The file system does not offer this kind of move (not a fault of these files).
fn move_unsupported(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Unsupported
        || matches!(
            error.raw_os_error(),
            Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
        )
}

/// Moves a note file within the campaign. It refuses when `from` no longer holds `expected` or
/// a file is at `to`, so it never replaces or loses a file. The move itself never replaces a
/// file either (`RENAME_NOREPLACE`), so a file that arrives at `to` after the check keeps its
/// bytes. Where the file system does not offer that move, a hard link (which also refuses an
/// existing target) and then the removal of the old name move it; where it offers neither, it
/// refuses and nothing moves. `before_move` runs between the checks and the move, for tests.
fn move_note(
    root: &Path,
    from: &str,
    to: &str,
    expected: &str,
    before_move: impl FnOnce(),
) -> Result<(), String> {
    move_note_with(&SYSTEM_MOVES, root, from, to, expected, before_move)
}

fn move_note_with(
    moves: &Moves,
    root: &Path,
    from: &str,
    to: &str,
    expected: &str,
    before_move: impl FnOnce(),
) -> Result<(), String> {
    let source = crate::library::note_path(root, from)?;
    let target = crate::library::note_path(root, to)?;
    if file_fault::read_note(root, from)? != expected {
        return Err(batch::Refusal::Changed.explain(Path::new(from), batch::Action::Rename));
    }
    let exists = || batch::Refusal::Exists.explain(Path::new(to), batch::Action::Rename);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(exists());
    }
    before_move();
    let failed = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            exists()
        } else {
            file_fault::FileFault::write(from, &error).message()
        }
    };
    match (moves.rename)(&source, &target) {
        Ok(()) => Ok(()),
        Err(error) if move_unsupported(&error) => match (moves.link)(&source, &target) {
            // Both names now hold one file. The old name goes, only while it still holds the
            // bytes read (a sync can put a new file there after the link); if it cannot, the new
            // name goes the same way, so nothing moved; if neither can, the DM is told both
            // names and what to do. A folder the system did not confirm counts as done: the
            // rename above has no folder sync either.
            Ok(()) => {
                let seen = batch::BytesPrint::of(expected.as_bytes());
                let why = match (moves.remove)(&source, &seen) {
                    batch::Written::Done(_) | batch::Written::Unsynced(..) => return Ok(()),
                    batch::Written::Refused(reason) => {
                        reason.explain(Path::new(from), batch::Action::Rename)
                    }
                    outcome @ batch::Written::NotRestored { .. } => {
                        outcome.words(&source).unwrap_or_default()
                    }
                };
                match (moves.remove)(&target, &seen) {
                    batch::Written::Done(_) | batch::Written::Unsynced(..) => Err(why),
                    _ => Err(two_names(from, to)),
                }
            }
            Err(error) if move_unsupported(&error) || error.raw_os_error() == Some(libc::EPERM) => {
                Err(NO_SAFE_MOVE.into())
            }
            Err(error) => Err(failed(error)),
        },
        Err(error) => Err(failed(error)),
    }
}

/// World notes and Library entries share identity repair, but keep their own nouns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdentityNoun {
    Note,
    Entry,
}

impl IdentityNoun {
    pub fn of(entry: &Entry) -> Self {
        if entry.kind == "world" {
            Self::Note
        } else {
            Self::Entry
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Entry => "entry",
        }
    }

    fn result(self, filename: &str) -> String {
        format!("{filename} is now a separate {}.", self.word())
    }
}

/// The duplicate-identity repair's one form (M0178), on Library, World and Encounters: the
/// fault is two files that claim one identity, in the warning tone; each file has the repair
/// `Make <file> a separate <noun>` ([`separate_choice`]), with what it leaves as its help line
/// ([`duplicate_consequence`]). Library says it in its footer (a `Notice`), World's reader and
/// Encounters' search in their body (`BodyFault`), with the same words.
pub struct DuplicateIdentity(pub IdentityNoun);

impl design::outcome::Fault for DuplicateIdentity {
    fn severity(&self) -> design::outcome::Severity {
        design::outcome::Severity::NeedsFixing
    }
    fn cause(&self) -> design::outcome::Sentence {
        match self.0 {
            IdentityNoun::Note => crate::sentence!("These two files claim to be the same note."),
            IdentityNoun::Entry => crate::sentence!("These two files claim to be the same entry."),
        }
    }
}

/// The repair of one of the files: `Make <file> a separate note` (or `entry`). The file shows
/// whole: in a narrow reader the words wrap in the action (M0583), never cut.
pub fn separate_choice(noun: IdentityNoun, file: &str) -> design::outcome::ChoiceWords {
    match noun {
        IdentityNoun::Note => crate::choice!("Make {} a separate note", file),
        IdentityNoun::Entry => crate::choice!("Make {} a separate entry", file),
    }
    .whole_objects()
}

/// The help line under a World note's repair: what its existing links keep. A duplicate of
/// another kind can leave a World note with only its own path, so the first repair may have no
/// other file to name.
fn links_consequence(paths: &[String], at: usize) -> Option<design::outcome::Sentence> {
    let other = if at == 0 { paths.get(1) } else { paths.first() }?;
    Some(duplicate_consequence(KeptBy::Links, other, at == 0))
}

/// What still points at the identity, which a repair's help line names.
pub enum KeptBy<'a> {
    /// The encounters that use the entry, by name.
    Encounters(&'a [String]),
    /// The links to the note.
    Links,
}

/// What a file's repair leaves the identity's users with (ruling M8, its help line): the first
/// file's repair keeps them on the other file (`keeps`), the others move them to `remaining`.
pub fn duplicate_consequence(
    kept: KeptBy<'_>,
    remaining: &str,
    keeps: bool,
) -> design::outcome::Sentence {
    match kept {
        KeptBy::Encounters(users) => {
            let names = crate::library::name_list(users);
            match (keeps, users.len()) {
                (true, 1) => crate::sentence!("{} keeps {}.", names, remaining),
                (true, _) => crate::sentence!("{} keep {}.", names, remaining),
                (false, _) => crate::sentence!("{} will then use {}.", names, remaining),
            }
        }
        KeptBy::Links if keeps => crate::sentence!("Existing links keep {}.", remaining),
        KeptBy::Links => crate::sentence!("Existing links will then use {}.", remaining),
    }
}

pub fn new_identity(
    texts: &texts::Texts,
    campaign: &Campaign,
    copy: &DuplicateCopy,
) -> Result<(Change, Uuid), String> {
    let expected = copy.in_campaign(campaign)?;
    let relative = copy.path();
    let id = crate::hermetic::new_uuid();
    let mut noun = None;
    let written = texts.write(campaign, relative, expected, |before| {
        // The other copy keeps its identity and any rename draft on that identity.
        let (entry, after) = copy.separate(before, id)?;
        noun = Some(IdentityNoun::of(&entry));
        Ok(after)
    })?;
    let noun = noun.ok_or("This note could not be read.")?;
    let word = noun.result(
        Path::new(relative)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref(),
    );
    Ok((
        written.change(campaign.id, relative, word, ChangeKind::Identity(noun))?,
        id,
    ))
}

pub fn repair_in_world(path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| Entry::parse("note.md", &text).ok())
        .is_some_and(|entry| entry.kind == "world")
}

// --- Reading.

/// What a run can tell a reader. `None` means that no run is open.
pub type RunSides = Option<Vec<String>>;

pub struct Join {
    pub owner: JoinOwner,
    pub group: Arc<RunGroup>,
    pub total: Option<i64>,
    /// The NPC just saved a stat block, so the index is out of date.
    pub saved: bool,
}

/// What pressing something in a reader asks for.
pub enum Go {
    Item(usize, Option<String>),
    /// A link to its own note (`[[#Ford]]`), at the heading it names: the file the link is
    /// written in, which the reader shows. The index may not hold that file, or may know its id
    /// by another file (a sync copy), so the rule never looks it up by id.
    Own(Option<String>),
    Many(Vec<usize>, Option<String>),
    Missing(String),
    Timeline(String),
    Reload(Uuid),
    Join(Join),
}

/// What only the page holding a reader can do.
pub enum Nav {
    Item(usize),
    /// A link to a note that does not exist. The DM may want to create it.
    Missing(String),
    Reload(Uuid),
    /// A file moved. Refresh its path and the other notes whose links followed it.
    Renamed(Uuid),
    /// A linked note started this action. Refresh the changed file and return to its caller.
    Return {
        changed: Uuid,
        show: Uuid,
    },
}

/// Pending join choices belong to a note in one run. A reloaded index can move a creature.
type JoinOwner = (Option<(Uuid, Uuid)>, Uuid);

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Adding {
    stat_block: Option<Uuid>,
    save: bool,
    side: String,
    initiative: String,
}

impl Adding {
    /// The form for an NPC with no stat block to join the run: the enemies' side when the run
    /// has one or none, else the run's first side.
    fn new(item: &Item, index: &ContentIndex, sides: Option<&[String]>) -> Self {
        let sides = sides.unwrap_or_default();
        Self {
            stat_block: index
                .world_target(&item.entry, "creature")
                .map(|at| index.items[at].entry.id),
            save: true,
            side: if sides.is_empty() || sides.iter().any(|side| side == "enemies") {
                "enemies".to_owned()
            } else {
                sides[0].clone()
            },
            ..Default::default()
        }
    }
}

/// One index generation's source-line lookup, and the entry without the flags drawn below the
/// file line.
struct GroupFault {
    id: Uuid,
    generation: u64,
    /// The Part of list on disk that could not be read.
    unread: Option<fields::Unread>,
    /// Every other value not read, as the reader words it, with a long value cut, then whole.
    /// They sit with the Part of reason.
    notices: Vec<(String, String)>,
    /// The entry for the shared reader, without its flags, with its own version: the reader
    /// keeps what it makes of it by that revision. None when it has none.
    entry: Option<FaultEntry>,
}

/// The kind of the Part of flag, which World shows with its Change action.
const PART_OF: FlagKind = FlagKind::Unread(Field::PartOf);

/// Where a reader shows an entry's status: once (ruling R9, N9). A campaign entry whose reader
/// draws the editable Status row shows its status there, and its kind line has none
/// (`NPC · Campaign`); every other entry keeps its status on the kind line. The kind line's words
/// and the Status row both come from this one value, so the two can never both show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReaderStatus {
    /// The Status row shows it, with its Change.
    Row,
    /// The kind line shows it (`NPC · alive`), or the entry has none.
    KindLine,
}

impl ReaderStatus {
    /// The place for this entry's status. `campaign` is the campaign whose entries the reader
    /// may change. An editable note always offers a Status row, even when empty.
    pub fn of(item: &Item, index: &ContentIndex, campaign: bool) -> Self {
        let entry = &item.entry;
        let set = !status(entry).trim().is_empty();
        let row = if entry.kind != "world" || !campaign || !item.is_private() {
            false
        } else if index.duplicate_world.contains_key(&entry.path) {
            // A duplicate note's read-only values have their own Status line.
            set
        } else {
            true
        };
        if row { Self::Row } else { Self::KindLine }
    }

    /// The kind line's first words: the entry's kind, with its status only when no Status row
    /// shows it. A duplicate note's line names its file, not the fault its row names, so it
    /// takes the plain kind and status (`subtitle`), not its row's words.
    pub(crate) fn kind_words(self, item: &Item, duplicate: bool) -> String {
        match self {
            Self::Row => type_label(&world_type(&item.entry)),
            Self::KindLine if duplicate => crate::library::presentation::subtitle(&item.entry),
            Self::KindLine => item.subtitle.clone(),
        }
    }
}

/// A value the reader could not read, as the shared reader says it (`src/library/view.rs`):
/// the sentence with a long value cut, then whole.
fn flag_words(flag: &splat::content::layout::Flag) -> (String, String) {
    (copy_words(flag.short_message()), copy_words(&flag.message))
}

/// The one copy of an unread warning's words, made when its fault is cached. The reader draws
/// from a borrow, so an unchanged frame makes none.
pub(super) fn copy_words(words: &str) -> String {
    words.to_owned()
}

/// A faulted entry without its flags, shared with its readers and known by its revision.
pub type FaultEntry = std::sync::Arc<crate::design::memo::Revised<Entry>>;

impl GroupFault {
    /// The flags of `entry` other than the Part of one, and the entry without any flags.
    fn flags(
        entry: &Entry,
        unread: Option<&fields::Unread>,
    ) -> (Vec<(String, String)>, Option<FaultEntry>) {
        if entry.flags.is_empty() {
            return (Vec::new(), None);
        }
        let notices = entry
            .flags
            .iter()
            // The Part of flag is the one with its line and kind; another flag can share a line.
            .filter(|flag| {
                unread.is_none_or(|unread| unread.line != flag.line || flag.kind != PART_OF)
            })
            .map(flag_words)
            .collect();
        let mut entry = entry.clone();
        entry.flags.clear();
        (
            notices,
            Some(std::sync::Arc::new(crate::design::memo::Revised::new(
                entry,
            ))),
        )
    }
}

/// A new id for a lost Log draft's notice, so two notices from one entry stay apart. A
/// result's place in a footer is its `design::ResultOrder`.
pub fn next_order() -> u64 {
    static ORDER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    ORDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// A reader's open `Add to Log` fields, by campaign and note. A change of its keys (a field
/// opens or closes) takes a new stamp, so the other reader rebuilds its copy of the keys only
/// then (`Reader::sync_forms`), not on each pass. Typing in a field keeps the stamp.
#[derive(Default)]
struct LogFields {
    fields: HashMap<LogKey, LogField>,
    parked: HashMap<LogKey, Vec<LogField>>,
    /// 0 for none ever opened; else a stamp from `next_order`, new at each change of the keys.
    keys: u64,
    /// The campaign, session listing and open fields last checked for session renames.
    links_from: Option<(Uuid, u64, u64)>,
}

impl LogFields {
    /// The field of this note, opened empty when it is not open.
    fn open(&mut self, key: LogKey) -> &mut LogField {
        if !self.fields.contains_key(&key) {
            self.keys = next_order();
        }
        self.fields.entry(key).or_default()
    }

    fn all(&self) -> impl Iterator<Item = (&LogKey, &LogField)> {
        self.fields.iter().chain(
            self.parked
                .iter()
                .flat_map(|(key, lines)| lines.iter().map(move |line| (key, line))),
        )
    }

    fn all_mut(&mut self) -> impl Iterator<Item = (&LogKey, &mut LogField)> {
        self.fields.iter_mut().chain(
            self.parked
                .iter_mut()
                .flat_map(|(key, lines)| lines.iter_mut().map(move |line| (key, line))),
        )
    }

    fn switch(&mut self, key: LogKey, mut next: LogField) {
        next.field.focus = true;
        let mut old = std::mem::replace(self.open(key), next);
        if !old.field.words.is_empty() {
            old.field.focus = false;
            old.select = false;
            old.offer = None;
            self.parked.entry(key).or_default().push(old);
        }
        self.links_from = None;
    }

    fn remove(&mut self, key: &LogKey) -> Option<LogField> {
        let removed = self.fields.remove(key);
        if let Some(next) = self.parked.get_mut(key).and_then(Vec::pop) {
            self.fields.insert(*key, next);
            return removed;
        }
        self.parked.remove(key);
        if removed.is_some() {
            self.keys = next_order();
        }
        removed
    }

    /// The words and state of an open field; its keys stay.
    fn get_mut(&mut self, key: &LogKey) -> Option<&mut LogField> {
        self.fields.get_mut(key)
    }

    #[cfg(test)]
    fn clear(&mut self) {
        if !self.fields.is_empty() {
            self.keys = next_order();
        }
        self.fields.clear();
        self.parked.clear();
    }
}

impl std::ops::Deref for LogFields {
    type Target = HashMap<LogKey, LogField>;
    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Rebuilds of a reader's copy of the other reader's Log keys, on this thread.
    pub(crate) static LOG_KEY_SHARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times a reader read a file on disk to check a result or a kept form (layout PR
    /// 9b-R1c's proof: none on a quiet frame).
    pub static READER_FILE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Lookup's and the World page's reader, and its controls for the item on show.
/// What a reader holds for the DM that no reset of the reader may drop: the DM's typed words,
/// and the results whose end events are their own (`Kept::ENDS`). Lookup's Clear and World's
/// campaign reset replace the reader, and both carry this whole (`Reader::clear`,
/// `Reader::keep_log_lines`), so a new field here is kept by both at once (review of PR 333).
/// Each result shows only in its own campaign, so it can outlive a campaign change.
pub struct Held {
    /// Each open `Add to Log` field, by its entry and the session it was opened in. Its words
    /// wait while the reader shows another entry. Recovery keeps the stamp of a done scene.
    log_fields: LogFields,
    /// The Log lines whose entry is gone, for the footer, until the DM dismisses each.
    gone_log_lines: Vec<GoneLog>,
    /// Log lines the DM dismissed with their typed words, each with its Undo (ruling R3): the
    /// only copy of those words.
    dismissed: design::Results<GoneOwner, DismissedLog>,
    dismissed_rows: design::results::FooterIndex<Uuid>,
    /// The kept results with an Undo, one of each kind (`Slot`), each with its order. A
    /// discarded draft's Undo holds the only copy of its words.
    results: kept::Kept,
    /// Both handles belong to the window, even when a reader resets.
    texts: texts::Texts,
    renames: rename_file::Renames,
    /// This reader's number: the reader that pressed a file rename takes its answer.
    number: u64,
}

impl Held {
    fn new(texts: texts::Texts, renames: rename_file::Renames) -> Self {
        Self {
            log_fields: LogFields::default(),
            gone_log_lines: Vec::new(),
            dismissed: design::Results::default(),
            dismissed_rows: Default::default(),
            results: kept::Kept::default(),
            texts,
            renames,
            number: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
        }
    }
}

pub struct Reader {
    /// Secondary files of a field change and files of a rename, in either direction.
    written_files: crate::lookup::Changed,
    draft_editor: splat_content::recovery::Editor,
    field_checkpoint: splat_content::recovery::Checkpoint<recovery::ReaderStamp>,
    /// What the reader holds for the DM across every reset (`Held`).
    held: Held,
    showing: Option<Uuid>,
    /// Also show the latest reminder receipt on the note where the DM started.
    linked_reminder: Option<NoteOwner>,
    /// A shortcut to the last added member's own result, while it still applies.
    linked_member: Option<NoteOwner>,
    focus_text: Option<Uuid>,
    inline: inline::Fields,
    /// Pending field conflicts and recovered drafts, by note.
    edits: edit::EditForms,
    /// A field of the reader that owns Escape (Log, Status or Text) had
    /// the keyboard when the reader last drew (`set_fields_focused`).
    form_focused: bool,
    pub compact: bool,
    other_types: HashMap<Uuid, String>,
    adding: std::collections::BTreeMap<JoinOwner, Adding>,
    /// The campaign's unfinished links. A picker only selects which draft is visible.
    creations: std::collections::BTreeMap<(Uuid, &'static str), model::FieldCreation>,
    picker: Option<Picker>,
    /// The form closed with nothing to write: the note's path and its text, while it reads so.
    kept: Option<(String, String)>,
    /// The index's load at which the reader last compared its files on disk (a change's result,
    /// the kept form): the disk is read again only when a new load may hold an outside edit
    /// (layout PR 9b-R1c), never on a quiet frame.
    disk_checked: Option<u64>,
    error: Option<String>,
    /// Source lookup is cached by note and index generation, including repairs and moves.
    group_fault: Option<GroupFault>,
    group_error: bool,
    /// The refused Part of write could not read the note at all (no permission, not text), so
    /// no editor can open it either: its error has no `Edit in Obsidian` link.
    group_error_unread_file: bool,
    /// A link that matches several files, waiting for the DM to choose.
    many: Option<LinkChoice>,
    /// The note whose place chooser is open.
    place_choices_open: Option<Uuid>,
    /// A link choice may have to wait for the new note's first frame.
    passage: Option<(Option<Uuid>, Passage)>,
    /// What only the app can do, for it to take after this reader draws.
    pub join: Option<Join>,
    /// `Start fight` in the header, for the app to take after this reader draws.
    pub start_fight: Option<StartFight>,
    /// `Add to fight` on the title line of a creature's or an NPC's reader while a run is open
    /// (round 27 FJ5, round 28 FJ7), for the app to take after this reader draws, through the
    /// run's own add.
    pub add_to_fight: Option<AddToFight>,
    /// The campaign and the run that are open now, which the app sets each frame. A refusal
    /// of `Add to fight` belongs to them.
    pub run_owner: Option<(Uuid, Uuid)>,
    /// Why the run refused `Add to fight` for one entry, with its owner. It shows in the footer
    /// while that entry is open; a successful retry, the run's close and a campaign change end
    /// it (review of PR 300).
    add_refusal: Option<Refusal>,
    /// Why no fight can start now, as the encounter editor's `Start fight` says it.
    pub start_blocked: Option<&'static str>,
    /// The encounter editor is the page beside this reader: its own primary `Start fight` is the
    /// one there, so the header offers none.
    pub beside_editor: bool,
    pub open_timeline: Option<String>,
    pub sides: RunSides,
    pub in_run: std::collections::BTreeMap<Uuid, (usize, Option<i64>)>,
    pub select_run: Option<usize>,
    /// The session being played, as a Log line names it: `[[Session 1]]`. None when no
    /// session is being played (`played_session`).
    pub played: Option<String>,
    pub played_id: Option<Uuid>,
    /// The campaign's day on the Timeline's clock, when the clock has one.
    pub day: Option<u64>,
    /// The entries whose edit form is open in the other reader (Lookup's, or the World
    /// page's). Their Log field waits too, so Splat never makes its own disk conflict.
    pub edited_elsewhere: imbl::HashSet<Uuid>,
    /// The other reader's open Log fields, by campaign and note. An edit form here holds them
    /// back too, so its save row says so (ruling Q-t): the waiting state is the two readers'.
    pub logs_elsewhere: std::collections::HashSet<LogKey>,
    /// The other reader's `LogFields` stamp that `logs_elsewhere` was copied from.
    logs_elsewhere_from: u64,
    /// The note whose edit form the other reader drew in its last frame. Its save row explains
    /// a waiting Log field, so this reader's footer does not say it again.
    pub form_shown_elsewhere: Option<Uuid>,
    /// The note whose edit form this reader drew in the last frame (`draft_view`); each frame
    /// starts with none (`begin_draw`).
    form_drawn: Option<Uuid>,
    /// Whether the entry on show has prose, for the entry and the index's load: its body is
    /// parsed for it once, not in every frame (layout PR 9b-R1a).
    prose: Option<(Uuid, u64, bool)>,
    /// The place loop's warning of the entry on show, for the entry and the index's load: made
    /// once, not in every frame (#1100).
    loop_words: Option<(Uuid, u64, Option<String>)>,
    /// A test holds the file rename's check in flight: no frame takes its answer, and the
    /// harness does not wait for it.
    #[cfg(any(test, feature = "test-support"))]
    pub hold_rename: bool,
}

/// A reader's `Add to fight`: what joins the open run, by the run's own add
/// (`Run::add_entry_to_fight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddToFight {
    /// The entry on show, a creature or an NPC: a refusal is its own.
    pub entry: Uuid,
    /// The stat block that joins.
    pub stat_block: Uuid,
    /// The entry is an NPC, who joins under their own name with that stat block.
    pub npc: bool,
}

/// Why the run refused a reader's `Add to fight`, and whose refusal it is.
#[derive(Clone, Debug, PartialEq)]
struct Refusal {
    /// The campaign and the run that refused.
    owner: (Uuid, Uuid),
    /// The entry whose `Add to fight` was refused.
    entry: Uuid,
    cause: AddFailure,
}

#[derive(Clone, Debug, PartialEq)]
enum AddFailure {
    RunFile,
    Command(String),
}

/// A result that the World page owns, drawn by the reader in the one place for results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageResult {
    Repaired,
    /// A generated NPC that Discard let go, by name, with `Undo discard`.
    Discarded(String),
}

impl PageResult {
    /// The page's result as a footer outcome. Its Undo is the page's (`FooterAct::Page`).
    pub fn outcome(&self) -> KeptOutcome<FooterAct> {
        match self {
            Self::Repaired => Said::new(crate::sentence!("Note repaired.")).into(),
            Self::Discarded(name) => discarded_outcome(name, FooterAct::Page),
        }
    }
}

/// `<name> draft discarded.` with `Undo discard of <name>`, the name every discarded draft's
/// Undo has in the app; its visible label gives way by whole words where the footer is narrow.
pub fn discarded_outcome(name: &str, act: FooterAct) -> KeptOutcome<FooterAct> {
    KeptOutcome::Notice(
        Notice::new(crate::design::outcome::discarded_draft(name)),
        UndoStep::of(Verb::Discard, name).pressed_as(act),
    )
}

/// Whose an `Add to Log` field is: the campaign and the entry's ID, nothing else. A copied note
/// in another campaign has the same entry ID, so the campaign is part of the key, and the words
/// never reach another campaign's note. The stamp travels with the field so a change of session cannot hide or redate words.
pub(crate) type LogKey = (Uuid, Uuid);

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum GoneField {
    Status,
    When,
    Until,
    Detail(InlineField),
    Log,
}

/// The typed words of a field whose entry is gone: the footer says them, with `Copy text`,
/// until the DM dismisses them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GoneLog {
    field: GoneField,
    /// This notice's own number, so two drafts lost from one entry stay two notices.
    id: u64,
    /// The campaign of the entry: the notice shows only there.
    campaign: Uuid,
    name: String,
    /// The words as the DM typed them, byte for byte, for `Copy text`.
    words: String,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct LogStamp {
    session: Option<Uuid>,
    link: Option<String>,
    day: Option<u64>,
}

impl LogStamp {
    fn words(self) -> Option<String> {
        match (self.link, self.day) {
            (Some(link), Some(day)) => Some(format!("{link}, Day {day}")),
            (Some(link), None) => Some(link),
            (None, Some(day)) => Some(format!("Day {day}")),
            _ => None,
        }
    }
}

/// One open `Add to Log` field: its words, and whether its next draw selects them.
#[derive(Default)]
struct LogField {
    /// An incoming request is not a draft until the DM chooses it.
    offer: Option<Box<LogField>>,
    moved: Option<stories::Reminder>,
    field: design::AddField,
    check: Option<recovery::LogCheck>,
    /// The entry's name, for the warnings that list unsaved work.
    name: String,
    /// The words came from a done scene, so typing replaces them and Enter keeps them.
    select: bool,
    source: LogSource,
    stamp: Option<LogStamp>,
    from: Option<Uuid>,
}

/// A draft keeps its source until the DM clears the words or closes the composer.
// Keep the existing draft values for a manual line (null) and a scene (id and link).
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum LogSource {
    #[default]
    Manual,
    Scene(SceneSession),
    Reminder(stories::Reminder),
}

/// The session a done scene's Log line names: the session's id, and the link to its note as
/// the note is named now (`Reader::relink_log_sessions` follows a rename).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SceneSession {
    pub id: Uuid,
    pub link: String,
}

/// Where a reader's title-line actions go (round 27, one rule for World, Lookup and the
/// encounter editor's header): `None` when the measured title, the `L` gap and every action
/// with its word fit in `room`, so they follow the title on its line, `XS` apart. Else the row,
/// under the title, of each action: all of them move together, in order, on one row when that
/// row fits in `line`, the width under the title. Only when it does not fit does it wrap, at
/// whole actions, each row filled from the left with as many as fit. An action never goes
/// away and never loses its word, whatever the length of the name. `title` is the title's measured width, `widths`
/// each action's own.
pub fn title_line_rows(room: f32, line: f32, title: f32, widths: &[f32]) -> Option<Vec<usize>> {
    // The one decision lives in the design system (`design::title_placement`); the reader's
    // first action is quiet, so its icon sits `L` after the title.
    match design::title_placement(title, design::title_lead_in(true), widths, room, line) {
        design::TitlePlacement::OnTitle => None,
        design::TitlePlacement::Under(rows) => Some(
            rows.iter()
                .enumerate()
                .flat_map(|(row, range)| range.clone().map(move |_| row))
                .collect(),
        ),
    }
}

/// What a reader pane's footer can press. A kept result's press comes with its ticket, and the
/// store it came from acts by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FooterAct {
    /// The note's creation, shared by World and Lookup.
    UndoCreation(Uuid),
    UndoLinks,
    UndoNewForm,
    UndoNameDraft,
    UndoAnswerDraft,
    UndoThreadDraft,
    CopyLinkingFiles(Arc<str>),
    OpenLinkingFile(Uuid),
    MoreLinkingFiles(usize),
    UndoDelete,
    DeletedPage(bool),
    CopyKeptLinks,
    /// The Undo of a result of the reader's store (`Reader::results`).
    Undo,
    /// The page result's Undo: the World page's store.
    Page,
    /// `Undo remove` of a row of a tracker's history: the trackers own it.
    Trackers,
    /// `Copy text` of a Log line whose entry is gone, by its notice.
    GoneCopy(u64),
    /// The close icon of that notice: its typed words go, with an Undo (ruling R3).
    GoneDismiss(u64),
    /// The Undo of a dismissed Log line (`Reader::dismissed`).
    UndoDismiss,
    /// `Copy text` of a draft whose note is gone, by the note's ID.
    LostCopy(Uuid),
    /// `Discard draft` of a draft whose note is gone, by the note's ID.
    LostDiscard(Uuid),
    /// `Copy draft text` of a world entry's text whose note no editor shows now, by its ID.
    TextCopy(Uuid),
    /// `Discard draft` of that text, by the note's ID.
    TextDiscard(Uuid),
    /// `Undo tick` of an open question: the World page's ticks.
    Untick,
    UndoThread,
    /// `Edit in Obsidian` of the file the error names.
    OpenEditor(std::path::PathBuf),
}

/// Trackers can draw in Lookup and in a note's reader without giving those screens its state.
pub trait TrackerUi {
    fn history_footer<'f>(
        &self,
        note: Uuid,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterAct>,
    );
    /// The last Remove's Undo, by the press's ticket (M-S0.4).
    fn undo_remove(&mut self, ticket: Option<design::results::Ticket>);
}

/// Whose a World note's kept result is: the campaign whose folder holds the note, and the
/// note's identity and path there. Only `of` makes one, from the item on screen, so no code
/// keys a result by a bare relative path: a package's entry, or another note at the same path,
/// is another owner.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NoteOwner {
    campaign: Uuid,
    id: Uuid,
    path: String,
}

impl NoteOwner {
    /// The owner of `item`, a note of `campaign`'s own folder. None for what World never
    /// writes (a package's or a built-in entry, a heading).
    pub(crate) fn of(item: &Item, campaign: &Campaign) -> Option<Self> {
        (item.is_private() && !item.is_heading()).then(|| Self {
            campaign: campaign.id,
            id: item.entry.id,
            path: item.entry.path.clone(),
        })
    }

    /// The same note after its file moved to `to` (`Rename the file`).
    fn moved_to(&self, to: &str) -> Self {
        Self {
            path: to.to_owned(),
            ..self.clone()
        }
    }
}

/// The owners of the reader's kept results: a later result of an owner replaces the earlier
/// (`Results::record`). A note's own results are one per note (`Note`, `Discarded`,
/// `Recovery`). A reader is one pane (World's or Lookup's), so its results are its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Slot {
    /// The last action on one note (`NoteOwner`): a value, edit-form, row, Log or roll-table
    /// change, a name change or a file rename. One per note, so an action on another note
    /// leaves it (#1160); the next action on this note replaces it.
    Note(NoteOwner),
    Identity,
    /// An edit draft that Discard let go: its campaign and note.
    Discarded(Uuid, Uuid),
    /// An edit draft that a disk conflict's Reload replaced.
    Reloaded(Uuid, Uuid),
    /// A recovery of a world entry's text (`recovery`): one per kind, campaign and note, so
    /// each note keeps its own Undo.
    Recovery(Recovery, Uuid, Uuid),
}

impl Slot {
    /// The campaign whose files the owner's result is about, if one.
    fn campaign(&self) -> Option<Uuid> {
        match self {
            Self::Note(owner) => Some(owner.campaign),
            Self::Discarded(campaign, _)
            | Self::Reloaded(campaign, _)
            | Self::Recovery(_, campaign, _) => Some(*campaign),
            Self::Identity => None,
        }
    }

    /// The campaign on any of whose notes the owner's result may show (a text or an edit draft
    /// let go, whose note may be gone), if so.
    fn shows_anywhere_in(&self) -> Option<Uuid> {
        match self {
            Self::Discarded(campaign, _) | Self::Recovery(Recovery::Discard, campaign, _) => {
                Some(*campaign)
            }
            _ => None,
        }
    }
}

/// What a recovery of a world entry's text did (`Slot::Recovery`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Recovery {
    Log,
    Inline(InlineField),
    Link(&'static str),
    Discard,
    Reload,
    Overwrite,
}

/// The one slot of a recovery result: per kind, campaign and note. Every kind of recovery takes
/// its slot here, so none shares one with another note's.
fn recovery(kind: Recovery, campaign: Uuid, id: Uuid) -> Slot {
    Slot::Recovery(kind, campaign, id)
}

design::results::result_scope!(Slot, ());

/// A kept result of the reader, with what its Undo needs. Each shows only on its own campaign's
/// note (`NoteOwner`). End events: its own Undo; the next action on its note (`Slot::Note`); a
/// change of its file (`Reader::check_disk`); the owner's ends that `Reader::end` names (an
/// Edit of its note, a repair). Another note opening leaves it.
enum ReaderResult {
    Change(NoteOwner, Change),
    FileRename(NoteOwner, FileRename),
    Name(NoteOwner, Change),
    /// The campaign it was made in, and the change.
    Identity(Uuid, Change),
    /// The entry and the draft let go.
    Discarded(Uuid, Box<edit::EditDraft>),
    LogDiscarded(LogKey, Box<LogField>),
    InlineDiscarded(LogKey, InlineDraft),
    LinkDiscarded(LogKey, &'static str, model::FieldCreation),
    /// The entry whose open draft Reload replaced; the draft keeps what Undo brings back.
    Reloaded(Uuid, Uuid),
    /// The campaign and the entry whose text Reload replaced; the text's draft keeps what Undo
    /// brings back (`texts::Texts::undo_reload`).
    TextReloaded(Uuid, Uuid),
    /// A world entry's text let go, whole, for its `Undo discard` (`texts::Texts::restore`).
    TextDiscarded(texts::Discarded),
    /// `Overwrite with my draft` of a world entry's text (its campaign and note), with its Undo.
    TextOverwritten(Uuid, Uuid, Change),
}

impl design::results::Kept for ReaderResult {
    type Owner = Slot;
    // A reload keeps every result; a file rename's linking file that holds other bytes
    // leaves its Undo (`Reader::check_disk`).
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Slot {
        match self {
            Self::Change(owner, _) | Self::Name(owner, _) | Self::FileRename(owner, _) => {
                Slot::Note(owner.clone())
            }
            Self::Identity(..) => Slot::Identity,
            Self::Discarded(id, draft) => Slot::Discarded(draft.campaign, *id),
            Self::LogDiscarded((campaign, id), _) => recovery(Recovery::Log, *campaign, *id),
            Self::InlineDiscarded((campaign, id), draft) => {
                recovery(Recovery::Inline(draft.field), *campaign, *id)
            }
            Self::LinkDiscarded((campaign, id), key, _) => {
                recovery(Recovery::Link(key), *campaign, *id)
            }
            Self::Reloaded(campaign, id) => Slot::Reloaded(*campaign, *id),
            Self::TextReloaded(campaign, id) => recovery(Recovery::Reload, *campaign, *id),
            Self::TextDiscarded(discarded) => {
                recovery(Recovery::Discard, discarded.campaign(), discarded.id())
            }
            Self::TextOverwritten(campaign, id, _) => recovery(Recovery::Overwrite, *campaign, *id),
        }
    }
}

/// A Log line the DM dismissed with its typed words: its Undo puts the notice back.
pub(crate) struct DismissedLog(pub GoneLog);

/// One dismissed Log line, by its notice's number, in its campaign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GoneOwner {
    campaign: Uuid,
    id: u64,
}

design::results::result_scope!(GoneOwner, campaign: Uuid);

impl design::results::Kept for DismissedLog {
    type Owner = GoneOwner;
    const ENDS: design::results::Ends = design::results::Ends {
        owner_changed: design::results::OwnerChanged::Stays,
        disk_changed: design::results::DiskChanged::Stays,
        press: design::results::Press::Undo,
    };
    fn owner(&self) -> GoneOwner {
        GoneOwner {
            campaign: self.0.campaign,
            id: self.0.id,
        }
    }
}

/// Words the app made from the DM's own (a name, a value, a file's error) as one sentence: the
/// counted escape for words from outside.
#[allow(
    clippy::disallowed_methods,
    reason = "the words hold the DM’s names and values, or the system’s error"
)]
pub fn said(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Done."))
}

/// A reader's fault for its footer, by kind: it gives the tone.
pub enum ReaderFault {
    /// The last action did not write (a refused or failed write, a file that cannot be read).
    Action(String),
    /// Typed words that wait: a Log line whose entry is gone, a draft whose note is gone.
    Waiting(String),
    /// What the DM fixes before it counts, in the reader's body (M20): an unread value, a name
    /// that is not its file's, the index's warning on this note.
    Fix(Sentence),
    /// A note that cannot be read, in place of its page (its fault and the recovery steps).
    Unreadable(String),
}

impl Fault for ReaderFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Action(_) => Severity::NotSaved,
            Self::Waiting(_) | Self::Fix(_) => Severity::NeedsFixing,
            Self::Unreadable(_) => Severity::CannotRead,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Action(words) | Self::Waiting(words) | Self::Unreadable(words) => said(words),
            Self::Fix(words) => words.clone(),
        }
    }
}

struct LinkChoice {
    generation: u64,
    positions: Vec<usize>,
    words: String,
    heading: Option<String>,
}

/// A reader with drafts of its own, for a test without a window. A window binds its readers
/// (`texts::WorldNotes::reader`), so the app's build has no reader with a second store.
#[cfg(any(test, feature = "test-support"))]
impl Default for Reader {
    fn default() -> Self {
        texts::WorldNotes::default().reader()
    }
}

impl Reader {
    pub fn end_superseded(&mut self) {
        self.held.results.end_superseded();
    }

    fn new(texts: texts::Texts, renames: rename_file::Renames) -> Self {
        Self {
            written_files: Default::default(),
            draft_editor: Default::default(),
            field_checkpoint: Default::default(),
            held: Held::new(texts, renames),
            showing: None,
            linked_reminder: None,
            linked_member: None,
            focus_text: None,
            inline: Default::default(),
            edits: Default::default(),
            form_focused: false,
            compact: false,
            other_types: Default::default(),
            adding: Default::default(),
            creations: Default::default(),
            picker: None,
            kept: None,
            disk_checked: None,
            error: None,
            group_fault: None,
            group_error: false,
            group_error_unread_file: false,
            many: Default::default(),
            place_choices_open: None,
            passage: None,
            join: None,
            start_fight: None,
            add_to_fight: None,
            run_owner: None,
            add_refusal: None,
            start_blocked: None,
            beside_editor: false,
            open_timeline: None,
            sides: Default::default(),
            in_run: Default::default(),
            select_run: None,
            played: None,
            played_id: None,
            day: None,
            edited_elsewhere: Default::default(),
            logs_elsewhere: Default::default(),
            logs_elsewhere_from: 0,
            form_shown_elsewhere: None,
            form_drawn: None,
            prose: None,
            loop_words: None,
            #[cfg(any(test, feature = "test-support"))]
            hold_rename: false,
        }
    }

    /// The window shares body drafts and guards on changes to note identity.
    pub fn texts(&self) -> &texts::Texts {
        &self.held.texts
    }

    pub fn recover_texts(&self, drafts: &mut splat_content::recovery::Drafts, campaign: &Campaign) {
        self.held.texts.recover(drafts, campaign);
    }

    pub fn has_name_draft(&self, campaign: Uuid, note: Uuid) -> bool {
        self.held.texts.has_name_draft(campaign, note)
    }

    /// A tick and its Undo both check the line against the note after saving its text.
    pub fn write_question(
        &self,
        campaign: &Campaign,
        item: &Item,
        (at, moved): (usize, bool),
        line: &str,
        answer: &str,
        done: bool,
    ) -> Result<(), String> {
        let entry = &item.entry;
        self.held
            .texts
            .write(campaign, &entry.path, entry.id, |before| {
                if moved && done && checks::unique_task(before, line) != Some(at) {
                    return Err(
                        "The question changed or appears more than once. Check the note.".into(),
                    );
                }
                checks::decide_file(before, at, line, answer, done).ok_or_else(|| {
                    format!(
                        "This question changed in {}. Nothing was written.",
                        entry.name
                    )
                })
            })
            .map(|_| ())
    }

    /// `Overwrite with my draft` of a world entry's text wrote: its result, with its Undo.
    pub fn text_overwritten(&mut self, campaign: Uuid, id: Uuid, change: Change) {
        self.error = None;
        self.held
            .results
            .record(ReaderResult::TextOverwritten(campaign, id, change));
    }

    /// `Use disk version` of a world entry's text: its notice, with `Undo reload`.
    pub fn text_reloaded(&mut self, campaign: Uuid, id: Uuid) {
        self.error = None;
        self.held
            .results
            .record(ReaderResult::TextReloaded(campaign, id));
    }

    /// A choice about a world entry's text could not be made: why, in the footer.
    pub fn text_refused(&mut self, error: String) {
        self.error = Some(error);
    }

    /// The run refused `Add to fight` for `entry`: its reason waits in the footer, owned by the
    /// campaign and run open now (`run_owner`). No other error changes.
    pub fn refuse(&mut self, entry: Uuid, reason: String, problem: Option<String>) {
        self.add_refusal = self.run_owner.map(|owner| Refusal {
            owner,
            entry,
            cause: if problem.as_ref() == Some(&reason) {
                AddFailure::RunFile
            } else {
                AddFailure::Command(reason)
            },
        });
    }

    pub fn has_pending_join(&self, campaign: Uuid, run: Uuid) -> bool {
        self.adding
            .keys()
            .any(|(owner, _)| *owner == Some((campaign, run)))
    }

    /// A copy gets a fresh ID. Move every form for the fight without submitting it.
    pub fn adopt_run_file(&mut self, campaign: Uuid, previous: Uuid, current: Uuid) {
        let old = (campaign, previous);
        let new = Some((campaign, current));
        if self.run_owner == Some(old) {
            self.run_owner = new;
        }
        let moved: Vec<_> = self
            .adding
            .extract_if(.., |(owner, _), _| *owner == Some(old))
            .map(|((_, entry), form)| ((new, entry), form))
            .collect();
        self.adding.extend(moved);
    }

    /// The asking reader spends its form only after the fight commits the step.
    pub fn joined(&mut self, owner: JoinOwner) {
        self.adding.remove(&owner);
    }

    /// `Add to fight` for `entry` succeeded: its refusal, if any, is over.
    pub fn added_to_fight(&mut self, entry: Uuid) {
        if self
            .add_refusal
            .as_ref()
            .is_some_and(|refusal| refusal.entry == entry)
        {
            self.add_refusal = None;
        }
    }

    /// The refusal of `Add to fight` for `entry`, while its campaign and run are still the open
    /// ones. A closed run or another campaign ends it here.
    fn refusal_for<'a>(&'a mut self, entry: Uuid, problem: Option<&'a str>) -> Option<&'a str> {
        if self.add_refusal.as_ref().is_some_and(|refusal| {
            Some(refusal.owner) != self.run_owner
                || (refusal.cause == AddFailure::RunFile && problem.is_none())
        }) {
            self.add_refusal = None;
        }
        self.add_refusal
            .as_ref()
            .filter(|refusal| refusal.entry == entry)
            .and_then(|refusal| match &refusal.cause {
                AddFailure::Command(words) => Some(words.as_str()),
                AddFailure::RunFile => problem,
            })
    }

    /// Automatic changes use the live session. Authored lines keep the stamp
    /// they showed when the DM started typing, even when it was blank.
    fn log_as(&self) -> Option<String> {
        self.played.as_ref()?;
        self.current_stamp().words()
    }

    fn current_stamp(&self) -> LogStamp {
        LogStamp {
            session: self.played_id,
            link: self.played.clone(),
            day: self.day,
        }
    }

    fn initial_stamp(&self, source: &LogSource) -> LogStamp {
        match source {
            LogSource::Scene(scene) => LogStamp {
                session: Some(scene.id),
                link: Some(scene.link.clone()),
                day: self
                    .day
                    .filter(|_| self.played.as_ref() == Some(&scene.link)),
            },
            _ => self.current_stamp(),
        }
    }

    pub(crate) fn line_stamp_of(&self, key: LogKey) -> Option<String> {
        match self.held.log_fields.get(&key) {
            Some(open) => open
                .stamp
                .clone()
                .unwrap_or_else(|| self.initial_stamp(&open.source))
                .words(),
            None => self.current_stamp().words(),
        }
    }

    /// `open_log` from a done scene. `session` is the scene's own session, which its Log line
    /// names. It goes with the words: a field that already holds words keeps them and their
    /// session.
    pub fn open_scene_log(
        &mut self,
        (campaign, id): LogKey,
        name: &str,
        words: &str,
        session: Option<SceneSession>,
    ) {
        self.start_log(
            (campaign, id),
            name,
            words,
            session.map_or(LogSource::Manual, LogSource::Scene),
        );
    }

    /// A rename can happen while a discarded line waits for Undo. Check the session
    /// names again when a field opens, even if the session listing has not changed.
    pub fn relink_log_sessions(
        &mut self,
        campaign: Uuid,
        listing: u64,
        mut link: impl FnMut(Uuid) -> Option<String>,
    ) {
        let logs = &mut self.held.log_fields;
        let inputs = (campaign, listing, logs.keys);
        if logs.links_from == Some(inputs) {
            return;
        }
        logs.links_from = Some(inputs);
        for (&(owner, _), open) in logs.all_mut() {
            if owner != campaign {
                continue;
            }
            let mut rename = |source: &mut LogSource, stamp: &mut Option<LogStamp>| {
                if let LogSource::Scene(scene) = source
                    && let Some(now) = link(scene.id)
                {
                    scene.link = now;
                }
                if let Some(stamp) = stamp
                    && let Some(now) = stamp.session.and_then(&mut link)
                {
                    stamp.link = Some(now);
                }
            };
            rename(&mut open.source, &mut open.stamp);
            if let Some(offer) = &mut open.offer {
                rename(&mut offer.source, &mut offer.stamp);
            }
        }
    }

    /// Open `Add to Log` for this entry of this campaign, as a done scene's `Add to Log` and the
    /// header's do. The field starts with `words`, selected, unless the DM already typed words
    /// there.
    pub fn open_log(&mut self, campaign: Uuid, id: Uuid, name: &str, words: &str) {
        self.start_log((campaign, id), name, words, LogSource::Manual);
    }

    fn start_log(&mut self, key: LogKey, name: &str, words: &str, source: LogSource) {
        self.request_log(key, name, words, source, None);
    }

    fn request_log(
        &mut self,
        key: LogKey,
        name: &str,
        words: &str,
        source: LogSource,
        from: Option<Uuid>,
    ) {
        self.end(recovery(Recovery::Log, key.0, key.1));
        let mut next = LogField {
            name: name.to_owned(),
            select: !words.is_empty(),
            stamp: (!words.is_empty()).then(|| self.initial_stamp(&source)),
            source,
            from,
            ..Default::default()
        };
        next.field.words = words.to_owned();
        next.field.focus = true;
        let logs = &mut self.held.log_fields;
        let open = logs.open(key);
        if open.field.words.is_empty() {
            *open = next;
        } else if matches!((&open.source,&next.source),(LogSource::Reminder(a),LogSource::Reminder(b)) if a.same_prompt(b))
        {
            open.offer = None;
            open.field.focus = true;
        } else {
            open.select = false;
            open.field.focus = true;
            open.offer = Some(Box::new(next));
            logs.links_from = None;
        }
    }

    pub fn choose_log(&mut self, key: LogKey, start: bool) {
        let logs = &mut self.held.log_fields;
        if let Some(open) = logs.get_mut(&key)
            && let Some(next) = open.offer.take()
        {
            if start {
                logs.switch(key, *next);
            } else {
                open.field.focus = true;
            }
        }
    }

    pub fn next_log(&mut self, key: LogKey) {
        let logs = &mut self.held.log_fields;
        if let Some(lines) = logs.parked.get_mut(&key)
            && !lines.is_empty()
        {
            let next = lines.remove(0);
            logs.switch(key, next);
        }
    }

    /// Reuse the Log composer, including its draft, session stamp, protected write and Undo.
    pub fn open_reminder(
        &mut self,
        campaign: Uuid,
        item: &Item,
        reminder: stories::Reminder,
        from: Option<Uuid>,
    ) {
        self.open_item(item);
        self.request_log(
            (campaign, item.entry.id),
            &item.entry.name,
            "",
            LogSource::Reminder(reminder),
            from.filter(|origin| *origin != item.entry.id),
        );
    }

    /// The positions are valid only within the snapshot that resolved the link.
    pub(crate) fn choose_link(
        &mut self,
        index: &ContentIndex,
        positions: Vec<usize>,
        target: &str,
        heading: Option<String>,
    ) {
        self.many = (!positions.is_empty()).then(|| LinkChoice {
            generation: index.generation(),
            positions,
            words: target.to_owned(),
            heading,
        });
    }

    pub fn offer_files(
        &mut self,
        index: &ContentIndex,
        files: &[crate::lookup::NoteFile],
        words: &str,
        heading: Option<String>,
    ) {
        let positions = files
            .iter()
            .filter_map(|file| index.place(file.id(), file.path()))
            .collect();
        self.choose_link(index, positions, words, heading);
    }

    pub fn link_words(&self) -> Option<&str> {
        Some(&self.many.as_ref()?.words)
    }

    pub fn refresh_choice(&mut self, index: &ContentIndex) {
        if self
            .many
            .as_ref()
            .is_some_and(|choice| choice.generation != index.generation())
        {
            self.drop_choice();
        }
    }

    pub fn drop_choice(&mut self) {
        self.many = None;
    }

    /// Show this heading the next time the item is drawn.
    pub fn show_heading(&mut self, heading: Option<String>) {
        self.show_passage(None, heading.map(Passage::Heading));
    }

    pub fn show_passage(&mut self, document: Option<Uuid>, target: Option<Passage>) {
        self.passage = target.map(|target| (document, target));
    }

    pub fn requested_passage(&self) -> Option<&Passage> {
        self.passage.as_ref().map(|(_, target)| target)
    }

    fn settle(&mut self, go: Go) -> Option<Nav> {
        match go {
            Go::Item(position, heading) => {
                self.drop_choice();
                self.show_heading(heading);
                return Some(Nav::Item(position));
            }
            Go::Many(..) => {}
            Go::Missing(words) => return Some(Nav::Missing(words)),
            Go::Timeline(id) => self.open_timeline = Some(id),
            Go::Reload(id) => return Some(Nav::Reload(id)),
            Go::Join(join) => self.join = Some(join),
            // The reader turns its own file's link into its place first (`follow`).
            Go::Own(_) => {}
        }
        None
    }

    /// Draw any item: a plain note, a world entry, or an entry of another kind.
    /// A newly opened note starts with its own state: the last note's change, kept form,
    /// error and pickers end here. Both the footer and the body call it first.
    pub fn open_item(&mut self, item: &Item) {
        if self.showing != Some(item.entry.id) {
            self.drop_choice();
            self.kept = None;
            self.inline.leave(self.showing);
            self.showing = Some(item.entry.id);
            self.group_fault = None;
            self.group_error = false;
            self.group_error_unread_file = false;
            self.resume_inline(&item.entry);
            // Only a form with changes is worth keeping. It opens again where it was left.
            self.edits.leave_note();
            self.picker = None;
            self.place_choices_open = None;
            self.error = None;
        }
    }

    /// No file read, source scan or entry copy occurs before the cache lookup.
    fn refresh_group_fault(
        &mut self,
        item: &Item,
        generation: u64,
        read: impl FnOnce() -> Option<String>,
    ) {
        if self
            .group_fault
            .as_ref()
            .is_some_and(|fault| fault.id == item.entry.id && fault.generation == generation)
        {
            return;
        }
        let source = if item.entry.flags.is_empty() && !self.group_error {
            None
        } else {
            read()
        };
        let unread = source
            .as_ref()
            .and_then(|_| fields::unread_groups(&item.entry));
        if self.group_error
            && unread.is_none()
            && source.as_ref().is_some_and(|file| {
                Entry::parse(&item.entry.path, file)
                    .is_ok_and(|entry| fields::unread_groups(&entry).is_none())
            })
        {
            self.error = None;
            self.group_error = false;
            self.group_error_unread_file = false;
        }
        // Draw each unread value once, below the file line.
        let (notices, entry) = GroupFault::flags(&item.entry, unread.as_ref());
        self.group_fault = Some(GroupFault {
            id: item.entry.id,
            generation,
            unread,
            notices,
            entry,
        });
    }

    fn change(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        key: &str,
        value: Value,
    ) -> Option<Go> {
        self.change_making(campaign, item, index, key, value, None)
    }

    /// Commit a field, with its new linked note when requested. One Undo takes back both.
    fn change_making(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        key: &str,
        value: Value,
        plan: Option<PlannedNote<'_>>,
    ) -> Option<Go> {
        // A picker can outlive an outside edit. Re-read before deriving a replacement or Log.
        let fresh = if is_link_list(key) {
            // The last value says whether the file itself could not be read.
            let result = (|| {
                // The text Splat holds: the file, with any unsaved words of the note's text.
                let file = self
                    .held
                    .texts
                    .whole(campaign, &item.entry.path, item.entry.id)
                    .map_err(|error| (error, None, true))?;
                let entry =
                    Entry::parse(&item.entry.path, &file).map_err(|error| (error, None, false))?;
                if key == "part_of"
                    && let Some(unread) = fields::unread_groups(&entry)
                {
                    return Err((
                        unread.reason.clone(),
                        Some((unread, Box::new(entry))),
                        false,
                    ));
                }
                Ok((file, entry))
            })();
            match result {
                Ok(fresh) => Some(fresh),
                Err((error, unread, unread_file)) => {
                    self.picker = None;
                    self.error = Some(error);
                    self.group_error = true;
                    self.group_error_unread_file = unread_file;
                    // The file on disk has an unread list now. Show that state at once, and
                    // read the note again so its list row and the header count it too.
                    let (unread, entry) = unread?;
                    if let Some(fault) = &mut self.group_fault
                        && fault.id == item.entry.id
                    {
                        (fault.notices, fault.entry) = GroupFault::flags(&entry, Some(&unread));
                        fault.unread = Some(unread);
                    }
                    return Some(Go::Reload(item.entry.id));
                }
            }
        } else {
            None
        };
        let current_entry = fresh.as_ref().map_or(&item.entry, |(_, entry)| entry);
        let value = if is_link_list(key) {
            // Apply only the picker's add/remove to the fresh disk list.
            let previous = link_values(&item.entry, key);
            let disk = link_values(current_entry, key);
            Value::Sequence(merge_groups(index, previous, value.as_sequence()?, disk))
        } else {
            value
        };
        let label = field_label(key, item);
        // Two notes with one name: the one a value opens is named with its folder, so the
        // result tells the DM which file the change chose (AD2, FD3, SD2).
        let one_name = |value: &Value| match edit::value_target(index, value) {
            Some(at) => index.shown_name(at),
            None => edit::value_name(index, value, label),
        };
        // `None` is a value that is not set: no words, an empty list or blank text.
        let name = |value: &Value| {
            if let Some(field) = InlineField::of_key(key) {
                let words = field.words(Some(value));
                return (!words.trim().is_empty()).then(|| words.trim().to_owned());
            }
            match value.as_sequence() {
                Some(groups) if groups.is_empty() => None,
                // Each value by the name the reader shows: the note its link opens, else the words
                // written in the file.
                Some(groups) => Some(groups.iter().map(one_name).collect::<Vec<_>>().join(", ")),
                None if empty_optional(value) => None,
                None => Some(one_name(value)),
            }
        };
        // What play changes goes in the entry's Log, in the same write, so one Undo takes
        // both back. Its prior value, and the result line's, are the file's own (`set_value`);
        // a value the file already holds changes nothing and writes no Log line.
        let stamp = self.log_as();
        let stored = if InlineField::of_key(key).is_some() {
            value.clone()
        } else {
            edit::stored_value(index, value.clone())
        };
        let mut prior = None;
        let mut conflict = None;
        let mut made = None;
        let result = (|| {
            let written =
                self.held
                    .texts
                    .write(campaign, &item.entry.path, item.entry.id, |now| {
                        // The list read a moment ago must still be the one the change is made
                        // from.
                        if let Some((file, _)) = &fresh
                            && file != now
                        {
                            return Err(crate::library::NOTE_CHANGED.as_str().into());
                        }
                        let set = set_value(index, now, key, &value, stored, stamp.as_deref())?;
                        // The inline field hides the note's value. Compare the very bytes
                        // being patched, even if the index has not seen an outside edit yet.
                        if let Some(draft) = InlineField::of_key(key)
                            .and_then(|field| self.inline.get(item.entry.id, field))
                            && set.after.is_some()
                            && (set.unread
                                || draft.was_unread
                                || draft.field.words(set.before.as_ref()).trim()
                                    != draft.start.trim())
                        {
                            conflict = Some(edit::EditDraft::inline_conflict(
                                campaign,
                                &item.entry,
                                now,
                                draft.field,
                                &draft.start,
                                &draft.words,
                            )?);
                            return Ok(now.to_owned());
                        }
                        if let Some(plan) = plan {
                            if set.unread
                                || (!is_link_list(key)
                                    && set.before.as_ref() != reader_field(&item.entry, key))
                            {
                                return Err(crate::library::NOTE_CHANGED.as_str().into());
                            }
                            if set.after.is_none() {
                                return Err(format!(
                                    "{} already holds that value. Nothing was made.",
                                    item.entry.path
                                ));
                            }
                            made = Some(plan.make(&self.held.texts, campaign)?);
                        }
                        prior = Some(set.before);
                        Ok(set.after.unwrap_or_else(|| now.to_owned()))
                    })?;
            if !written.changed() {
                return Ok(None);
            }
            // The row, the result and the Undo say one name, `Place` (ruling Q-p, R16).
            let words = change_words(
                label,
                prior.flatten().as_ref().and_then(name).as_deref(),
                name(&value).as_deref(),
            );
            written
                .change(
                    campaign.id,
                    &item.entry.path,
                    words,
                    if key == "image" {
                        ChangeKind::Detail(label)
                    } else if key == "status" && stories::is_story(item) {
                        ChangeKind::PartyStatus
                    } else {
                        ChangeKind::of_key(key)
                    },
                )
                .map(Some)
        })();
        // A timer can save a hidden field while the DM is using another note's
        // picker. Keep its focus, notices and errors with their own operation.
        if let Some(field) = InlineField::of_key(key)
            && self.inline.get(item.entry.id, field).is_some()
        {
            match result {
                Ok(Some(change)) => self.record_change(item, campaign, change),
                Ok(None) => {
                    if let Some(draft) = conflict {
                        self.start_review(item.entry.id, draft);
                    }
                }
                Err(reason) => {
                    self.inline.failed(item.entry.id, field, reason);
                    return None;
                }
            }
            return Some(Go::Reload(item.entry.id));
        }
        let result = match result {
            // Choosing what the file already holds changes nothing, and writes no Log line.
            Ok(None) => {
                self.picker = None;
                self.place_choices_open = None;
                return None;
            }
            Ok(Some(change)) => Ok(change.with_created(made.into_iter().collect())),
            Err(error) => Err(match made {
                Some(created) => created.cancel(&self.held.texts, campaign, error),
                None => error,
            }),
        };
        let go = self.written(result, (item, campaign));
        if go.is_some() {
            self.picker = None;
            self.place_choices_open = None;
        }
        go
    }

    fn stamped_line(&self, key: LogKey, words: &str) -> String {
        match self.line_stamp_of(key) {
            Some(stamp) => format!("{stamp}: {words}"),
            None => words.to_owned(),
        }
    }

    /// `Add to Log`: one line in the entry's own note, at the end of its Log, stamped as a
    /// change is at this moment. It reads the file now, so an edit made a moment before stays,
    /// and writes only when the file still holds what it read. A failed write keeps the field
    /// and its words, and names the file.
    fn add_log_line(&mut self, campaign: &Campaign, item: &Item, words: &str) -> Option<Go> {
        let key = (campaign.id, item.entry.id);
        let line = self.stamped_line(key, words);
        let from = self.held.log_fields.get(&key).and_then(|field| field.from);
        let reminder = match self.held.log_fields.get(&key).map(|field| &field.source) {
            Some(LogSource::Reminder(reminder)) => Some(reminder),
            _ => None,
        };
        let mut moved = None;
        let result = (|| {
            let written =
                self.held
                    .texts
                    .write(
                        campaign,
                        &item.entry.path,
                        item.entry.id,
                        |before| match reminder {
                            Some(reminder) => reminder.record(before, &line).inspect_err(|_| {
                                moved = reminder.unique(before).filter(|cue| cue != reminder);
                            }),
                            None => lines::add_log(before, &line),
                        },
                    )?;
            let (message, kind) = if reminder.is_some() {
                (
                    "Logged the outcome and cleared the reminder.".into(),
                    ChangeKind::LogAndClear(from),
                )
            } else {
                (
                    format!("Added to the Log for “{}”.", item.entry.name),
                    ChangeKind::Log,
                )
            };
            written.change(campaign.id, &item.entry.path, message, kind)
        })();
        if let Some(open) = self.held.log_fields.get_mut(&key) {
            open.moved = moved;
        }
        let go = self.written(result, (item, campaign));
        if go.is_some() {
            if from.is_some() {
                self.linked_reminder = NoteOwner::of(item, campaign);
            }
            self.held.log_fields.remove(&key);
        }
        go
    }

    /// `Add to roll tables`: the marker the table reads as, written on the line above it, so
    /// loot, journeys and the generator can roll it by its key. The key is made unique among
    /// the campaign's tables. It reads the file now and writes only when the file still holds
    /// what it read (`roll_table::mark_table` finds the table there by its first column).
    fn table_marked(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        table: crate::roll_table::MarkTable,
    ) -> Option<Go> {
        let mut choice = table;
        let sources = index.loot_sources();
        let taken = |key: &str| sources.tables.iter().any(|table| table.key == key);
        if taken(&choice.marker.key) {
            let stem = std::mem::take(&mut choice.marker.key);
            choice.marker.key = (2..)
                .map(|n| format!("{stem}_{n}"))
                .find(|key| !taken(key))
                .unwrap_or(stem);
        }
        let result = (|| {
            let written =
                self.held
                    .texts
                    .write(campaign, &item.entry.path, item.entry.id, |before| {
                        // The choice's bytes are in the words the text editor showed: the file
                        // without its head.
                        let (head, words) = edit::split_text(before, &item.entry.name)
                            .ok_or_else(|| crate::roll_table::MARK_STALE.to_owned())?;
                        Ok(format!(
                            "{head}{}",
                            crate::roll_table::mark_table(words, &choice)?
                        ))
                    })?;
            written.change(
                campaign.id,
                &item.entry.path,
                format!(
                    "Added the {} table from “{}” to the roll tables. File {}.",
                    design::reader::human_label(&choice.marker.key),
                    item.entry.name,
                    item.entry.path
                ),
                ChangeKind::RollTable,
            )
        })();
        // Its Undo is this note's own (`Slot::Note`): a change of another note leaves it.
        let change = result.map_err(|error| self.error = Some(error)).ok()?;
        self.error = None;
        self.keep(NoteOwner::of(item, campaign), |owner| {
            ReaderResult::Change(owner, change)
        });
        Some(Go::Reload(item.entry.id))
    }

    /// Keep a note's result under its owner (`NoteOwner::of` the item the action was on). World
    /// writes only a campaign's own notes, so every write has an owner.
    fn keep(&mut self, owner: Option<NoteOwner>, result: impl FnOnce(NoteOwner) -> ReaderResult) {
        debug_assert!(owner.is_some(), "World writes only the notes of a campaign");
        if let Some(owner) = owner {
            let result = result(owner);
            self.record_files(&result);
            self.held.results.record(result);
        }
    }

    fn record_files(&mut self, result: &ReaderResult) {
        use crate::lookup::Changed;
        match result {
            ReaderResult::FileRename(_, rename) => {
                for path in rename
                    .links
                    .paths()
                    .chain([rename.from.as_str(), &rename.to])
                {
                    if splat::content::is_note_file(Path::new(path)) {
                        self.written_files.add(Changed::note(rename.campaign, path));
                    }
                }
            }
            ReaderResult::Change(owner, change) if !change.created.is_empty() => {
                self.written_files
                    .add(Changed::note(change.campaign, &owner.path));
                for note in &change.created {
                    self.written_files
                        .add(Changed::note(change.campaign, &note.path));
                }
            }
            _ => {}
        }
    }

    pub fn take_written_files(&mut self) -> crate::lookup::Changed {
        std::mem::take(&mut self.written_files)
    }

    fn record_change(&mut self, item: &Item, campaign: &Campaign, change: Change) {
        self.end_field_reload(item.entry.id);
        self.keep(NoteOwner::of(item, campaign), |owner| {
            ReaderResult::Change(owner, change)
        });
        if self.showing == Some(item.entry.id) {
            self.kept = None;
        }
    }

    /// A change to one World note, written or not: its result and Undo, or its error, in the
    /// reader's one place for each.
    fn written(
        &mut self,
        result: Result<Change, String>,
        (item, campaign): (&Item, &Campaign),
    ) -> Option<Go> {
        match result {
            Ok(change) => {
                self.error = None;
                self.group_error = false;
                self.group_error_unread_file = false;
                self.record_change(item, campaign, change);
                Some(Go::Reload(item.entry.id))
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// The Part of reason while this note's list could not be read.
    fn unread_groups(&self, id: Uuid) -> Option<String> {
        self.group_fault
            .as_ref()
            .filter(|fault| fault.id == id)
            .and_then(|fault| fault.unread.as_ref())
            .map(|unread| unread.reason.clone())
    }

    /// A change of page: the notice that the form held every change ends. Each note's Undo
    /// stays: it is that note's, until the next action on it (`Slot::Note`).
    pub fn clear_notice(&mut self) {
        self.kept = None;
    }

    /// The newest change whose result the reader keeps, for the checks.
    #[cfg(test)]
    pub fn last_change(&self) -> Option<Change> {
        self.held
            .results
            .newest_first()
            .into_iter()
            .find_map(|shown| match shown.value() {
                ReaderResult::Change(_, change) => Some(change.clone()),
                _ => None,
            })
    }

    /// The newest kept result, for the checks.
    #[cfg(test)]
    fn newest_result(&self) -> Option<&ReaderResult> {
        self.held
            .results
            .newest_first()
            .first()
            .map(|shown| shown.value())
    }

    /// End the note's change result, when it is a change (not a name change or a file rename):
    /// an Edit of the note, or a form that saved nothing.
    pub(super) fn end_change_of(&mut self, item: &Item, campaign: &Campaign) {
        let Some(slot) = NoteOwner::of(item, campaign).map(Slot::Note) else {
            return;
        };
        if matches!(self.result(slot.clone()), Some(ReaderResult::Change(..))) {
            self.end(slot);
        }
    }

    /// The reader's kept result of this kind.
    fn result(&self, slot: Slot) -> Option<&ReaderResult> {
        self.held.results.get(&slot).map(|shown| shown.value())
    }

    /// End the reader's result of this kind (its owner changed: another note, an Edit).
    fn end(&mut self, slot: Slot) {
        self.held.results.end(&slot);
    }

    /// A repair of the note `id` ends a name change's result on it: it has nothing left to
    /// undo. A repair is rare: it asks each kept note result of the campaign.
    pub fn end_name_change_of(&mut self, campaign: &Campaign, id: Uuid) {
        self.held.results.end_where(
            campaign.id,
            |result| matches!(result, ReaderResult::Name(owner, _) if owner.id == id),
        );
    }

    /// Waiting words and the Undo of a discarded draft need no open note.
    pub fn waiting_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, FooterAct>,
        index: &ContentIndex,
        campaign: &Campaign,
        open: Option<Uuid>,
    ) {
        self.lost_messages(messages, index);
        for shown in self
            .held
            .results
            .anywhere_in(frame, campaign.id, open, index)
        {
            let name = match shown.value() {
                ReaderResult::TextDiscarded(discarded) => discarded.name(),
                ReaderResult::Discarded(id, draft)
                    if self.edits.can_restore(*id, draft, campaign).is_ok() =>
                {
                    &draft.name
                }
                _ => continue,
            };
            messages.kept(shown.outcome(frame, |_| discarded_outcome(name, FooterAct::Undo)));
        }
    }

    /// This reader's messages for the open note, for its pane's footer (round 26): every result
    /// with its Undo from the reader's stores, then the reasons, then the notices. Each keeps
    /// its owner and its end events: a change, a kept form and an error belong to the open note
    /// and end when another note opens (`open_item`), a later change replaces them, and Undo ends
    /// them; a rename, a name change and a separate note end at their Undo or the next of their
    /// kind. The page adds its own result. Take the press with `footer_act`.
    pub fn footer<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, FooterAct>,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
        (run_problem, checking_links): (Option<String>, bool),
    ) {
        self.open_item(item);
        let id = item.entry.id;
        let editing = campaign.is_some_and(|campaign| self.editing(id, campaign));
        self.gone_log_messages(frame, messages, campaign.map(|campaign| campaign.id));
        // A draft whose note is gone, and its Undo, whatever note is open, also in an edit form.
        if let Some(campaign) = campaign {
            self.waiting_messages(frame, messages, index, campaign, Some(id));
        }
        // Why the open run refused this entry's `Add to fight`.
        if let Some(words) = self.refusal_for(id, run_problem.as_deref()) {
            messages.outcome(Outcome::Refused(said(words)));
        }
        // An open `Add to Log` field waits while an edit form of its entry is open, here or in
        // the other reader. It ends when the form closes (Save, Discard) or the reader shows
        // another entry.
        // One save row says it (ruling Q-t): the form's, in this reader or the other. This
        // footer says it only while the form is open in the other reader and its save row is
        // not on screen there.
        if let Some(campaign) = campaign
            && takes_log(item, index)
            && self.footer_names_log((campaign.id, id))
        {
            messages.outcome(Notice::new(crate::sentence!(
                "Save or discard your edit to add a Log line."
            )));
        }
        let has_unread = self
            .group_fault
            .as_ref()
            .filter(|fault| !editing && fault.id == id)
            .is_some_and(|fault| fault.unread.is_some());
        // A refused Part of write shows as the unread warning below the file line instead.
        if let Some(error) = &self.error
            && !(self.group_error && has_unread)
        {
            let mut fault = FaultMessage::new(&ReaderFault::Action(error.clone()));
            // A file that Splat cannot read, no editor can open either.
            if let Some(campaign) =
                campaign.filter(|_| self.group_error && !self.group_error_unread_file)
            {
                let path = campaign.path.join(&item.entry.path);
                fault = fault.choice(
                    Choice::new(
                        MessageChoice::Link {
                            word: "Edit in Obsidian",
                            hover: None,
                        },
                        FooterAct::OpenEditor(path.clone()),
                    )
                    .hover(path.display().to_string()),
                );
            }
            messages.outcome(fault);
        }
        let Some(campaign) = campaign else {
            return;
        };
        if matches!(self.result(Slot::Identity), Some(ReaderResult::Identity(owner, _)) if *owner != campaign.id)
        {
            self.end(Slot::Identity);
        }
        let duplicate = index.duplicate_world.contains_key(&item.entry.path);
        // The open note's own results and the page's two, each a look-up by its owner
        // (`NoteOwner::of` the item on screen): the other notes' results wait for their notes,
        // and a package's entry has none.
        let linked = self.linked_reminder.as_ref().map(|owner| (owner, ChangeKind::LogAndClear(Some(id))))
            .into_iter().chain(self.linked_member.as_ref().map(|owner| (owner, ChangeKind::Member(id))))
            .filter(|(owner, _)| owner.campaign == campaign.id)
            .filter_map(|(owner, expected)| {
                let slot = Slot::Note(owner.clone());
                matches!(self.result(slot.clone()), Some(ReaderResult::Change(_, change)) if change.kind == expected)
                    .then_some(slot)
            });
        let own = NoteOwner::of(item, campaign).map(Slot::Note);
        for slot in own
            .into_iter()
            .chain(linked)
            .chain([Slot::Reloaded(campaign.id, id), Slot::Identity])
        {
            let Some(shown) = self.held.results.get(&slot) else {
                continue;
            };
            let shows = match shown.value() {
                // Its own entry's open form, while the draft still holds what Undo restores.
                ReaderResult::Reloaded(_, at) => {
                    *at == id
                        && self
                            .edits
                            .get(at)
                            .is_some_and(edit::EditDraft::was_reloaded)
                }
                _ if editing => false,
                ReaderResult::Change(..) | ReaderResult::Identity(..) => true,
                ReaderResult::FileRename(..) | ReaderResult::Name(..) => {
                    is_world(item) && !duplicate
                }
                // Drawn below.
                ReaderResult::Discarded(..)
                | ReaderResult::LogDiscarded(..)
                | ReaderResult::InlineDiscarded(..)
                | ReaderResult::LinkDiscarded(..)
                | ReaderResult::TextDiscarded(_)
                | ReaderResult::TextReloaded(..)
                | ReaderResult::TextOverwritten(..) => false,
            };
            if !shows {
                continue;
            }
            messages.kept(shown.outcome(frame, |result| match result {
                ReaderResult::Change(_, change) | ReaderResult::Name(_, change) => {
                    let act = if change.created.is_empty() { FooterAct::Undo } else { FooterAct::UndoLinks };
                    let name = index.position(id).filter(|&at| index.shares_name(at)).map(|at| index.shown_name(at));
                    let mut undo = change.undo_step(name.as_deref().unwrap_or(&item.entry.name)).pressed_as(act);
                    if checking_links && !change.created.is_empty() {
                        undo = undo.blocked(crate::sentence!("Checking notes for links."));
                    }
                    Said::new(said(change.link_refusal.as_ref().unwrap_or(&change.word))).undo(undo).into()
                }
                ReaderResult::Identity(_, change) => Said::new(said(change.message()))
                    .undo(change.undo_step(&item.entry.name).pressed_as(FooterAct::Undo))
                    .into(),
                ReaderResult::FileRename(_, rename) => {
                    let mut line = Said::new(said(&rename.message()))
                        .undo(UndoStep::of(Verb::Rename, if rename.retitled.is_some() { &item.entry.name } else { "file" }).pressed_as(FooterAct::Undo));
                    if rename.links.report.len() > 1 {
                        line = line.choice(Choice::new(MessageChoice::Choice("Copy file list"), FooterAct::CopyKeptLinks));
                    }
                    line.into()
                }
                ReaderResult::Reloaded(..) => KeptOutcome::Notice(
                    Notice::new(crate::sentence!(
                        "Reloaded from disk. Your previous draft is kept until you edit or the file changes again."
                    )),
                    UndoStep::of(Verb::Reload, &item.entry.name).pressed_as(FooterAct::Undo),
                ),
                _ => unreachable!("drawn below"),
            }));
        }
        // Each note's text recovery keeps its own Undo (`recovery`): a reload and an overwrite on
        // their own note, a text let go whatever note is open, and an edit draft let go on its
        // own note or, when its note is gone, on any note; all in their own campaign. The ones
        // that show on any note have their own index (`kept::Kept::anywhere_in`).
        let recoveries = [Recovery::Log, Recovery::Reload, Recovery::Overwrite]
            .into_iter()
            .chain(InlineField::ALL.iter().copied().map(Recovery::Inline))
            .chain(CREATION_FIELDS.iter().copied().map(Recovery::Link))
            .filter_map(|kind| self.held.results.get(&recovery(kind, campaign.id, id)));
        for shown in recoveries {
            let shows = match shown.value() {
                ReaderResult::TextOverwritten(..) => true,
                ReaderResult::LogDiscarded(key, _) => {
                    !editing && !self.held.log_fields.contains_key(key)
                }
                ReaderResult::InlineDiscarded(_, draft) => {
                    !editing && self.inline.get(id, draft.field).is_none()
                }
                ReaderResult::LinkDiscarded(..) => !editing,
                ReaderResult::TextReloaded(owner, at) => self.held.texts.reloaded(*owner, *at),
                _ => false,
            };
            if !shows {
                continue;
            }
            messages.kept(shown.outcome(frame, |result| match result {
                ReaderResult::LogDiscarded(..) => discarded_outcome("Log line", FooterAct::Undo),
                ReaderResult::InlineDiscarded(_, draft) => discarded_outcome(draft.field.label(item), FooterAct::Undo),
                ReaderResult::LinkDiscarded(_, _, draft) => discarded_outcome(&draft.name, FooterAct::Undo),
                ReaderResult::TextReloaded(..) => KeptOutcome::Notice(
                    Notice::new(crate::sentence!(
                        "Reloaded from disk. Your previous text is kept until you type in it again."
                    )),
                    UndoStep::of(Verb::Reload, &item.entry.name).pressed_as(FooterAct::Undo),
                ),
                ReaderResult::TextOverwritten(_, _, change) => Said::new(said(&change.word))
                    .undo(change.undo_step(&item.entry.name).pressed_as(FooterAct::Undo))
                    .into(),
                _ => unreachable!("a recovery"),
            }));
        }
        // The form closed because the note already held every change. Nothing to undo.
        if !editing
            && edit::editable(item, index)
            && self
                .kept
                .as_ref()
                .is_some_and(|(path, _)| *path == item.entry.path)
        {
            // `edit::ALREADY_SAVED`.
            messages.outcome(Notice::new(crate::sentence!(
                "Your changes are already in the note."
            )));
        }
    }

    /// `Undo` of a kept result of the reader's store, by its ticket: a replaced or ended result
    /// (`Gone`) does nothing; a failed Undo keeps the result and says why.
    pub(crate) fn undo_result(
        &mut self,
        ticket: design::results::Ticket,
        open: Option<Uuid>,
        campaign: &Campaign,
    ) -> Option<Go> {
        let texts = self.held.texts.clone();
        // The linking files a rename's Undo left, named with why.
        let kept_links = std::cell::RefCell::new(None);
        let undone = self.held.results.undo_by(ticket, |result| match result {
            ReaderResult::Change(_, change) | ReaderResult::Name(_, change) => {
                change.undo(&texts, campaign)
            }
            ReaderResult::Identity(_, change) => change.undo(&texts, campaign),
            ReaderResult::FileRename(_, rename) => rename
                .undo(&texts, campaign)
                .map(|kept| *kept_links.borrow_mut() = kept),
            ReaderResult::LogDiscarded((owner, id), _)
            | ReaderResult::LinkDiscarded((owner, id), _, _)
            | ReaderResult::InlineDiscarded((owner, id), _) => (*owner == campaign.id
                && open == Some(*id))
            .then_some(())
            .ok_or_else(|| "Open the original note first.".to_owned()),
            ReaderResult::Reloaded(owner, id) => {
                let (path, expected) = self
                    .edits
                    .get(id)
                    .filter(|_| *owner == campaign.id)
                    .and_then(|draft| draft.reload_file(campaign))
                    .ok_or("Open the original note first.")?;
                let file = crate::library::note_path(&campaign.path, path)?;
                batch::FileState::read(&file, Some(expected.as_bytes()))
                    .verify(batch::Action::Edit(path))
            }
            ReaderResult::Discarded(id, draft) => self.edits.can_restore(*id, draft, campaign),
            ReaderResult::TextReloaded(..) => Ok(()),
            ReaderResult::TextOverwritten(_, _, change) => change.undo(&texts, campaign),
            // Consumed only when it can be made: the words never drop.
            ReaderResult::TextDiscarded(discarded) => texts.can_restore(discarded),
        });
        if let Ok((result, ())) = &undone {
            self.record_files(result);
        }
        match undone {
            Ok((ReaderResult::LogDiscarded(key, log), ())) => {
                self.held.log_fields.switch(key, *log);
                None
            }
            Ok((ReaderResult::InlineDiscarded((_, id), draft), ())) => {
                self.inline.restore(id, draft);
                None
            }
            Ok((ReaderResult::LinkDiscarded((_, id), key, draft), ())) => {
                self.creations.insert((id, key), draft);
                self.picker = Some(Picker {
                    key,
                    ..Default::default()
                });
                None
            }
            Ok((ReaderResult::Discarded(id, draft), ())) => {
                self.edits.insert(id, *draft);
                None
            }
            Ok((ReaderResult::Reloaded(_, id), ())) => {
                self.error = None;
                self.inline.leave(Some(id));
                self.picker = None;
                if let Some(mut draft) = self.edits.remove(&id) {
                    draft.undo_reload();
                    self.edits.insert(id, draft);
                }
                None
            }
            Ok((ReaderResult::TextReloaded(owner, id), ())) => {
                self.held.texts.undo_reload(owner, id);
                None
            }
            Ok((ReaderResult::TextDiscarded(discarded), ())) => {
                if let Err((_, reason)) = self.held.texts.restore(discarded) {
                    self.error = Some(reason);
                }
                None
            }
            Ok((ReaderResult::Identity(_, change), ())) => {
                // A finished Undo ends the reason an earlier action left.
                self.error = None;
                Some(Go::Reload(note_id(&change.path)))
            }
            Ok((
                ReaderResult::Change(
                    _,
                    Change {
                        kind: ChangeKind::NoteType(previous),
                        ..
                    },
                ),
                (),
            )) => {
                self.error = None;
                Some(Go::Reload(previous))
            }
            Ok((ReaderResult::FileRename(owner, rename), ()))
                if owner.id == note_id(&rename.to) =>
            {
                self.error = kept_links.into_inner();
                Some(Go::Reload(note_id(&rename.from)))
            }
            Ok(_) => {
                self.error = kept_links.into_inner();
                open.map(Go::Reload)
            }
            Err(design::results::ByTicket::Failed(error)) => {
                self.error = Some(error);
                None
            }
            Err(design::results::ByTicket::Gone) => None,
        }
    }
}

/// The words for a held NPC, in the rail and in the row above another view. The rail's link
/// is found by this constant.
pub const UNSAVED_NPC: &str = "Unsaved NPC";

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    #[test]
    fn iter9_lead_duplicate_with_one_path_names_no_other_file() {
        // Rook.md (world), Rook item.md (same id, an item) and Rook copy.md (world) leave
        // Rook copy.md with one duplicate path; its first action must not read a second one.
        let one = vec!["Rook copy.md".to_string()];
        assert!(links_consequence(&one, 0).is_none());
        let two = vec!["Rook.md".to_string(), "Rook copy.md".to_string()];
        let words = |at| links_consequence(&two, at).map(|help| help.as_str().to_owned());
        assert_eq!(
            words(0).as_deref(),
            Some("Existing links keep Rook copy.md.")
        );
        assert_eq!(
            words(1).as_deref(),
            Some("Existing links will then use Rook.md.")
        );
    }

    use super::*;

    /// Round 24 FD5: `Rename the file to <name>.md` and its Undo never replace or lose a file.
    /// Bad inputs: a name that cannot be a file name, a file already at the target, a note
    /// changed on disk since the DM saw it, the note moved away, and Undo after either side
    /// changed.
    #[test]
    fn iter24_d_fd5_file_rename_is_guarded_and_undone() {
        assert_eq!(
            renamed_path("Notes/Broken.md", "Repaired watchkeeper").as_deref(),
            Some("Notes/Repaired watchkeeper.md")
        );
        assert_eq!(
            renamed_path("Broken.md", "Rook").as_deref(),
            Some("Rook.md")
        );
        for name in ["", "  ", "A/B", "Who?", ".hidden", "[[Rook]]", "Broken"] {
            assert_eq!(renamed_path("Notes/Broken.md", name), None, "{name:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = Campaign::local(Uuid::new_v4(), "Rename checks", root);
        std::fs::create_dir_all(root.join("Notes")).unwrap();
        let text = "---\nsplat_schema: 2\nsplat_id: 0b6f1f5e-3c55-4d0e-9a7e-2f1d5c3b8a10\nsplat_kind: world\nsplat_name: Rook\n---\n";
        let from = root.join("Notes/Broken.md");
        let to = root.join("Notes/Rook.md");
        std::fs::write(&from, text).unwrap();
        // A file already at the target keeps its bytes, and the note stays where it was.
        std::fs::write(&to, "Another note.").unwrap();
        let refused = FileRename::apply(
            &crate::world::texts::Texts::new(),
            &campaign,
            ("Notes/Broken.md", "Notes/Rook.md"),
            text,
            Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
        );
        assert!(refused.is_err(), "fd5-target-exists");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "Another note.");
        assert_eq!(std::fs::read_to_string(&from).unwrap(), text);
        std::fs::remove_file(&to).unwrap();
        // Review repair 2: a file that arrives at the target after the check, just before the
        // move, keeps its bytes, and so does the note.
        let raced = move_note(root, "Notes/Broken.md", "Notes/Rook.md", text, || {
            std::fs::write(&to, "Arrived during the move.").unwrap()
        });
        assert!(raced.is_err(), "review-2-race-refused");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            "Arrived during the move.",
            "review-2-race-target-bytes"
        );
        assert_eq!(
            std::fs::read_to_string(&from).unwrap(),
            text,
            "review-2-race-source-bytes"
        );
        std::fs::remove_file(&to).unwrap();
        // Review re-check 3: a file system that does not offer RENAME_NOREPLACE (EINVAL). A hard
        // link and the removal of the old name move the note instead.
        let einval = |_: &Path, _: &Path| Err(std::io::Error::from_raw_os_error(libc::EINVAL));
        let link_moves = Moves {
            rename: einval,
            link: |source, target| std::fs::hard_link(source, target),
            ..SYSTEM_MOVES
        };
        move_note_with(
            &link_moves,
            root,
            "Notes/Broken.md",
            "Notes/Rook.md",
            text,
            || {},
        )
        .expect("re-check-3-fallback");
        assert!(!from.exists(), "re-check-3-fallback-moved");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            text,
            "re-check-3-fallback-bytes"
        );
        move_note_with(
            &link_moves,
            root,
            "Notes/Rook.md",
            "Notes/Broken.md",
            text,
            || {},
        )
        .expect("re-check-3-fallback-back");
        // The fallback never replaces a file that arrives during the move.
        let raced = move_note_with(
            &link_moves,
            root,
            "Notes/Broken.md",
            "Notes/Rook.md",
            text,
            || std::fs::write(&to, "Arrived during the move.").unwrap(),
        );
        assert!(raced.is_err(), "re-check-3-fallback-race");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            "Arrived during the move."
        );
        assert_eq!(std::fs::read_to_string(&from).unwrap(), text);
        std::fs::remove_file(&to).unwrap();
        // A sync replaces both names after the link. Each change affects only bytes.
        let changed = Moves {
            link: |source, target| {
                std::fs::hard_link(source, target)?;
                let sync = source.with_extension("sync");
                std::fs::write(&sync, "\u{feff}Rook\n")?;
                std::fs::rename(&sync, source)?;
                std::fs::write(target, "Rook\r\n")
            },
            ..link_moves
        };
        std::fs::write(&from, "Rook\n").unwrap();
        let refused = move_note_with(
            &changed,
            root,
            "Notes/Broken.md",
            "Notes/Rook.md",
            "Rook\n",
            || {},
        );
        assert!(
            refused.is_err()
                && std::fs::read_to_string(&from).ok().as_deref() == Some("\u{feff}Rook\n")
                && std::fs::read_to_string(&to).ok().as_deref() == Some("Rook\r\n"),
            "The fallback keeps byte edits at both names"
        );
        std::fs::remove_file(&to).unwrap();
        std::fs::write(&from, text).unwrap();
        // A sync puts a new file at the old name between the link and the removal: the old name
        // keeps the synced words, the new name goes, and nothing was renamed (R4a).
        let synced_moves = Moves {
            rename: einval,
            link: |source, target| {
                std::fs::hard_link(source, target)?;
                let sync = source.with_extension("sync");
                std::fs::write(&sync, "Synced during the move.")?;
                std::fs::rename(&sync, source)
            },
            ..SYSTEM_MOVES
        };
        assert_eq!(
            move_note_with(
                &synced_moves,
                root,
                "Notes/Broken.md",
                "Notes/Rook.md",
                text,
                || {}
            ),
            Err("Notes/Broken.md changed on disk. Nothing was renamed.".to_owned()),
            "r4a-refused"
        );
        assert_eq!(
            std::fs::read_to_string(&from).unwrap(),
            "Synced during the move.",
            "r4a-synced-words-kept"
        );
        assert!(!to.exists(), "r4a-new-name-gone");
        std::fs::write(&from, text).unwrap();
        // Neither move is offered (hard links refused with EPERM, as on FAT): a plain refusal,
        // and both names keep what they held.
        let no_moves = Moves {
            rename: einval,
            link: |_, _| Err(std::io::Error::from_raw_os_error(libc::EPERM)),
            ..SYSTEM_MOVES
        };
        assert_eq!(
            move_note_with(
                &no_moves,
                root,
                "Notes/Broken.md",
                "Notes/Rook.md",
                text,
                || {}
            ),
            Err(NO_SAFE_MOVE.to_owned()),
            "re-check-3-refused"
        );
        assert_eq!(
            std::fs::read_to_string(&from).unwrap(),
            text,
            "re-check-3-source"
        );
        assert!(!to.exists(), "re-check-3-target");
        // Re-check 2, repair 1: the link works, then the old name cannot be removed (a folder
        // made read only). The new name goes again, so nothing moved, and the words say so.
        let keep_old = Moves {
            rename: einval,
            link: |source, target| std::fs::hard_link(source, target),
            remove: |path, seen| {
                if path.ends_with("Broken.md") {
                    batch::Written::Refused(batch::Refusal::Io(batch::Failed::new(
                        batch::Act::Delete,
                    )(
                        std::io::Error::from(std::io::ErrorKind::PermissionDenied),
                    )))
                } else {
                    (SYSTEM_MOVES.remove)(path, seen)
                }
            },
        };
        let refused = move_note_with(
            &keep_old,
            root,
            "Notes/Broken.md",
            "Notes/Rook.md",
            text,
            || {},
        );
        // The failed act is the removal of the old name: the words say delete, not save.
        assert_eq!(
            refused,
            Err(
                "Splat has no permission to delete Notes/Broken.md. Nothing was renamed."
                    .to_owned()
            ),
            "re-check-2-1-new-name-removed"
        );
        assert!(
            std::fs::read_to_string(&from).unwrap() == text && !to.exists(),
            "re-check-2-1-one-name"
        );
        // Neither name can be removed: both stay, and the words name both and the way out.
        let keep_both = Moves {
            rename: einval,
            link: |source, target| std::fs::hard_link(source, target),
            remove: |_, _| {
                batch::Written::Refused(batch::Refusal::Io(batch::Failed::new(batch::Act::Delete)(
                    std::io::Error::from(std::io::ErrorKind::PermissionDenied),
                )))
            },
        };
        let refused = move_note_with(
            &keep_both,
            root,
            "Notes/Broken.md",
            "Notes/Rook.md",
            text,
            || {},
        );
        assert_eq!(
            refused,
            Err(two_names("Notes/Broken.md", "Notes/Rook.md")),
            "re-check-2-1-two-names"
        );
        assert!(
            refused
                .unwrap_err()
                .contains("Delete Notes/Rook.md in your file manager"),
            "re-check-2-1-way-out"
        );
        assert!(
            std::fs::read_to_string(&from).unwrap() == text
                && std::fs::read_to_string(&to).unwrap() == text,
            "re-check-2-1-both-names"
        );
        std::fs::remove_file(&to).unwrap();
        // The note changed on disk after the DM saw it.
        let refused = FileRename::apply(
            &crate::world::texts::Texts::new(),
            &campaign,
            ("Notes/Broken.md", "Notes/Rook.md"),
            "Old text",
            Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
        );
        assert!(refused.is_err() && !to.exists(), "fd5-changed");
        // The note moved away: nothing to rename.
        assert!(
            FileRename::apply(
                &crate::world::texts::Texts::new(),
                &campaign,
                ("Notes/Gone.md", "Notes/Rook.md"),
                text,
                Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
            )
            .is_err(),
            "fd5-gone"
        );
        // Notes that link to it, through the index the files check made (`ContentIndex::checked`):
        // by name, by path with words and with `.md`, by heading, in properties, by relative
        // Markdown links (escaped and in `<…>`), in a typed entry that is not a World note, in
        // a file with a byte order mark and CRLF line ends, and the moved note's own link to
        // itself. An alias link still leads to it and stays. A file that cannot be read when the
        // rename reads it is named.
        let write = |path: &str, words: &str| {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, words).unwrap();
        };
        let own = format!("{text}See [[Broken#Wings]] and [the wings](Broken.md#Wings).\n");
        write("Notes/Broken.md", &own);
        let a = "---\nrelated: '[[Broken]]'\n---\nSee [[Broken]], [[Notes/Broken|the rook]] and [[Notes/Broken.md]].\n[the map](Notes/Broken.md#Wings), [up](<Notes/Broken.md>) and [[Rookery]].\n";
        write("A.md", a);
        let b = "\u{feff}B: [[broken#Wings]].\r\nAgain: [[Broken]].\r\n";
        write("B.md", b);
        let gull = splat::content::formats::fixture(
            "Creatures/Gull.md",
            &format!(
                "splat_id: {}\nsplat_kind: creature\nsplat_name: Gull\nsplat_creature: {{}}\n",
                Uuid::new_v4()
            ),
            "Hunts near [[Broken]].\n",
        )
        .unwrap();
        write("Creatures/Gull.md", &gull);
        write("Tower.md", "---\naliases: [Rookery]\n---\n# Tower\n");
        write("Locked.md", "Locked: [[Broken]].\n");
        // A link in the properties alone: the link words hold the properties too.
        write("Props.md", "---\nrelated: '[[Broken]]'\n---\n# Props\n");
        // A note whose extension is in capitals is a note too (`is_note_file`).
        write("Upper.MD", "Up: [[Broken]].\n");
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            root.join("Locked.md"),
            std::fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        let rename = FileRename::apply(
            &crate::world::texts::Texts::new(),
            &campaign,
            ("Notes/Broken.md", "Notes/Rook.md"),
            &own,
            Arc::clone(&index),
        )
        .unwrap();
        std::fs::set_permissions(
            root.join("Locked.md"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert!(!from.exists(), "fd5-moved");
        let on_disk = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(
            on_disk("Notes/Rook.md"),
            format!("{text}See [[Rook#Wings]] and [the wings](Rook.md#Wings).\n"),
            "fd5-self-links"
        );
        assert_eq!(
            on_disk("A.md"),
            "---\nrelated: '[[Rook]]'\n---\nSee [[Rook]], [[Notes/Rook|the rook]] and [[Notes/Rook.md]].\n[the map](Notes/Rook.md#Wings), [up](<Notes/Rook.md>) and [[Rookery]].\n"
        );
        assert_eq!(
            on_disk("B.md"),
            "\u{feff}B: [[Rook#Wings]].\r\nAgain: [[Rook]].\r\n",
            "fd5-bom-crlf"
        );
        assert_eq!(
            on_disk("Creatures/Gull.md"),
            gull.replace("[[Broken]]", "[[Rook]]"),
            "fd5-typed-entry"
        );
        assert_eq!(on_disk("Locked.md"), "Locked: [[Broken]].\n");
        assert_eq!(
            on_disk("Props.md"),
            "---\nrelated: '[[Rook]]'\n---\n# Props\n",
            "fd5-properties-only"
        );
        assert_eq!(
            on_disk("Upper.MD"),
            "Up: [[Rook]].\n",
            "fd5-capital-extension"
        );
        let message = rename.message();
        assert!(
            message.starts_with(
                "The file is now Rook.md. Links in 6 files now name it. Kept Locked.md: "
            ),
            "unread-named: {message}"
        );
        // Review repair 3: the Undo belongs to its campaign. Another campaign with a note at the
        // same relative path, holding the same bytes, moves nothing (where it shows is its
        // owner's: `NoteOwner`).
        let other_dir = tempfile::tempdir().unwrap();
        let other = Campaign {
            id: Uuid::new_v4(),
            path: other_dir.path().into(),
            ..campaign.clone()
        };
        std::fs::create_dir_all(other_dir.path().join("Notes")).unwrap();
        std::fs::write(
            other_dir.path().join("Notes/Rook.md"),
            on_disk("Notes/Rook.md"),
        )
        .unwrap();
        assert_eq!(
            rename
                .undo(&crate::world::texts::Texts::new(), &other)
                .err()
                .as_deref(),
            Some(<FileRename as OfCampaign>::REFUSED),
            "review-3-undo-refused"
        );
        assert!(
            other_dir.path().join("Notes/Rook.md").exists()
                && !other_dir.path().join("Notes/Broken.md").exists(),
            "review-3-other-bytes"
        );
        // Undo refuses while a new file holds the old path, and keeps both.
        std::fs::write(&from, "A new note.").unwrap();
        assert!(
            rename
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .is_err(),
            "fd5-undo-target-exists"
        );
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "A new note.");
        let renamed_own = format!("{text}See [[Rook#Wings]] and [the wings](Rook.md#Wings).\n");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            renamed_own,
            "a refused Undo leaves the moved file's links"
        );
        assert_eq!(
            on_disk("A.md").lines().nth(3),
            Some("See [[Rook]], [[Notes/Rook|the rook]] and [[Notes/Rook.md]]."),
            "a refused Undo leaves the links"
        );
        std::fs::remove_file(&from).unwrap();
        std::fs::remove_file(&to).unwrap();
        assert!(
            rename
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .is_err_and(|words| words.starts_with("Splat cannot find Notes/Rook.md."))
                && !from.exists(),
            "Rename Undo names a missing destination"
        );
        // Undo refuses when the renamed file changed since.
        std::fs::write(&to, format!("{renamed_own}\nAn outside edit.\n")).unwrap();
        assert!(
            rename
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .is_err(),
            "fd5-undo-changed"
        );
        assert!(!from.exists());
        assert_eq!(
            on_disk("A.md").lines().nth(3),
            Some("See [[Rook]], [[Notes/Rook|the rook]] and [[Notes/Rook.md]]."),
            "a refused Undo leaves the links"
        );
        std::fs::write(&to, &renamed_own).unwrap();
        // A sync changes the creature after the rename: Undo puts the others back, byte for
        // byte (the byte order mark and CRLF of B too), and names it, which keeps its words.
        let synced = format!("{}Synced.\n", gull.replace("[[Broken]]", "[[Rook]]"));
        std::fs::write(root.join("Creatures/Gull.md"), &synced).unwrap();
        let kept = rename
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&from).unwrap(), own, "fd5-undo");
        assert!(!to.exists(), "fd5-undo-moved");
        assert_eq!(on_disk("A.md"), a);
        assert_eq!(on_disk("B.md"), b, "fd5-undo-bom-crlf");
        assert_eq!(on_disk("Creatures/Gull.md"), synced);
        assert!(kept.is_some_and(|words| words.starts_with("Kept Creatures/Gull.md: ")));
        // A note that answers to the old name by an alias makes a bare link mean two notes:
        // it stays, and only the path form changes.
        write("Other.md", "---\naliases: [Broken]\n---\n# Other\n");
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        FileRename::apply(
            &crate::world::texts::Texts::new(),
            &campaign,
            ("Notes/Broken.md", "Notes/Rook.md"),
            &own,
            Arc::clone(&index),
        )
        .unwrap();
        assert_eq!(
            on_disk("A.md").lines().nth(3),
            Some("See [[Broken]], [[Notes/Rook|the rook]] and [[Notes/Rook.md]]."),
            "fd5-ambiguous-bare-stays"
        );
    }

    #[test]
    fn iter8_optional_links_warn_only_when_set_and_unresolved() {
        for (value, expected) in [
            ("null", false),
            ("''", false),
            ("'  '", false),
            ("'[[Nowhere]]'", true),
        ] {
            for (key, warning) in [
                ("in", LinkProblem::PlaceNotFound),
                ("home", LinkProblem::HomeNotFound),
                ("creature", LinkProblem::StatBlockNotFound),
                ("leader", LinkProblem::RelationshipNotFound("Leader")),
                (
                    "participants",
                    LinkProblem::RelationshipNotFound("Participants"),
                ),
            ] {
                let dir = tempfile::tempdir().unwrap();
                let campaign = sample_campaign(dir.path());
                let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
                let path = dir.path().join("NPCs/Rook.md");
                let field = match key {
                    "creature" => "splat_stat_block",
                    "home" => "splat_home",
                    "leader" => "splat_leader",
                    "participants" => "splat_participants",
                    _ => "splat_in",
                };
                let file = fs::read_to_string(&path).unwrap().replacen(
                    "---\n",
                    &format!("---\n{field}: {value}\n"),
                    1,
                );
                fs::write(path, file).unwrap();
                let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
                let item = &index.items[index.position(id).unwrap()];
                assert_eq!(
                    broken_links(item, &index).contains(&warning),
                    expected,
                    "FD-1-{key}-{value}"
                );
            }
        }
    }

    #[test]
    fn iter12_d_fd1_a_place_with_two_matches_needs_fixing() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
        for folder in ["Locations", "Other"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(
                dir.path().join(format!("{folder}/Watch House.md")),
                "# Watch House\n",
            )
            .unwrap();
        }
        let path = dir.path().join("NPCs/Rook.md");
        let file = fs::read_to_string(&path).unwrap();
        for (place, expected) in [
            ("[[Watch House]]", vec![LinkProblem::PlaceMatches(2)]),
            // `Always use this one` writes the chosen file's path. The warning goes.
            ("[[Locations/Watch House]]", vec![]),
            // Neighbour: a missing place still says not found, not matches.
            ("[[Nowhere]]", vec![LinkProblem::PlaceNotFound]),
        ] {
            fs::write(
                &path,
                file.replacen("---\n", &format!("---\nsplat_in: '{place}'\n"), 1),
            )
            .unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(id).unwrap()];
            assert!(item.entry.flags.is_empty(), "fixture {place} reads");
            assert_eq!(broken_links(item, &index), expected, "FD1-{place}");
        }
        assert_eq!(
            LinkProblem::PlaceMatches(2).to_string(),
            "Place has 2 matches",
            "FD1-words"
        );

        // Round 29 FI2: one fault record per note, found once per index. The row's words, the
        // header's count and the count's menu read the same records. Rook keeps `[[Nowhere]]`;
        // a renamed note and a duplicate join it, and a plain note has none.
        let mara = create_entry(&campaign, "Mara", &WorldType::NPC).unwrap();
        fs::rename(
            dir.path().join("NPCs/Mara.md"),
            dir.path().join("NPCs/Vell.md"),
        )
        .unwrap();
        let gate = create_entry(&campaign, "Gate", &WorldType::LOCATION).unwrap();
        let gate_path = {
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            dir.path()
                .join(&index.items[index.position(gate).unwrap()].entry.path)
        };
        fs::copy(&gate_path, gate_path.with_file_name("Gate copy.md")).unwrap();
        let plain = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let scans = crate::lookup::FAULT_SCANS.get();
        let faults = index.note_faults();
        // By path: two files that claim one identity have no one position by id.
        let at_path = |path: &std::path::Path| {
            let relative = path.strip_prefix(dir.path()).unwrap().to_string_lossy();
            index
                .items
                .iter()
                .position(|item| item.entry.path == relative)
                .unwrap()
        };
        let fault_of = |id| faults.of_note(index.position(id).unwrap()).cloned();
        assert_eq!(
            fault_of(id),
            Some(NoteFault::Links(vec![LinkProblem::PlaceNotFound]))
        );
        assert_eq!(fault_of(mara), Some(NoteFault::Renamed(None)));
        assert_eq!(NoteFault::Renamed(None).words(), "File name differs");
        assert_eq!(
            NoteFault::Renamed(Some("Vell.md".into())).words(),
            "File name differs · Vell.md"
        );
        assert_eq!(
            NoteFault::Renamed(Some("Vell.md".into()))
                .narrow_words()
                .as_deref(),
            Some("Vell.md")
        );
        assert_eq!(
            faults.of_note(at_path(&gate_path)).cloned(),
            Some(NoteFault::Duplicate)
        );
        assert_eq!(fault_of(plain), None);
        // The menu lists exactly the notes with a record, so the count is their number.
        let listed: Vec<_> = faults.listed().collect();
        assert!(listed.iter().all(|&at| faults.of_note(at).is_some()));
        for at in index.world_groups("").values().flatten().map(|(at, _)| *at) {
            assert_eq!(faults.of_note(at).is_some(), listed.contains(&at), "{at}");
        }
        // Asked again, as every frame asks: no second scan of the notes' bodies.
        let _ = index.note_faults();
        let _ = index.note_faults().listed().len();
        assert_eq!(crate::lookup::FAULT_SCANS.get(), scans + 1);
    }

    #[test]
    fn iter13_d_sd2_mixed_link_problems_need_fixing_and_missing_ones_are_broken() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
        for folder in ["Locations", "Other"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(
                dir.path().join(format!("{folder}/Watch House.md")),
                "# Watch House\n",
            )
            .unwrap();
        }
        // Round 23 FG2: a place whose `In` leads back to Rook makes a loop.
        let loop_two = create_entry(&campaign, "Loop Two", &WorldType::LOCATION).unwrap();
        let loop_path = {
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            dir.path()
                .join(&index.items[index.position(loop_two).unwrap()].entry.path)
        };
        let loop_file = fs::read_to_string(&loop_path).unwrap();
        fs::write(
            &loop_path,
            loop_file.replacen("---\n", "---\nsplat_in: '[[Rook]]'\n", 1),
        )
        .unwrap();
        let path = dir.path().join("NPCs/Rook.md");
        let file = fs::read_to_string(&path).unwrap();
        for (fields, expected, words) in [
            // Round 23 FG2: a note in a place loop names the loop on its row.
            (
                "splat_in: '[[Loop Two]]'\n",
                vec![LinkProblem::PlaceLoop],
                "Place loop",
            ),
            // A loop and a missing group: the loop is not a broken link.
            (
                "splat_in: '[[Loop Two]]'\nsplat_part_of: ['[[Nowhere]]']\n",
                vec![LinkProblem::PlaceLoop, LinkProblem::GroupNotFound],
                "2 links need fixing",
            ),
            // Lookalike: a place that does not lead back is no loop.
            ("splat_in: '[[Locations/Watch House]]'\n", vec![], ""),
            // A place with two matches and a missing group: one waits for a choice.
            (
                "splat_in: '[[Watch House]]'\nsplat_part_of: ['[[Nowhere]]']\n",
                vec![LinkProblem::PlaceMatches(2), LinkProblem::GroupNotFound],
                "2 links need fixing",
            ),
            // Two missing targets are broken links.
            (
                "splat_in: '[[Nowhere]]'\nsplat_part_of: ['[[Elsewhere]]']\n",
                vec![LinkProblem::PlaceNotFound, LinkProblem::GroupNotFound],
                "2 broken links",
            ),
            // Neighbour: a single place with two matches names itself.
            (
                "splat_in: '[[Watch House]]'\n",
                vec![LinkProblem::PlaceMatches(2)],
                "Place has 2 matches",
            ),
            // Neighbour: a single missing group names itself.
            (
                "splat_part_of: ['[[Nowhere]]']\n",
                vec![LinkProblem::GroupNotFound],
                "Group not found",
            ),
        ] {
            fs::write(&path, file.replacen("---\n", &format!("---\n{fields}"), 1)).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(id).unwrap()];
            assert!(item.entry.flags.is_empty(), "fixture {fields} reads");
            let problems = broken_links(item, &index);
            assert_eq!(problems, expected, "SD2-problems-{fields}");
            if !words.is_empty() {
                assert_eq!(link_problem_words(&problems), words, "SD2-words-{fields}");
            }
            // The other end of the loop names the loop too, and only while Rook closes it.
            let other = &index.items[index.position(loop_two).unwrap()];
            assert_eq!(
                broken_links(other, &index).contains(&LinkProblem::PlaceLoop),
                fields.contains("Loop Two"),
                "FG2-other-end-{fields}"
            );
        }
    }

    #[test]
    fn iter11_d_fd1_each_missing_group_is_a_broken_link() {
        for (groups, expected) in [
            ("['[[Nowhere]]']", 1),
            ("['[[Nowhere]]', '[[Elsewhere|the else]]']", 2),
            ("['[[Arena Guild]]', '[[Nowhere]]']", 1),
            ("['[[Factions/Arena Guild|the arena]]']", 0),
            ("['[[Arena Guild]]']", 0),
            ("[]", 0),
            ("['']", 0),
            ("['  ']", 0),
            // A key with no value reads as an empty list.
            ("", 0),
            ("# No groups yet.", 0),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = sample_campaign(dir.path());
            let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
            create_entry(&campaign, "Arena Guild", &WorldType::from_words("faction")).unwrap();
            let path = dir.path().join("NPCs/Rook.md");
            let file = fs::read_to_string(&path).unwrap().replacen(
                "---\n",
                &format!("---\nsplat_part_of: {groups}\n"),
                1,
            );
            fs::write(path, file).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(id).unwrap()];
            assert!(item.entry.flags.is_empty(), "fixture {groups} reads");
            let problems = broken_links(item, &index);
            assert_eq!(
                problems
                    .iter()
                    .filter(|problem| **problem == LinkProblem::GroupNotFound)
                    .count(),
                expected,
                "FD1-{groups}"
            );
            // Neighbour: Part of adds no In or Stat block warning.
            assert_eq!(problems.len(), expected, "FD1-only-groups-{groups}");
        }
    }

    #[test]
    fn r9_status_shows_in_the_status_row_or_on_the_kind_line_never_both() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        assert_eq!(
            status(&item.entry),
            "alive",
            "R9-fixture: a new NPC is alive"
        );
        // A campaign NPC in a reader that may change it: the Status row shows the status.
        let place = ReaderStatus::of(item, &index, true);
        assert_eq!(place, ReaderStatus::Row, "R9-row");
        assert_eq!(
            place.kind_words(item, false),
            "NPC",
            "R9-row: no status on the kind line"
        );
        // The same entry where no Status row is drawn: the kind line keeps its status.
        let place = ReaderStatus::of(item, &index, false);
        assert_eq!(place, ReaderStatus::KindLine, "R9-kind-line");
        assert_eq!(
            place.kind_words(item, false),
            "NPC · alive",
            "R9-kind-line: the status stays"
        );
    }

    #[test]
    fn iter8_d2_compact_reader_warns_only_for_nonempty_unresolved_links() {
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        for key in ["splat_in", "splat_home", "splat_stat_block"] {
            for (value, warning) in [("''", false), ("'  '", false), ("'[[Nowhere]]'", true)] {
                let dir = tempfile::tempdir().unwrap();
                let campaign = sample_campaign(dir.path());
                let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
                let path = dir.path().join("NPCs/Rook.md");
                let file = fs::read_to_string(&path).unwrap().replacen(
                    "---\n",
                    &format!("---\n{key}: {value}\n"),
                    1,
                );
                fs::write(path, file).unwrap();
                let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
                let item = &index.items[index.position(id).unwrap()];
                // World's reader and Lookup's compact one show the same rows (`value_rows`).
                let reader = Reader {
                    compact: true,
                    sides: Some(Vec::new()),
                    ..Default::default()
                };
                let rows = reader.value_rows(item, &index);
                // The Status row, the block's last row: `Add to fight` is on the title line
                // (round 28 FJ7), so it no longer stands for the block.
                assert!(
                    rows.last().is_some_and(|row| row.label == "Status"),
                    "D2-compact-fixture: compact reader rows must show"
                );
                actual.push((
                    key,
                    value,
                    rows.iter()
                        .any(|row| matches!(row.value, model::ValueShown::Missing(_))),
                ));
                expected.push((key, value, warning));
            }
        }
        assert_eq!(
            actual, expected,
            "D2-compact: empty optional links have no warning; unresolved links keep it"
        );
    }

    /// Round 30 FH3, SH2, AH3, FB14, FE15: World's reader and Lookup's show the same value rows
    /// with the same Change for one entry, whatever the value's state: set, not found, unset,
    /// or a Part of list that was not read.
    #[test]
    fn s30_both_readers_show_the_same_value_rows_and_change() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        create_entry(&campaign, "Gate", &WorldType::LOCATION).unwrap();
        create_entry(&campaign, "Ash Guild", &WorldType::from_words("faction")).unwrap();
        let rows = |head: &str, unread: bool| {
            let id = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
            let path = dir.path().join("NPCs/Rook.md");
            let file =
                fs::read_to_string(&path)
                    .unwrap()
                    .replacen("---\n", &format!("---\n{head}"), 1);
            fs::write(&path, file).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(id).unwrap()];
            let drawn = [false, true].map(|compact| {
                let reader = Reader {
                    compact,
                    sides: Some(Vec::new()),
                    group_fault: unread.then(|| GroupFault {
                        id,
                        generation: 0,
                        unread: Some(fields::Unread {
                            line: 9,
                            reason: "Line 9: Part of was not read.".into(),
                            whole: "Line 9: Part of was not read.".into(),
                        }),
                        notices: Vec::new(),
                        entry: None,
                    }),
                    ..Default::default()
                };
                let mut changes: Vec<String> = reader
                    .value_rows(item, &index)
                    .iter()
                    .map(|row| format!("Change {}", row.label))
                    .collect();
                changes.sort();
                changes
            });
            fs::remove_file(&path).unwrap();
            drawn
        };
        let wanted = [
            "Change Aliases",
            "Change Disposition toward party",
            "Change Home base",
            "Change Occupation",
            "Change Part of",
            "Change Place",
            "Change Portrait",
            "Change Pronouns",
            "Change Relationships",
            "Change Role in organization",
            "Change Species",
            "Change Stat block",
            "Change Status",
            "Change Tags",
            "Change Visibility",
        ];
        for (head, unread) in [
            (
                "splat_in: '[[Gate]]'\nsplat_part_of: ['[[Ash Guild]]']\n",
                false,
            ),
            (
                "splat_in: '[[Nowhere]]'\nsplat_stat_block: '[[Nobody]]'\n",
                false,
            ),
            ("", true),
        ] {
            let [page, lookup] = rows(head, unread);
            assert_eq!(page, wanted, "S30-rows-fixture: World's rows for {head:?}");
            assert_eq!(
                lookup, page,
                "S30-rows: Lookup's rows for {head:?} are World's"
            );
        }
    }

    #[test]
    fn i19_h1_world_notice_names_the_change_and_undo() {
        // A place change's Undo names its verb and its object, as the result's words do.
        assert_eq!(
            ChangeKind::Place.undo_step("Rook", "Rook.md").label(),
            "Undo change to Place"
        );
        assert_eq!(
            ChangeKind::PartOf.undo_step("Rook", "Rook.md").label(),
            "Undo change to Part of"
        );
    }

    #[test]
    fn integrity_d27_focus_checks_include_run_json_files() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("Encounter Runs");
        fs::create_dir_all(&runs).unwrap();
        let fingerprint = |root: &Path| {
            let mut seen = HashMap::new();
            stamps(root, &mut seen);
            seen
        };
        let before = fingerprint(dir.path());
        let path = runs.join("fight.json");
        fs::write(&path, "run").unwrap();
        let saved = fingerprint(dir.path());
        assert_ne!(saved, before);
        fs::write(&path, "DM changed the run").unwrap();
        assert_ne!(fingerprint(dir.path()), saved);
    }

    fn note(dir: &Path, path: &str, text: &str) {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn renaming_links_keeps_aliases_headings_code_and_other_targets() {
        let text = "[[Cinder Wolf]] [[Cinder Wolf#Bite|fang]] [[Other/Cinder Wolf]] ![[cinder wolf#^den]] `[[Cinder Wolf]]`\n```md\n[[Cinder Wolf]]\n```\n";
        let (after, count) = rename_note_links(text, "Cinder Wolf", "Ash Wolf");
        assert_eq!(count, 3);
        assert_eq!(
            after,
            text.replacen("[[Cinder Wolf]]", "[[Ash Wolf]]", 1)
                .replace("[[Cinder Wolf#Bite|fang]]", "[[Ash Wolf#Bite|fang]]")
                .replace("![[cinder wolf#^den]]", "![[Ash Wolf#^den]]")
        );
        // A note named Timeline: its own links follow it; an event's link keeps its name.
        let text = "[[Timeline]] [[Timeline#Days]] [[Timeline#^t-1|Storm]]\n";
        let (after, count) = rename_note_links(text, "Timeline", "Calendar");
        assert_eq!(
            after, "[[Calendar]] [[Calendar#Days]] [[Timeline#^t-1|Storm]]\n",
            "an event's link is not a link to the note named Timeline"
        );
        assert_eq!(count, 2, "two links to the note named Timeline");
        let (after, _) =
            rename_note_links("| [[Cinder Wolf\\|fang]] |\n", "Cinder Wolf", "Ash Wolf");
        assert_eq!(
            after, "| [[Ash Wolf\\|fang]] |\n",
            "a link in a table keeps its escaped bar"
        );
    }

    #[test]
    fn world_identity_repair_writes_only_its_file_and_undo_keeps_later_edits() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Test", dir.path());
        let before = splat::content::formats::patch_model(
            &crate::library::note_text("Rook", "world", None),
            &[(
                "splat_world",
                Some(serde_yaml_ng::from_str("{type: npc}").unwrap()),
            )],
        )
        .unwrap();
        fs::write(dir.path().join("Rook.md"), &before).unwrap();
        let path = "Rook copy.md";
        let file = dir.path().join(path);
        fs::write(&file, &before).unwrap();
        let shown = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let copy = shown.duplicate_world[path]
            .iter()
            .find(|copy| copy.path() == path)
            .unwrap();
        let mut reader = Reader::default();
        let elsewhere = tempfile::tempdir().unwrap();
        let moved = Campaign::local(campaign.id, "Test", elsewhere.path());
        fs::write(moved.path.join(path), &before).unwrap();
        reader.separate(&moved, copy);
        assert!(
            reader.held.results.newest_first().is_empty()
                && fs::read_to_string(moved.path.join(path)).unwrap() == before
                && reader.error.as_ref().is_some_and(|why| why.contains(path)),
            "duplicate-world-scope: a copied campaign is a different folder"
        );
        let other = crate::library::note_text("Sparrow", "world", None);
        fs::write(&file, &other).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let open = |name: &str| {
            index
                .items
                .iter()
                .find(|item| item.entry.path == name)
                .unwrap()
        };
        for name in [path, "Rook.md"] {
            let item = open(name);
            reader
                .texts()
                .view(&campaign, item, texts::Place::World)
                .unwrap();
            reader.texts().edited(
                campaign.id,
                item.entry.id,
                texts::Place::World,
                "Still typing.",
            );
        }
        reader.error = None;
        reader.separate(&campaign, copy);
        assert!(
            reader.held.results.newest_first().is_empty()
                && fs::read_to_string(&file).unwrap() == other
                && fs::read_to_string(dir.path().join("Rook.md")).unwrap() == before
                && reader.error.as_ref().is_some_and(|why| why.contains(path)),
            "duplicate-world-replaced: refuse before saving either open draft"
        );
        fs::write(&file, &before).unwrap();
        let expected = copy.in_campaign(&campaign).unwrap();
        let changed = format!("{before}\nFrom the editor.");
        let raced = texts::Texts::new().write(&campaign, path, expected, |bytes| {
            fs::write(&file, &changed).unwrap();
            copy.separate(bytes, Uuid::new_v4()).map(|(_, after)| after)
        });
        assert!(
            raced.is_err() && fs::read_to_string(&file).unwrap() == changed,
            "duplicate-world-race: a later edit wins even with the same ID"
        );
        fs::write(&file, &before).unwrap();
        let (undo, id) =
            super::new_identity(&crate::world::texts::Texts::new(), &campaign, copy).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("Rook.md")).unwrap(),
            before
        );
        assert_eq!(undo.message(), "Rook copy.md is now a separate note.");
        // Round 29 FG5: the Undo names the copy, as the encounter editor's does.
        assert_eq!(
            undo.undo_step("Rook copy").label(),
            "Undo separate Rook copy.md"
        );
        assert_eq!(Entry::parse("copy.md", undo.after()).unwrap().id, id);
        let repaired = Entry::parse("copy.md", undo.after()).unwrap();
        assert_eq!(repaired.name, "Rook copy");
        assert!(repaired.body.contains("# Rook copy\n"));
        undo.undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("Rook copy.md")).unwrap(),
            before
        );
        let (undo, _) =
            super::new_identity(&crate::world::texts::Texts::new(), &campaign, copy).unwrap();
        fs::write(
            dir.path().join("Rook copy.md"),
            format!("{}\nExternal edit.", undo.after()),
        )
        .unwrap();
        assert!(
            undo.undo(&crate::world::texts::Texts::new(), &campaign)
                .is_err()
        );
    }

    #[test]
    fn a_note_is_found_by_its_role_and_not_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sessions = root.join("Sessions");
        note(root, "Setting.md", "# Setting\n");
        note(root, "Powers/Verori.md", "# Verori\n");
        note(root, "Sessions/Beside the sessions.md", "World\n");
        note(
            root,
            "Sessions/Session 1.md",
            "---\nsession_id: x\n---\nWe met.\n",
        );
        note(
            root,
            "Sessions/Timeline.md",
            "---\ntimeline_version: 2\n---\n",
        );
        note(root, "Sessions/Templates/Lazy.md", "Template\n");
        note(root, "Sessions/Recordings/a/a.transcript.md", "raw\n");
        note(
            root,
            "Sessions/Recordings/a/a.marked.md",
            "---\nmarked_model: x\n---\nbest\n",
        );
        note(root, "Sessions/Recordings/a/a.review.md", "no\n");
        note(root, "Sessions/Recordings/b/b.transcript.md", "only\n");
        note(root, "Trackers.md", "---\ntrackers_version: 1\n---\n");
        note(root, "Entry.md", "---\nsplat_schema: 2\n---\n");
        note(root, ".obsidian/plugins/a/README.md", "no\n");
        note(root, ".trash/Old.md", "no\n");
        fs::write(root.join("Map.PNG"), b"x").unwrap();
        let scan = scan(root, &sessions);
        let found: Vec<_> = scan
            .notes
            .iter()
            .map(|n| (n.path.as_str(), n.role))
            .collect();
        assert_eq!(
            found,
            [
                ("Powers/Verori.md", Role::World),
                ("Sessions/Beside the sessions.md", Role::World),
                ("Sessions/Recordings/a/a.marked.md", Role::Transcript),
                ("Sessions/Recordings/b/b.transcript.md", Role::Transcript),
                ("Sessions/Session 1.md", Role::Session),
                ("Setting.md", Role::World),
            ]
        );
        assert_eq!(scan.notes[2].body, "best\n");
        assert!(matches!(scan.images.find("map.png"), ImageFound::Found(_)));
        // A campaign inside a larger vault: an image in the vault's attachment folder (its own
        // folder here) is named as outside the campaign, and not shown; one of the campaign's
        // own with another name is found.
        let vault = root.join("Vault");
        let campaign = vault.join("Campaign");
        fs::create_dir_all(vault.join(".obsidian")).unwrap();
        fs::create_dir_all(&campaign).unwrap();
        fs::write(vault.join("Pasted.png"), b"x").unwrap();
        fs::write(vault.join("Notes.txt"), b"x").unwrap();
        fs::write(campaign.join("Own.png"), b"x").unwrap();
        fs::create_dir_all(campaign.join("Campaign")).unwrap();
        fs::write(campaign.join("Map.png"), b"map").unwrap();
        let other = campaign.join("Campaign/Map.png");
        fs::write(&other, b"other").unwrap();
        let sessions = vault.join("Other sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::write(sessions.join("Map.png"), b"external").unwrap();
        let scan = super::scan(&campaign, &sessions);
        assert_eq!(
            scan.images.find("pasted.png"),
            ImageFound::Outside("pasted.png".to_owned())
        );
        assert_eq!(scan.images.find("Notes.txt"), ImageFound::Missing);
        assert!(matches!(scan.images.find("own.png"), ImageFound::Found(_)));
        let mut images = scan.images;
        let map = campaign.join("Map.png");
        assert_eq!(images.find("/Campaign/Map.png"), ImageFound::Found(&map));
        assert_eq!(images.find("Campaign/Map.png"), ImageFound::Found(&other));
        images.remove("Map.png");
        assert_eq!(images.find("/Campaign/Map.png"), ImageFound::Missing);
        images.add("Map.png", map.clone());
        assert_eq!(images.find("/Campaign/Map.png"), ImageFound::Found(&map));
    }

    #[test]
    fn a_session_folder_at_the_root_hides_no_world_note() {
        let dir = tempfile::tempdir().unwrap();
        note(dir.path(), "Setting.md", "# Setting\n");
        note(dir.path(), "Timeline.md", "---\ntimeline_version: 2\n---\n");
        note(
            dir.path(),
            "Trackers.md",
            "---\ntrackers_version: 1\nchanges: []\n---\n",
        );
        let scan = scan(dir.path(), dir.path());
        assert_eq!(
            scan.notes
                .iter()
                .map(|note| note.path.as_str())
                .collect::<Vec<_>>(),
            ["Setting.md"]
        );
        // The scan and the ledger's reader use one rule: a ledger with a quoted key is one.
        let quoted = "---\n\"trackers_version\": 1\nchanges: []\n---\n";
        assert!(splat_campaign::trackers::ledger::Ledger::parse(quoted).is_ok());
        note(dir.path(), "Trackers.md", quoted);
        assert_eq!(super::scan(dir.path(), dir.path()).notes.len(), 1);
        // A note of the DM's named Trackers.md that is no ledger stays a world note.
        note(
            dir.path(),
            "Trackers.md",
            "---\ntags: [race]\n---\n\n# Trackers\n",
        );
        let scan = super::scan(dir.path(), dir.path());
        assert_eq!(scan.notes.len(), 2);
    }

    #[test]
    fn links_become_reader_links_outside_code() {
        let mut images = Images::from_paths(&[("Map.png", "/c/Map.png")]);
        images.add_outside("Art.png");
        let body = "See [[Verori]], [[Gate Mechanics#Reliability]] and [[Kaun|the East]].\n\
                    ![[Map.png]]\n![[Gone.png]]\n![[art.png]]\n`[[code]]`\n```\n[[fence]]\n```\n";
        let text = with_links(body, &images);
        // The rewrite records each change it makes: every other byte is the source's.
        let escaped = format!("{body}[[Ash|edge[é]]] and ![[Note#Part]] Ünï\n");
        for body in [body, escaped.as_str()] {
            let (text, replaced) =
                with_named_links_recorded(body, &images, &HashMap::new(), |_| NOTE_LINK);
            assert_eq!(text, with_named_links(body, &images, &HashMap::new()));
            assert_records_line_up(body, &text, &replaced);
        }
        assert!(text.contains("[Verori](<splat-note:Verori>)"));
        assert!(text.contains("[Reliability](<splat-note:Gate Mechanics#Reliability>)"));
        assert!(text.contains("[the East](<splat-note:Kaun>)"));
        assert!(text.contains("[image](<splat-file:/c/Map.png>)"));
        assert!(text.contains("(Image not found: Gone\\.png)"));
        assert!(
            text.contains(
                "(Image outside the campaign: art\\.png. Move it into the campaign folder to show it here.)"
            ),
            "{text}"
        );
        // An embed's path finds its image as Obsidian does: the written path, then the one
        // image whose path ends with it. Two images with the name are a named state.
        let maps = Images::from_paths(&[
            ("Cellar/map.png", "/c/Cellar/map.png"),
            ("Castle/map.png", "/c/Castle/map.png"),
            ("Maps/Old/keep.png", "/c/Maps/Old/keep.png"),
            // Two files whose paths differ only in case are two images.
            ("Tower/Gate.png", "/c/Tower/Gate.png"),
            ("Tower/gate.png", "/c/Tower/gate.png"),
        ]);
        for (embed, shows) in [
            (
                "![[Cellar/map.png]]",
                "[image](<splat-file:/c/Cellar/map.png>)",
            ),
            (
                "![[castle/MAP.png]]",
                "[image](<splat-file:/c/Castle/map.png>)",
            ),
            (
                "![[Old/keep.png]]",
                "[image](<splat-file:/c/Maps/Old/keep.png>)",
            ),
            (
                "![[keep.png]]",
                "[image](<splat-file:/c/Maps/Old/keep.png>)",
            ),
            (
                "![[map.png]]",
                "(Two images are named map\\.png. Write the folder in the link.)",
            ),
            ("![[Attic/map.png]]", "(Image not found: Attic\\/map\\.png)"),
            (
                "![[Tower/Gate.png]]",
                "[image](<splat-file:/c/Tower/Gate.png>)",
            ),
            (
                "![[Tower/gate.png]]",
                "[image](<splat-file:/c/Tower/gate.png>)",
            ),
            (
                "![[gate.png]]",
                "(Two images are named gate\\.png. Write the folder in the link.)",
            ),
            (
                "![[TOWER/GATE.png]]",
                "(Two images are named GATE\\.png. Write the folder in the link.)",
            ),
        ] {
            let text = with_links(&format!("{embed}\n"), &maps);
            assert!(text.contains(shows), "{embed} shows {shows}: {text}");
        }
        assert!(text.contains("`[[code]]`"));
        assert!(text.contains("\n[[fence]]\n"));
        // Issue 994: the rewrite writes only the links the parse finds, so it changes no block.
        // A link's `|` in a table row is a cell's bar: no link, and the row stays as written,
        // while a campaign image on another line is written all the same. With the `|` escaped
        // the link is in its cell, and is written.
        let table = "| [[Kaun|the East]] | Cost |\n| --- | --- |\n| Ace | two |\n";
        let row = "| Place | Cost |\n|---|---|\n| [[Kaun|the East]] | 2 gp |\n";
        for table in [table, row] {
            let note = format!("{table}\n![[Map.png]]\n");
            assert_eq!(
                with_links(&note, &images),
                format!("{table}\n[image](<splat-file:/c/Map.png>)\n"),
                "a link the parse does not find stays as written"
            );
            let escaped = table.replacen("Kaun|", "Kaun\\|", 1);
            assert!(with_links(&escaped, &images).contains("[the East](<splat-note:Kaun>)"));
        }
        // A link whose `|` keeps its line from being a table's head stays as written: with its
        // `|` the line has two cells and the delimiter row one, so there is no table; without
        // it there would be one.
        let head = "[[Kaun|the East]]\n| --- |\n";
        assert_eq!(
            with_links(head, &images),
            head,
            "a link that keeps its line a table's head stays as written"
        );
        assert_eq!(
            links_in(body),
            [
                "verori",
                "gate mechanics",
                "kaun",
                "map.png",
                "gone.png",
                "art.png"
            ]
        );
        assert_eq!(
            links_in("[[Timeline#^t-1|Storm]] [[Timeline]]"),
            ["timeline"],
            "an event's link names no note"
        );
    }

    #[test]
    fn headings_skip_code_and_keep_their_words() {
        assert_eq!(
            headings("# One\ntext\n## Two ##\n```\n# Not\n```\n#nope\n### Three\n"),
            ["One", "Two", "Three"]
        );
    }

    #[test]
    fn a_new_entry_parses_and_never_replaces_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let id = create_entry(&campaign, "Ashori: Deepcut", &WorldType::NPC).unwrap();
        let path = "NPCs/Ashori Deepcut.md";
        let text = fs::read_to_string(dir.path().join(path)).unwrap();
        let entry = Entry::parse(path, &text).unwrap();
        assert_eq!(entry.id, id);
        assert_eq!(entry.name, "Ashori: Deepcut");
        assert_eq!(world_type(&entry), WorldType::NPC);
        assert_eq!(status(&entry), "alive");
        assert!(create_entry(&campaign, "Ashori: Deepcut", &WorldType::NPC).is_err());
        assert!(create_entry(&campaign, " :: ", &WorldType::NPC).is_err());
        set_world_field(
            &crate::world::texts::Texts::new(),
            &campaign,
            &entry,
            "status",
            "dead".into(),
        )
        .unwrap();
        let text = fs::read_to_string(dir.path().join(path)).unwrap();
        let entry = Entry::parse(path, &text).unwrap();
        assert_eq!(status(&entry), "dead");
        assert_eq!(
            world_type(&entry),
            WorldType::NPC,
            "the rest of the entry stays"
        );
        assert!(text.ends_with(
            "# Ashori: Deepcut\n\n## Appearance\n\n## Personality and mannerisms\n\n## Voice\n\n\
             ## Motivations\n\n## Secrets\n\n## Background\n\n## Log\n"
        ), "the title and starter sections stay");
    }

    #[test]
    fn a_generated_npc_saves_its_attributes_and_never_replaces_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let npc = crate::npc_generator::Generated {
            name: "Tally".into(),
            attributes: ["Ink".into(), "Bored".into(), "A clean writ".into()],
        };
        let id = create_generated(&campaign, &npc).unwrap();
        let path = "NPCs/Tally.md";
        let text = fs::read_to_string(dir.path().join(path)).unwrap();
        let entry = Entry::parse(path, &text).unwrap();
        assert_eq!(entry.id, id);
        assert_eq!(world_type(&entry), WorldType::NPC);
        assert_eq!(status(&entry), "alive");
        assert!(
            text.ends_with(
                "# Tally\n\n- **Look:** Ink\n- **Manner:** Bored\n- **Want:** A clean writ\n"
            ),
            "a generated card keeps its summary without empty prompts"
        );
        assert!(!is_unwritten(&entry));
        let again = create_generated(&campaign, &npc).unwrap_err();
        assert!(again.contains("already exists"), "{again}");
        assert_eq!(fs::read_to_string(dir.path().join(path)).unwrap(), text);
    }

    /// AD2: the card's `Will save` path is the path Save NPC writes, for a campaign with no
    /// NPCs, NPCs in another folder, and NPCs at the campaign's root.
    #[test]
    fn iter15_d_ad2_the_card_promises_the_path_the_save_writes() {
        let npc_at = |path: &str, name: &str| {
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: npc\n---\n\n# {name}\n",
                splat::character::stable_id(path)
            )
        };
        for (existing, expected) in [
            (vec![], "NPCs/Wren Hallam.md"),
            (
                vec!["People/Rook.md", "People/Tally.md", "NPCs/Blot.md"],
                "People/Wren Hallam.md",
            ),
            (vec!["Rook.md"], "Wren Hallam.md"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = sample_campaign(dir.path());
            for path in &existing {
                let file = dir.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                let name = Path::new(path).file_stem().unwrap().to_string_lossy();
                fs::write(file, npc_at(path, &name)).unwrap();
            }
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let promised = new_entry_path(Some(&index), "Wren Hallam", &WorldType::NPC);
            assert_eq!(promised, expected, "AD2-promise: {existing:?}");
            let npc = crate::npc_generator::Generated {
                name: "Wren Hallam".into(),
                attributes: ["Ink".into(), "Bored".into(), "A writ".into()],
            };
            create_generated(&campaign, &npc).unwrap();
            assert!(
                dir.path().join(&promised).is_file(),
                "AD2-write: the save wrote the promised {promised} for {existing:?}"
            );
        }
    }
    fn sample_campaign(root: &Path) -> Campaign {
        Campaign::local(Uuid::new_v4(), "Sample", root)
    }

    #[test]
    fn a_parked_place_must_still_be_the_same_eligible_location_at_save() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let gate = create_entry(&campaign, "Gate", &WorldType::LOCATION).unwrap();
        let path = dir.path().join("Locations/Gate.md");
        let original = fs::read_to_string(&path).unwrap();
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let index = load();
        let picked = SuggestedPlace::picked(&index, gate).unwrap();
        let mut draft = serde_yaml_ng::to_value(&picked).unwrap();
        let parked: SuggestedPlace = serde_yaml_ng::from_value(draft.clone()).unwrap();
        assert_eq!(parked.id(&index), Some(gate));
        let save = |index: &ContentIndex, place: &SuggestedPlace| {
            create_placed(
                &campaign,
                Some(index),
                Some(place),
                "Nerava",
                &WorldType::NPC,
                "",
            )
        };
        draft.as_mapping_mut().unwrap().remove("location");
        let legacy: SuggestedPlace = serde_yaml_ng::from_value(draft).unwrap();
        assert!(save(&index, &legacy).is_err());
        for changed in [
            original.replace("splat_type: location", "splat_type: organization"),
            original.replace(&gate.to_string(), &Uuid::new_v4().to_string()),
            fields::patch(&original, "in", picked.link.clone()).unwrap(),
        ] {
            fs::write(&path, &changed).unwrap();
            assert!(save(&index, &parked).is_err(), "before the index refresh");
            let refreshed = load();
            assert_eq!(parked.id(&refreshed), None);
            assert!(
                save(&refreshed, &parked).is_err(),
                "after the index refresh"
            );
            assert!(!dir.path().join("NPCs/Nerava.md").exists());
            assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        }
        fs::write(&path, format!("{original}\nA guard arrives.\n")).unwrap();
        let made = save(&index, &parked).unwrap();
        let refreshed = load();
        assert_eq!(
            refreshed.place_of(made.id),
            Some(refreshed.position(gate).unwrap())
        );
        let inherited = SuggestedPlace::of(&refreshed, made.id).unwrap();
        assert_eq!(inherited.id(&refreshed), Some(gate));
    }

    #[test]
    fn plain_note_creation_uses_a_stable_path_identity_and_never_replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let id = create_entry(&campaign, "Watch notes", &WorldType::NONE).unwrap();
        assert_eq!(id, note_id("Notes/Watch notes.md"));
        let path = dir.path().join("Notes/Watch notes.md");
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Watch notes\n");
        assert!(create_entry(&campaign, "Watch notes", &WorldType::NONE).is_err());
        assert!(
            create_at(
                &campaign,
                "Notes/Watch notes.md".into(),
                None,
                "Watch notes",
                &WorldType::NONE,
                ""
            )
            .is_err_and(|words| words.contains("Watch notes.md already exists.")),
            "A late arrival says the note already exists"
        );
        assert_eq!(
            scan(dir.path(), &dir.path().join("Sessions")).notes.len(),
            1
        );
        // A repair uses the path that was written, even from a note in a different
        // folder. Only the file's stem is the new heading.
        let from = crate::lookup::NoteFile::new(id, "Notes/Watch notes.md");
        let name = repair_name("../Places/Old Ford.md", Some(&from));
        assert_eq!(name, "Places/Old Ford");
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let destination = new_entry_path(Some(&index), &name, &WorldType::NONE);
        assert_eq!(destination, "Places/Old Ford.md");
        assert_eq!(entry_path_problem(&index, &destination), None);
        let create =
            |name| create_placed(&campaign, Some(&index), None, name, &WorldType::NONE, "");
        for bad in [
            ".hidden",
            "???",
            "/x",
            "../../oops",
            "Places/.secret/Ford",
            "Places/",
            "Sessions/Templates/Ford",
            "Sessions/Recordings/Ford",
            "Sessions/Timeline",
            "./Trackers",
        ] {
            let path = new_entry_path(Some(&index), bad, &WorldType::NONE);
            assert!(entry_path_problem(&index, &path).is_some(), "{bad}");
            assert!(create(bad).is_err(), "{bad}");
        }
        let ford = create(&name).unwrap();
        assert_eq!(ford.name, "Old Ford");
        assert!(create(&name).is_err(), "a file arrived after preview");
        assert_eq!(
            fs::read_to_string(dir.path().join(&destination)).unwrap(),
            "# Old Ford\n"
        );
        let reloaded = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(entry_path_problem(&reloaded, &destination).is_some());
        let page = reloaded.position(ford.id).unwrap();
        assert!(
            matches!(reloaded.resolve_link("Places/Old Ford", Some(&from)), Go::Item(at, None) if at == page)
        );
        assert!(
            matches!(reloaded.resolve_link("../Places/Old Ford#^ford|crossing", Some(&from)),
            Go::Item(at, Some(anchor)) if at == page && anchor == "^ford")
        );
        // Relative reservation follows the campaign setting, even when the folder
        // moves after preview. A normal sibling of a session remains usable.
        let storage = tempfile::tempdir().unwrap();
        let moved_folder = sample_campaign(storage.path());
        let set_folder = |folder: &str| {
            fs::write(storage.path().join("Campaign.md"), splat::content::formats::fixture(
                "Campaign.md",
                &format!("splat_id: {}\nsplat_kind: campaign\nsplat_name: Sample\nsplat_namespace: sample\nsplat_session_storage:\n  directory: '{folder}'\n", moved_folder.id), "",
            ).unwrap()).unwrap();
            ContentIndex::load(&[], Some(&moved_folder)).unwrap()
        };
        fs::create_dir_all(storage.path().join("Play")).unwrap();
        let play = set_folder("Play");
        assert!(entry_path_problem(&play, "Play/Timeline.md").is_some());
        assert!(entry_path_problem(&play, "Timeline.md").is_none());
        let root = set_folder(".");
        for reserved in ["Timeline.md", "Templates/Ford.md", "Recordings/Ford.md"] {
            assert!(entry_path_problem(&root, reserved).is_some());
            assert!(
                create_placed(
                    &moved_folder,
                    Some(&play),
                    None,
                    &format!("./{reserved}"),
                    &WorldType::NONE,
                    ""
                )
                .is_err()
            );
            assert!(!storage.path().join(reserved).exists());
        }
        assert!(entry_path_problem(&root, "Old Ford.md").is_none());
        let created = create_made(&campaign, "Gate", &WorldType::NONE, "").unwrap();
        let other = tempfile::tempdir().unwrap();
        let moved = sample_campaign(other.path());
        let copy = moved.path.join(&created.relative);
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(&copy, created.text()).unwrap();
        let file = Created {
            id: created.id,
            path: created.relative,
            act: created.act,
        };
        assert!(
            file.remove(texts::WorldNotes::default().texts(), &moved)
                .is_err(),
            "A copied folder cannot remove the original note"
        );
        // A campaign template replaces the suggested sections and keeps its own properties.
        let templates = dir.path().join("Sessions/Templates");
        fs::create_dir_all(&templates).unwrap();
        fs::write(
            templates.join("npc.md"),
            "---\ntags: [npc]\n---\nMet {{date:D MMMM YYYY}} ({{title}}). {{mood}}\n\n## Wants\n",
        )
        .unwrap();
        let templates_loaded = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            template_hint(&templates_loaded, &WorldType::NPC).as_deref(),
            Some("Template · npc.md")
        );
        let rook = create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
        let text = fs::read_to_string(dir.path().join("NPCs/Rook.md")).unwrap();
        let date = crate::note_template::Date::parse(&crate::hermetic::today()).unwrap();
        let met = format!(
            "Met {} {} {} (Rook). {{{{mood}}}}",
            date.day,
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December"
            ][date.month as usize - 1],
            date.year
        );
        assert!(
            text.starts_with("---\ntags: [npc]\nsplat_schema: 2\n")
                && text.ends_with(&format!("---\n# Rook\n\n{met}\n\n## Wants\n")),
            "{text}"
        );
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(rook).unwrap()];
        assert_eq!(
            (item.entry.kind.as_str(), world_type(&item.entry)),
            ("world", WorldType::NPC)
        );
        assert!(!is_unwritten(&item.entry));
        for (kind, name, sections) in [
            (
                WorldType::LOCATION,
                "Gate",
                &[
                    "Description",
                    "First impressions",
                    "Points of interest",
                    "Services",
                    "Dangers",
                    "Secrets",
                    "History",
                    "Log",
                ][..],
            ),
            (
                WorldType::ORGANIZATION,
                "Watch",
                &[
                    "Purpose",
                    "Beliefs",
                    "Goals",
                    "Structure and ranks",
                    "Resources",
                    "Methods",
                    "Secrets",
                    "History",
                    "Log",
                ],
            ),
            (
                WorldType::EVENT,
                "Siege",
                &[
                    "What happened",
                    "Causes",
                    "Consequences",
                    "Different accounts",
                    "Secrets",
                    "Log",
                ],
            ),
            (
                WorldType::STORYLINE,
                "A lead",
                &[
                    "Party plan",
                    "Waiting for",
                    "Background",
                    "Objectives",
                    "Clues",
                    "Complications",
                    "Possible outcomes",
                    "Reminders",
                    "Log",
                ],
            ),
            (WorldType::from_words("relic"), "Key", &[]),
        ] {
            let made = create_made(&campaign, name, &kind, "").unwrap();
            let parsed = Entry::parse(&made.relative, made.text()).unwrap();
            let headings = sections
                .iter()
                .map(|heading| format!("\n## {heading}\n"))
                .collect::<String>();
            assert!(
                made.text()
                    .ends_with(&format!("---\n\n# {name}\n{headings}"))
            );
            assert_eq!(world_type(&parsed), kind);
            assert!(is_unwritten(&parsed), "{name}");
            assert!(parsed.flags.is_empty());
            assert_eq!(when(&parsed), None);
            for key in ["when", "until"] {
                assert_eq!(
                    world_field(&parsed, key),
                    (kind == WorldType::EVENT).then_some(&Value::Null)
                );
            }
        }
        // A template named for a custom type starts with the session heading.
        let faction = WorldType::from_words("Faction");
        let template = templates.join("Faction.md");
        fs::write(&template, "# Session {{number}}: {{title}}\n\n").unwrap();
        let ward = create_made(&campaign, "Ward", &faction, "").unwrap();
        assert_eq!(sessions::split_note(ward.text()).unwrap().1, "# Ward\n\n");

        // Keep properties, prose and later examples of the same heading.
        fs::write(
            &template,
            "---\ntags: [guild] # Keep\n---\n\n# Session {{number}}: {{title}}\n\nFounded in {{number}}. {{motto}}\n\n# Session {{number}}: {{title}}\n",
        )
        .unwrap();
        let guild = create_made(&campaign, "Guild", &faction, "").unwrap();
        let (front, body) = sessions::split_note(guild.text()).unwrap();
        assert!(front.contains("tags: [guild] # Keep\n"));
        assert_eq!(
            body,
            "\n# Guild\n\nFounded in {{number}}. {{motto}}\n\n# Session {{number}}: Guild\n"
        );

        fs::write(
            templates.join("Event.md"),
            "---\nsplat_when: 50 years ago # Preset\n---\n## Aftermath\n",
        )
        .unwrap();
        let made = create_made(&campaign, "Truce", &WorldType::EVENT, "").unwrap();
        assert!(made.text().contains("splat_when: 50 years ago # Preset"));
        let parsed = Entry::parse(&made.relative, made.text()).unwrap();
        assert_eq!(when(&parsed), Some("50 years ago"));
        assert_eq!(world_field(&parsed, "until"), Some(&Value::Null));

        let plain = &index.items[index.position(id).unwrap()];
        let texts = texts::Texts::new();
        let place = texts::Place::World;
        assert!(
            texts
                .view(&campaign, plain, place)
                .unwrap()
                .words
                .is_empty()
        );
        texts.edited(campaign.id, id, place, "Watch **the gate**.");
        let (typed, assigned) = make_entry(&texts, &campaign, plain, &WorldType::LOCATION).unwrap();
        let converted = fs::read_to_string(&path).unwrap();
        assert!(converted.ends_with("# Watch notes\nWatch **the gate**."));
        assert_eq!(splat::content::file_id(&converted).whole(), Some(typed));
        assert!(!texts.any_unsaved());
        assert!(make_entry(&texts, &campaign, plain, &WorldType::NPC).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), converted);
        let typed_index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &typed_index.items[typed_index.position(typed).unwrap()];
        texts.view(&campaign, item, place).unwrap();
        let source = texts.answer_source(campaign.id, typed);
        assert!(
            assigned
                .undo(&texts, &campaign)
                .unwrap_err()
                .contains("Questions")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), converted);
        drop(source);
        let _unrelated = texts.answer_source(campaign.id, Uuid::new_v4());
        assigned.undo(&texts, &campaign).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Watch notes\nWatch **the gate**."
        );

        let old = "Long ago.md";
        fs::write(
            dir.path().join(old),
            "---\n'splat_when': 42 years ago\n---\nAt the ford.\n",
        )
        .unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let plain = &index.items[index.position(note_id(old)).unwrap()];
        let original = fs::read(dir.path().join(old)).unwrap();
        assert!(make_entry(&texts, &campaign, plain, &WorldType::from_words("?!")).is_err());
        assert_eq!(fs::read(dir.path().join(old)).unwrap(), original);
        make_entry(&texts, &campaign, plain, &WorldType::EVENT).unwrap();
        let converted = fs::read_to_string(dir.path().join(old)).unwrap();
        let parsed = Entry::parse(old, &converted).unwrap();
        assert_eq!(when(&parsed), Some("42 years ago"));
        assert_eq!(world_field(&parsed, "until"), Some(&Value::Null));

        let with_extra = converted.replace(
            "splat_type: event",
            "splat_type: event\ncustom: coast # Keep",
        );
        fs::write(dir.path().join(old), &with_extra).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(parsed.id).unwrap()];
        let (same, changed) = make_entry(&texts, &campaign, item, &WorldType::NPC).unwrap();
        assert_eq!(same, parsed.id);
        assert_eq!(
            changed.after(),
            with_extra.replace("splat_type: event", "splat_type: npc")
        );
        assert!(
            make_entry(&texts, &campaign, item, &WorldType::LOCATION).is_err(),
            "the preview of an event cannot replace a newer type"
        );
        changed.undo(&texts, &campaign).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(old)).unwrap(),
            with_extra
        );

        for (kind, name, preset, original) in [
            (WorldType::NPC, "Mara", "missing", "dead"),
            (WorldType::STORYLINE, "The search", "resolved", "active"),
        ] {
            fs::write(
                templates.join(format!("{}.md", kind.as_str())),
                format!("---\nsplat_status: {preset} # Keep\n---\nAt the ford.\n"),
            )
            .unwrap();
            let made = create_made(&campaign, name, &kind, "").unwrap();
            assert!(
                made.text()
                    .contains(&format!("splat_status: {preset} # Keep\n"))
            );

            let old = format!("Old {name}.md");
            // An unquoted splat_ key would mark the file as a Splat entry during the scan.
            let line = format!("'splat_status': {original} # Keep\n");
            fs::write(
                dir.path().join(&old),
                format!("---\n{line}---\nAt the ford.\n"),
            )
            .unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let plain = &index.items[index.position(note_id(&old)).unwrap()];
            make_entry(&texts, &campaign, plain, &kind).unwrap();
            let converted = fs::read_to_string(dir.path().join(&old)).unwrap();
            assert!(converted.contains(&line));
        }
    }

    #[test]
    fn undo_restores_exact_bytes_and_refuses_a_later_disk_edit() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        create_entry(&campaign, "Rook", &WorldType::NPC).unwrap();
        let path = "NPCs/Rook.md";
        let before = fs::read_to_string(dir.path().join(path)).unwrap();
        // The change's Undo is made from what the writer did (`WriteUndo::of`), never by hand.
        let change = crate::world::texts::Texts::new()
            .write(
                &campaign,
                path,
                Entry::parse(path, &before).unwrap().id,
                |now| fields::patch(now, "in", "[[Ashfall Keep]]".into()),
            )
            .unwrap()
            .change(
                campaign.id,
                path,
                "Place changed.".into(),
                ChangeKind::Place,
            )
            .unwrap();
        let after = change.after().to_owned();
        // Lead ruling, round 24 review: a change belongs to its campaign. Another campaign with a
        // note at the same path, holding the same bytes, does not have it undone and keeps its
        // bytes (where it shows is its owner's: `NoteOwner`). Its Undo acts only after `owned`.
        let other_dir = tempfile::tempdir().unwrap();
        let other = sample_campaign(other_dir.path());
        fs::create_dir_all(other_dir.path().join("NPCs")).unwrap();
        fs::write(other_dir.path().join(path), &after).unwrap();
        assert_eq!(
            change
                .undo(&crate::world::texts::Texts::new(), &other)
                .err()
                .as_deref(),
            Some(<Change as OfCampaign>::REFUSED),
            "owner-undo-refused"
        );
        assert_eq!(
            fs::read_to_string(other_dir.path().join(path)).unwrap(),
            after,
            "owner-other-bytes"
        );
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read_to_string(dir.path().join(path)).unwrap(), before);
        let external = format!("{after}\nWords from Obsidian.\n");
        fs::write(dir.path().join(path), &external).unwrap();
        assert!(
            change
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .unwrap_err()
                .contains("changed on disk")
        );
        assert_eq!(fs::read_to_string(dir.path().join(path)).unwrap(), external);

        // Lead re-check of b09391df3, Y2: with the note's text open, the Undo still looks at the
        // file and puts back exactly the bytes the writer replaced; unsaved words refuse it.
        let notes = ["Reed Bay", "Amber Hull", "Coral Gate", "Salt Row"]
            .map(|name| create_entry(&campaign, name, &WorldType::NPC).unwrap());
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = |id: Uuid| &index.items[index.position(id).unwrap()];
        let file = |id: Uuid| campaign.path.join(&item(id).entry.path);
        let mut reader = Reader::default();
        let texts = reader.texts().clone();
        let world = texts::Place::World;
        // Typing that makes the words the change left again is not the file the change left.
        let reed = notes[0];
        texts.view(&campaign, item(reed), world).unwrap();
        assert!(
            reader
                .add_log_line(&campaign, item(reed), "The ferry docks.")
                .is_some()
        );
        let change = reader.last_change().unwrap();
        let left = texts.words(campaign.id, reed).unwrap();
        let outside = format!(
            "{}A note from the east.
",
            change.after()
        );
        fs::write(file(reed), &outside).unwrap();
        texts.poll(std::time::Instant::now());
        texts.edited(campaign.id, reed, world, &left);
        assert!(
            change.undo(&texts, &campaign).is_err(),
            "undo-reads-the-file: the Undo refuses"
        );
        assert_eq!(
            fs::read_to_string(file(reed)).unwrap(),
            outside,
            "undo-reads-the-file"
        );
        // Words typed after the change and not saved refuse its Undo, and stay.
        let salt = notes[3];
        texts.view(&campaign, item(salt), world).unwrap();
        assert!(
            reader
                .add_log_line(&campaign, item(salt), "The tide turns.")
                .is_some()
        );
        let change = reader.last_change().unwrap();
        let typed = texts.words(campaign.id, salt).unwrap() + "A gull cries.\n";
        texts.edited(campaign.id, salt, world, &typed);
        assert!(
            change
                .undo(&texts, &campaign)
                .unwrap_err()
                .contains("not saved"),
            "undo-refuses-unsaved-words"
        );
        assert_eq!(fs::read_to_string(file(salt)).unwrap(), change.after());
        assert_eq!(texts.words(campaign.id, salt).unwrap(), typed);
        // A value change over unsaved words of a CRLF file: the words are saved first (a note
        // Splat saves has `\n` endings), then the change is written over what that save wrote,
        // with no conflict. Its Undo puts back exactly the saved bytes, the typed words in them.
        let amber = notes[1];
        let prior =
            (fs::read_to_string(file(amber)).unwrap() + "A brass bell.\n").replace('\n', "\r\n");
        fs::write(file(amber), &prior).unwrap();
        texts.view(&campaign, item(amber), world).unwrap();
        // Append to the existing note, including its starter headings.
        let typed = format!(
            "{}A brass bell.\nA blue sail.\n",
            sections::NPC.trim_start()
        );
        texts.edited(campaign.id, amber, world, &typed);
        assert!(
            reader
                .change(&campaign, item(amber), &index, "status", "waiting".into())
                .is_some()
        );
        let change = reader.last_change().unwrap();
        assert_eq!(
            fs::read_to_string(file(amber)).unwrap(),
            change.after(),
            "crlf-change-is-written"
        );
        change.undo(&texts, &campaign).expect("crlf-change-undo");
        assert_eq!(
            fs::read_to_string(file(amber)).unwrap(),
            prior.replace("\r\n", "\n") + "A blue sail.\n",
            "crlf-change-undo-keeps-the-saved-words"
        );
        assert_eq!(
            texts.words(campaign.id, amber).unwrap(),
            typed,
            "typed-words-stay"
        );
        // With no unsaved words, a value change keeps a CRLF file's other bytes, and its Undo
        // puts back exactly the CRLF bytes.
        fs::write(file(amber), &prior).unwrap();
        assert!(
            reader
                .change(&campaign, item(amber), &index, "status", "lost".into())
                .is_some()
        );
        let change = reader.last_change().unwrap();
        change.undo(&texts, &campaign).expect("crlf-value-undo");
        assert_eq!(
            fs::read_to_string(file(amber)).unwrap(),
            prior,
            "crlf-change-exact-bytes"
        );
        // Overwrite over a CRLF file: its Undo puts back the bytes the conflict view showed.
        let coral = notes[2];
        texts.view(&campaign, item(coral), world).unwrap();
        texts.edited(campaign.id, coral, world, "My coral chart.");
        let prior = (fs::read_to_string(file(coral)).unwrap() + "Their coral chart.\n")
            .replace('\n', "\r\n");
        fs::write(file(coral), &prior).unwrap();
        texts.save_now(campaign.id, coral);
        let change = texts.overwrite(&campaign, coral).unwrap();
        change.undo(&texts, &campaign).expect("overwrite-undo");
        assert_eq!(
            fs::read_to_string(file(coral)).unwrap(),
            prior,
            "overwrite-exact-bytes"
        );
    }

    #[test]
    fn a_rename_follows_only_this_notes_cards_and_reports_a_changed_board() {
        use crate::canvas::Board;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = sample_campaign(root);
        let made = create_made(&campaign, "Gate", &WorldType::NPC, "").unwrap();
        let to = "NPCs/Door.md";
        let other = Uuid::new_v4();
        let mut a = Board::create(root, "First").unwrap();
        a.add(&made.relative, Some(made.id), 1, 2, 240, 180)
            .unwrap();
        a.add(&made.relative, Some(other), 3, 4, 240, 180).unwrap();
        let mut b = Board::create(root, "Second").unwrap();
        b.add(&made.relative, None, 5, 6, 240, 180).unwrap();
        let first = root.join("Canvases/First.canvas");
        let second = root.join("Canvases/Second.canvas");
        let before = fs::read(&first).unwrap();
        let texts = texts::Texts::new();
        let rename = FileRename::apply(
            &texts,
            &campaign,
            (&made.relative, to),
            made.text(),
            Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
        )
        .unwrap();
        note(root, &made.relative, "A different note.");
        a.refresh().unwrap();
        b.refresh().unwrap();
        assert_eq!(
            (&a.cards()[0].file, &a.cards()[1].file, &b.cards()[0].file),
            (&to.to_string(), &made.relative, &to.to_string())
        );
        fs::remove_file(root.join(&made.relative)).unwrap();
        let changed = "[]";
        fs::write(&second, changed).unwrap();
        let kept = rename.undo(&texts, &campaign).unwrap().unwrap();
        assert!(
            kept.contains("Second.canvas")
                && fs::read(first).unwrap() == before
                && fs::read_to_string(second).unwrap() == changed,
            "{kept}"
        );
    }

    #[test]
    fn a_file_rename_follows_escaped_destinations_and_timeline_checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = sample_campaign(root);
        crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
        let from = "Notes/Gate(East).md";
        let to = "Notes/East Gate.md";
        let map =
            "[map](Notes/Gate%28East%29.md#Wall) [key](Notes%2FG%61te%28East%29%2Emd%23Lock)\n";
        let source = "Routes/Ferry.md";
        let ferry = "See [[../Notes/Gate(East)#^ford|crossing]] and ![[../Notes/Gate(East).md#Wall]]. Leave [[./Gate(East)#Door]].\n";
        let nearby = "[[./Gate(East).md#Lock|key]]";
        let book = "Sessions/Timeline.md";
        let before = "---\ntimeline_version: 2\n---\n- Travel: **Road** ^road\n  - Session: [[Gate(East)]]\n  - Check at 24h: \"16 · [[Gate(East)#Wall|the door]]\"\n";
        note(root, from, "# East Gate\n");
        note(root, "Map.md", map);
        note(root, source, ferry);
        note(root, "Notes/Key.md", nearby);
        note(root, book, before);
        let texts = texts::Texts::new();
        let rename = FileRename::apply(
            &texts,
            &campaign,
            (from, to),
            "# East Gate\n",
            Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
        )
        .unwrap();
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(
            (read("Map.md"), read(book)),
            (
                "[map](Notes/East%20Gate.md#Wall) [key](Notes%2FEast%20Gate%2Emd%23Lock)\n"
                    .to_owned(),
                before.replace("[[Gate(East)#", "[[East Gate#"),
            ),
            "the decoded destinations and the check follow the file, the session stays"
        );
        assert_eq!(
            read(source),
            ferry.replace("../Notes/Gate(East)", "../Notes/East Gate")
        );
        assert_eq!(read("Notes/Key.md"), "[[./East Gate.md#Lock|key]]");
        rename.undo(&texts, &campaign).unwrap();
        assert_eq!(read(source), ferry);
        assert_eq!(read("Notes/Key.md"), nearby);
        assert_eq!((read("Map.md"), read(book)), (map.into(), before.into()));
    }

    /// `Rename the file` decides on the files as they are when it is pressed, not on the last
    /// load of the index: a link typed in another note and not saved yet changes, and a bare
    /// link that a note synced in since the load also answers to (an alias) stays as it is.
    #[test]
    fn a_file_rename_reads_the_files_again_before_it_decides() {
        use texts::Place;
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let arena = create_entry(&campaign, "The Arena", &WorldType::LOCATION).unwrap();
        #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
        fs::write(dir.path().join("Gate.md"), "Hob guards [[Hob]].\n").unwrap();
        let mut reader = Reader::default();
        let texts = reader.texts().clone();
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let item = &index.items[index.position(hob).unwrap()];
        let (hob_path, _) = path_and_stem(&item.entry.path);
        let folder = hob_path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let to = format!("{folder}/Rook.md");
        // The DM types a link in the Arena's text; the timer has not saved it.
        let arena_item = &index.items[index.position(arena).unwrap()];
        let view = texts.view(&campaign, arena_item, Place::World).unwrap();
        texts.edited(
            campaign.id,
            arena,
            Place::World,
            &format!("{}Fights at [[{hob_path}|the pit]].\n", view.words),
        );
        // A sync adds a note that also answers to Hob, after the load.
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        fs::write(
            dir.path().join("Other.md"),
            "---\naliases: [Hob]\n---\n# Other\n",
        )
        .unwrap();
        reader.rename_file(
            &campaign,
            item,
            Arc::clone(&index),
            &to,
            crate::state_context::Waker::default(),
        );
        assert!(reader.renaming_file(&campaign, item) && reader.wait_for_rename());
        assert!(
            reader.follow_rename(Some(&campaign), false) == Some(model::RenameEnd::Written)
                && !reader.renaming_file(&campaign, item)
        );
        let arena_text = fs::read_to_string(dir.path().join(&arena_item.entry.path)).unwrap();
        assert!(
            arena_text.contains(&format!("Fights at [[{folder}/Rook|the pit]].")),
            "the typed link was saved and changed: {arena_text}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Gate.md")).unwrap(),
            "Hob guards [[Hob]].\n",
            "a bare link that means two notes now stays"
        );
        // Review of PR 1192, P1 (a): a sync that puts other bytes of the same length over a note,
        // with the same modified time, changes its stamp (the file's node on Unix).
        let gate = dir.path().join("Gate.md");
        let before = Stamp::of(&gate).unwrap();
        let synced = dir.path().join("Gate.sync");
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        fs::write(&synced, "Hob guards [[Hix]].\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&synced)
            .unwrap()
            .set_modified(fs::metadata(&gate).unwrap().modified().unwrap())
            .unwrap();
        fs::rename(&synced, &gate).unwrap();
        assert_eq!(fs::metadata(&gate).unwrap().len(), 20);
        assert_ne!(
            Stamp::of(&gate),
            Some(before),
            "stamp-sees-same-length-sync"
        );
        // Review finding 3: a sync puts another note (another id) at the new path. The next load
        // reads the file again, and the rename's result ends: no other note inherits it.
        let moved = dir.path().join(&to);
        let left = fs::read_to_string(&moved).unwrap();
        let file_rename = |reader: &Reader| {
            reader
                .held
                .results
                .newest_first()
                .iter()
                .any(|shown| matches!(shown.value(), ReaderResult::FileRename(..)))
        };
        reader.check_disk(
            &ContentIndex::load(&[], Some(&campaign)).unwrap(),
            Some(&campaign),
        );
        assert!(file_rename(&reader), "finding-3-rename-stands");
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        fs::write(
            &moved,
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\n---\n",
                Uuid::new_v4()
            ),
        )
        .unwrap();
        reader.check_disk(
            &ContentIndex::load(&[], Some(&campaign)).unwrap(),
            Some(&campaign),
        );
        assert!(!file_rename(&reader), "finding-3-replaced-note-ends-it");
        #[allow(clippy::disallowed_methods, reason = "the note comes back")]
        fs::write(&moved, &left).unwrap();
        // `Rename the note to Rook` (the file's name now) changes no link by the old name, and
        // its result says so, as Gate names Hob.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        assert!(
            reader
                .rename_note(&campaign, item, &index, "Rook")
                .is_some()
        );
        match reader.newest_result() {
            Some(ReaderResult::Name(_, change)) => assert_eq!(
                change.word, "Name changed to Rook. Links that use the old name were not changed.",
                "name-rename-words"
            ),
            _ => panic!("no Name result"),
        }
    }

    /// #1150: `Rename the file` costs the frame the same at any size of campaign, and decides
    /// its links on the files as they are after the press. On this (the frame's) thread, the
    /// press and the frame that writes make no item, check no page and look at no note: the
    /// files check, its follow and the plan run on their own thread. The plan looks only at the
    /// notes whose words name the file (the link words): as many at 20 notes as at 200. A link
    /// that an outside edit added before the press is renamed. A linking note, or the note
    /// itself, that changes during the check refuses the rename with its reason, and nothing
    /// moves; so does a note that changes after the check, before the writes.
    #[test]
    fn a_file_rename_costs_the_frame_the_same_at_any_size() {
        use std::cell::Cell;
        let made = |crates: usize| {
            let dir = tempfile::tempdir().unwrap();
            let campaign = sample_campaign(dir.path());
            let note = |name: &str, body: &str| {
                format!(
                    "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\n---\n{body}",
                    Uuid::new_v4()
                )
            };
            #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
            let write = |path: &str, text: &str| fs::write(dir.path().join(path), text).unwrap();
            write("Broken.md", &note("Rook", "A rook.\n"));
            for at in 0..3 {
                write(
                    &format!("Link {at}.md"),
                    &note(&format!("Link {at}"), "See [[Broken]].\n"),
                );
            }
            // Every tenth crate names the file in prose, with no link: a candidate that the
            // plan looks at and leaves.
            for at in 0..crates {
                let body = if at % 10 == 5 {
                    "A broken crate.\n"
                } else {
                    "A crate.\n"
                };
                write(
                    &format!("Crate {at}.md"),
                    &note(&format!("Crate {at}"), body),
                );
            }
            let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
            (dir, campaign, index)
        };
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        let append = |file: &Path, words: &str| {
            let text = fs::read_to_string(file).unwrap();
            fs::write(file, format!("{text}{words}")).unwrap();
        };
        let counts = || {
            (
                crate::lookup::ITEMS_MADE.with(Cell::get),
                checks::PAGES_CHECKED.with(Cell::get),
                LINKING_READ.with(Cell::get),
                crate::link_rename::PARSED.with(Cell::get),
                crate::note_draft::WRITES.with(Cell::get),
            )
        };
        let costs = |crates: usize| {
            let (dir, campaign, index) = made(crates);
            // The app builds the rename index on load. Measure the same path here.
            assert_eq!(index.linking_candidates("broken").len(), 3 + crates / 10);
            // An outside edit after the load, before the press, adds a link.
            append(&dir.path().join("Crate 0.md"), "Kept at [[Broken]].\n");
            // The plan, here: only the notes that name the file are looked at.
            let before = LINKING_READ.with(Cell::get);
            let checked = index.checked().unwrap();
            let tokenised = crate::matching::DOCUMENTS_TOKENISED.get();
            FileRename::plan(&campaign, ("Broken.md", "Rook.md"), &checked).unwrap();
            assert_eq!(
                crate::matching::DOCUMENTS_TOKENISED.get(),
                tokenised,
                "the plan reuses the updated rename index"
            );
            let looked = LINKING_READ.with(Cell::get) - before;
            // The press and the frame that writes.
            let mut reader = Reader::default();
            let item = &index.items[index.at_path("Broken.md").unwrap()];
            let start = counts();
            reader.rename_file(
                &campaign,
                item,
                Arc::clone(&index),
                "Rook.md",
                crate::state_context::Waker::default(),
            );
            assert!(reader.renaming_file(&campaign, item) && reader.wait_for_rename());
            assert_eq!(
                reader.follow_rename(Some(&campaign), false),
                Some(model::RenameEnd::Written),
                "{:?}",
                reader.rename_refused(&campaign, item)
            );
            let end = counts();
            let frame = (
                end.0 - start.0,
                end.1 - start.1,
                end.2 - start.2,
                end.3 - start.3,
                end.4 - start.4,
            );
            let read = |path: &str| fs::read_to_string(dir.path().join(path)).unwrap();
            assert!(
                read("Crate 0.md").ends_with("Kept at [[Rook]].\n"),
                "the link an outside edit added was renamed: {}",
                read("Crate 0.md")
            );
            assert!(read("Link 2.md").ends_with("See [[Rook]].\n"));
            assert!(!dir.path().join("Broken.md").exists());
            assert_eq!(read("Crate 5.md").lines().last(), Some("A broken crate."));
            (looked, frame)
        };
        // At 20 notes: the 4 linking notes and 2 prose mentions are looked at. On the frame, no
        // item, no page check, no note looked at and nothing parsed; 4 files written.
        let small = costs(20);
        assert_eq!(
            small,
            (6, (0, 0, 0, 0, 4)),
            "the plan and the frame at 20 notes"
        );
        let large = costs(200);
        assert_eq!(
            large.0,
            4 + 20,
            "the plan looks at the candidates only at 200 notes"
        );
        assert_eq!(large.1, small.1, "the frame at 200 notes");
        // Keep the footer to one file even if a folder full of links is read only.
        // The list is prepared only if the DM asks to copy this result.
        let (_dir, campaign, index) = made(1);
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        let owner = NoteOwner::of(item, &campaign).unwrap();
        let mut reader = Reader::default();
        let rename = FileRename {
            moved: splat_campaign::changes::Receipt::watch(&campaign.path.join("Broken.md")),
            campaign: campaign.id,
            from: "Before.md".into(),
            to: "Broken.md".into(),
            text: String::new(),
            retitled: None,
            links: crate::link_rename::LinkEdits::write(
                Vec::new(),
                (0..200)
                    .map(|n| crate::link_rename::Kept {
                        path: format!("Busy {n}.md"),
                        reason: "Read only.".into(),
                    })
                    .collect(),
                crate::link_rename::Renames {
                    link: &|_, _| None,
                    markdown: None,
                },
                || Ok(()),
            )
            .unwrap(),
        };
        let words = rename.message();
        assert!(
            words.contains("Busy 0.md")
                && words.ends_with("199 more.")
                && !words.contains("Busy 1.md")
        );
        reader.keep(Some(owner.clone()), |owner| {
            ReaderResult::FileRename(owner, rename)
        });
        let ticket = reader
            .held
            .results
            .get(&Slot::Note(owner.clone()))
            .unwrap()
            .ticket_for_caller_test();
        let (_, effect) = reader.footer_press(
            design::outcome::Press {
                id: FooterAct::CopyKeptLinks,
                ticket: Some(ticket),
            },
            Some(owner.id),
            &campaign,
            None,
        );
        assert!(
            matches!(effect, Some(model::Effect::Copy(all)) if all.matches("Read only.").count() == 200)
        );
        // A linking note, then the note itself, changes during the check: the rename refuses.
        let (dir, campaign, index) = made(2);
        for (changed, path) in [("Link 1.md", "Link 1.md"), ("Broken.md", "Broken.md")] {
            let checked = index.checked().unwrap();
            append(&dir.path().join(changed), "An edit during the check.\n");
            let refused = FileRename::plan(&campaign, ("Broken.md", "Rook.md"), &checked);
            assert_eq!(
                refused.err().as_deref(),
                Some(
                    format!("{path} changed while the files were checked. Nothing was renamed.")
                        .as_str()
                ),
                "refused-during-check"
            );
            assert!(dir.path().join("Broken.md").exists() && !dir.path().join("Rook.md").exists());
        }
        // The note changes after the check, before the writes: the frame refuses, the row says
        // why, and the next press ends the refusal.
        let index = index.checked().unwrap();
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        let mut reader = Reader::default();
        reader.rename_file(
            &campaign,
            item,
            Arc::clone(&index),
            "Rook.md",
            crate::state_context::Waker::default(),
        );
        assert!(reader.wait_for_rename());
        append(
            &dir.path().join("Broken.md"),
            "An edit before the writes.\n",
        );
        assert_eq!(
            reader.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Refused)
        );
        assert!(
            reader.rename_refused(&campaign, item).is_some()
                && dir.path().join("Broken.md").exists()
                && !dir.path().join("Rook.md").exists(),
            "refused-before-writes: {:?}",
            reader.rename_refused(&campaign, item)
        );
        reader.rename_file(
            &campaign,
            item,
            Arc::clone(&index),
            "Rook.md",
            crate::state_context::Waker::default(),
        );
        assert!(
            reader.rename_refused(&campaign, item).is_none()
                && reader.renaming_file(&campaign, item)
        );
        // That press saw the note before the outside edit: the check reads the edit, and the
        // frame refuses.
        assert!(reader.wait_for_rename());
        assert_eq!(
            reader.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Refused),
            "refused-at-press"
        );
        assert_eq!(
            reader.rename_refused(&campaign, item),
            Some("Broken.md changed on disk. Nothing was renamed.".to_owned()),
            "refused-at-press"
        );
        // Another campaign opened during the check: nothing is written there.
        let index = index.checked().unwrap();
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        reader.rename_file(
            &campaign,
            item,
            Arc::clone(&index),
            "Rook.md",
            crate::state_context::Waker::default(),
        );
        assert!(reader.wait_for_rename());
        let other = Campaign {
            id: Uuid::new_v4(),
            ..campaign.clone()
        };
        assert_eq!(
            reader.follow_rename(Some(&other), false),
            Some(model::RenameEnd::Refused),
            "refused-other-campaign"
        );
        assert_eq!(
            reader.rename_refused(&campaign, item),
            Some("Another campaign is open now. Nothing was renamed.".to_owned()),
            "refused-other-campaign"
        );
        assert!(dir.path().join("Broken.md").exists() && !dir.path().join("Rook.md").exists());

        // Review of PR 1192, P1: a link added while the check runs is not left dead. An outside
        // edit gives a second note a link during the check: the files are checked once more,
        // and that link is renamed.
        let link = |dir: &Path, path: &str| {
            append(&dir.join(path), "Also [[Broken]].\n");
        };
        let ends_renamed = |dir: &Path, path: &str| {
            fs::read_to_string(dir.join(path))
                .unwrap()
                .ends_with("[[Rook]].\n")
        };
        let (dir, campaign, index) = made(2);
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        let mut reader = Reader::default();
        let (made_plan, go) = reader.hold_next_rename_check();
        let press =
            |reader: &mut Reader, campaign: &Campaign, index: &Arc<ContentIndex>, item: &Item| {
                reader.rename_file(
                    campaign,
                    item,
                    Arc::clone(index),
                    "Rook.md",
                    crate::state_context::Waker::default(),
                );
            };
        press(&mut reader, &campaign, &index, item);
        made_plan.recv().unwrap();
        link(dir.path(), "Crate 1.md");
        drop(go);
        assert!(reader.wait_for_rename());
        assert_eq!(
            reader.follow_rename(Some(&campaign), false),
            None,
            "moved-retries"
        );
        assert!(reader.wait_for_rename());
        assert_eq!(
            reader.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Written),
            "{:?}",
            reader.rename_refused(&campaign, item)
        );
        assert!(
            ends_renamed(dir.path(), "Crate 1.md"),
            "moved-link-renamed: {}",
            fs::read_to_string(dir.path().join("Crate 1.md")).unwrap()
        );
        // An outside edit during both checks: the rename refuses, and nothing moves.
        let (dir, campaign, index) = made(2);
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        let mut reader = Reader::default();
        let (made_plan, go) = reader.hold_next_rename_check();
        press(&mut reader, &campaign, &index, item);
        made_plan.recv().unwrap();
        link(dir.path(), "Crate 1.md");
        drop(go);
        assert!(reader.wait_for_rename());
        let (made_plan, go) = reader.hold_next_rename_check();
        assert_eq!(reader.follow_rename(Some(&campaign), false), None);
        made_plan.recv().unwrap();
        link(dir.path(), "Crate 0.md");
        drop(go);
        assert!(reader.wait_for_rename());
        assert_eq!(
            reader.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Refused)
        );
        assert_eq!(
            reader.rename_refused(&campaign, item).as_deref(),
            Some(rename_file::MOVED),
            "moved-twice-refuses"
        );
        assert!(dir.path().join("Broken.md").exists() && !dir.path().join("Rook.md").exists());
        // A draft typed in a second note during the check: it is saved, the files are checked
        // once more, and its link is renamed. So too when the timer saves the draft after the
        // check's last look, before the writes (Splat's own write: `Texts::writes`).
        for saved in [false, true] {
            let (dir, campaign, index) = made(2);
            let item = &index.items[index.at_path("Broken.md").unwrap()];
            let other = &index.items[index.at_path("Crate 1.md").unwrap()];
            let mut reader = Reader::default();
            let texts = reader.texts().clone();
            texts.view(&campaign, other, texts::Place::World).unwrap();
            let (made_plan, go) = reader.hold_next_rename_check();
            press(&mut reader, &campaign, &index, item);
            made_plan.recv().unwrap();
            texts.edited(
                campaign.id,
                other.entry.id,
                texts::Place::World,
                "A crate.\nAlso [[Broken]].\n",
            );
            drop(go);
            assert!(reader.wait_for_rename());
            if saved {
                texts.save_pending();
            }
            assert_eq!(
                reader.follow_rename(Some(&campaign), false),
                None,
                "draft-retries, saved: {saved}"
            );
            assert!(reader.wait_for_rename());
            assert_eq!(
                reader.follow_rename(Some(&campaign), false),
                Some(model::RenameEnd::Written),
                "{:?}",
                reader.rename_refused(&campaign, item)
            );
            assert!(
                ends_renamed(dir.path(), "Crate 1.md"),
                "draft-link-renamed: {}",
                fs::read_to_string(dir.path().join("Crate 1.md")).unwrap()
            );
        }

        // Review of PR 1192, P2: one owner for the app's renames, shared by both readers. While
        // A's check runs, B's press does nothing and B's rename button says why; A's rename
        // outlives `clear`; and A's refusal stays with its note when B renames another note.
        let (dir, campaign, index) = made(2);
        let item = &index.items[index.at_path("Broken.md").unwrap()];
        let other = &index.items[index.at_path("Link 0.md").unwrap()];
        let notes = texts::WorldNotes::default();
        let mut a = notes.reader();
        let mut b = notes.reader();
        // A sync edits A's note after the index on screen read it, before the press.
        append(&dir.path().join("Broken.md"), "An edit before the press.\n");
        let (made_plan, go) = a.hold_next_rename_check();
        press(&mut a, &campaign, &index, item);
        made_plan.recv().unwrap();
        b.rename_file(
            &campaign,
            other,
            Arc::clone(&index),
            "Gate.md",
            crate::state_context::Waker::default(),
        );
        assert!(
            !b.renaming_file(&campaign, other) && b.renaming_file(&campaign, item),
            "one-at-a-time"
        );
        assert_eq!(
            b.body_facts(other, &index, Some(&campaign)).rename_blocked,
            Some(rename_file::BUSY),
            "busy-blocks-others"
        );
        a.clear();
        assert!(a.renaming_file(&campaign, item), "clear-keeps-rename");
        drop(go);
        assert!(a.wait_for_rename());
        // Only the reader that pressed takes the answer.
        assert_eq!(
            b.follow_rename(Some(&campaign), false),
            None,
            "only-the-presser"
        );
        assert_eq!(
            a.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Refused)
        );
        b.rename_file(
            &campaign,
            other,
            Arc::clone(&index),
            "Gate.md",
            crate::state_context::Waker::default(),
        );
        assert!(b.wait_for_rename());
        assert_eq!(
            b.follow_rename(Some(&campaign), false),
            Some(model::RenameEnd::Written)
        );
        assert_eq!(
            b.rename_refused(&campaign, item).as_deref(),
            Some("Broken.md changed on disk. Nothing was renamed."),
            "refusal-stays-with-its-note"
        );
    }

    /// The heart of the one-writer rule (`texts::Texts::write`): with words the DM typed in a
    /// note's text and not saved yet, every World write to that note (a value change in play
    /// with its Log line, `Add to Log`, the edit form's Save, `Rename the note`) saves the typed
    /// words first, then writes the change over what that save wrote: two writes in order by one
    /// owner, and no conflict. Its Undo puts back exactly the bytes the save wrote, so the typed
    /// words stay. Then the Undo of a change after more typing refuses and leaves the bytes.
    #[test]
    fn every_world_write_saves_unsaved_text_words_first() {
        use texts::{Place, TextState};
        let writes = || crate::note_draft::WRITES.get();
        for writer in ["status", "place", "log line", "form", "rename"] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = sample_campaign(dir.path());
            let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
            let arena = create_entry(&campaign, "The Arena", &WorldType::LOCATION).unwrap();
            let mut reader = Reader {
                played: Some("[[Session 1]]".into()),
                day: Some(2),
                ..Default::default()
            };
            let texts = reader.texts().clone();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(hob).unwrap()];
            let path = dir.path().join(&item.entry.path);
            let on_disk = fs::read_to_string(&path).unwrap();
            // The DM types in the note's text; the timer has not saved it.
            let view = texts.view(&campaign, item, Place::World).unwrap();
            let typed = format!("{}Keeps the north gate.\n", view.words);
            texts.edited(campaign.id, hob, Place::World, &typed);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                on_disk,
                "{writer}: not saved yet"
            );
            let before = writes();
            let change = match writer {
                "status" => {
                    assert!(
                        reader
                            .change(&campaign, item, &index, "status", "dead".into())
                            .is_some()
                    );
                    reader.last_change()
                }
                "place" => {
                    let place = serde_yaml_ng::to_value(EntryRef::id(arena)).unwrap();
                    assert!(
                        reader
                            .change(&campaign, item, &index, "in", place)
                            .is_some()
                    );
                    reader.last_change()
                }
                "log line" => {
                    assert!(
                        reader
                            .add_log_line(&campaign, item, "Rode north.")
                            .is_some()
                    );
                    reader.last_change()
                }
                "form" => {
                    reader.begin_edit(&campaign, item);
                    reader.set_draft_status(hob, "ready");
                    assert!(reader.save_draft(item, &index, &campaign).is_some());
                    reader.last_change()
                }
                _ => {
                    assert!(
                        reader
                            .rename_note(&campaign, item, &index, "Hobb")
                            .is_some()
                    );
                    match reader.newest_result() {
                        Some(ReaderResult::Name(_, change)) => Some(change.clone()),
                        _ => None,
                    }
                }
            };
            let change = change.unwrap_or_else(|| panic!("{writer}: a change with its Undo"));
            assert_eq!(
                writes() - before,
                2,
                "{writer}: two writes: the words, then the change"
            );
            let saved = fs::read_to_string(&path).unwrap();
            assert!(
                saved.contains("Keeps the north gate."),
                "{writer}: the typed words: {saved}"
            );
            assert_eq!(saved, change.after(), "{writer}: the write is the change's");
            assert_ne!(
                saved.replace("Keeps the north gate.\n", ""),
                on_disk,
                "{writer}: the change"
            );
            let view = texts.view(
                &campaign,
                &index.items[index.position(hob).unwrap()],
                Place::World,
            );
            assert_eq!(
                view.unwrap().state,
                TextState::Writing,
                "{writer}: no conflict"
            );
            assert!(
                texts.unsaved(campaign.id).is_empty(),
                "{writer}: nothing waits"
            );
            // Its Undo takes back the change alone: the file gets exactly the bytes the change
            // replaced, which are the bytes the first write saved (the order: the words, then the
            // change).
            change.undo(&texts, &campaign).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{on_disk}Keeps the north gate.\n"),
                "{writer}: exact bytes, the saved words in them"
            );
            assert_eq!(
                texts.words(campaign.id, hob).as_deref(),
                Some(typed.as_str())
            );
            texts.save_now(campaign.id, hob);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{on_disk}Keeps the north gate.\n"),
                "{writer}: Undo keeps the words"
            );
            // Words typed after the change end its Undo: it refuses and writes nothing.
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(hob).unwrap()];
            assert!(
                reader
                    .change(&campaign, item, &index, "status", "lost".into())
                    .is_some()
            );
            let later = reader.last_change().unwrap();
            let more = format!("{typed}And the east one.\n");
            texts.edited(campaign.id, hob, Place::World, &more);
            texts.save_pending();
            let typed_after = fs::read_to_string(&path).unwrap();
            assert!(
                later.undo(&texts, &campaign).is_err(),
                "{writer}: Undo after typing refuses"
            );
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                typed_after,
                "{writer}: bytes kept"
            );
        }
        // X5: a read-only note keeps its bytes for every write of its text (autosave, Ctrl+S,
        // Overwrite, an act with unsaved words), and the draft keeps its words and says why.
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        let path = dir.path().join(&item.entry.path);
        let owner = texts::WorldNotes::default();
        let mut reader = owner.reader();
        let texts = reader.texts().clone();
        let words = texts.view(&campaign, item, Place::World).unwrap().words;
        let read_only = |on: bool| {
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(on);
            fs::set_permissions(&path, permissions).unwrap();
        };
        let original = fs::read_to_string(&path).unwrap();
        read_only(true);
        texts.edited(campaign.id, hob, Place::World, &format!("{words}Kept."));
        texts.save_pending();
        texts.save_now(campaign.id, hob);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "X5: save keeps the bytes"
        );
        let failed = texts.view(&campaign, item, Place::World).unwrap().state;
        assert_eq!(
            failed,
            TextState::Failed(crate::library::ReadOnly::File.reason().into()),
            "X5: the draft says why"
        );
        assert!(
            reader
                .change(&campaign, item, &index, "status", "dead".into())
                .is_none()
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "X5: an act keeps the bytes"
        );
        read_only(false);
        let outside = format!("{original}Theirs.\n");
        fs::write(&path, &outside).unwrap();
        texts.save_now(campaign.id, hob);
        read_only(true);
        assert!(
            texts.overwrite(&campaign, hob).is_err(),
            "X5: Overwrite refused"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            outside,
            "X5: Overwrite keeps the bytes"
        );
        assert!(
            texts
                .words(campaign.id, hob)
                .is_some_and(|words| words.ends_with("Kept."))
        );
        read_only(false);
        // A failed Overwrite must not lend the outside header to a later save
        // when sync puts the original file back.
        let tagged = format!(
            "---\nsplat_schema: 2\nsplat_id: {hob}\nsplat_kind: world\nsplat_name: Hob\nsplat_type: npc\ntags: [coast]\n---\n\n# Hob\n"
        );
        let retried = [false, true].map(|close| {
            fs::write(&path, &tagged).unwrap();
            let owner = texts::WorldNotes::default();
            let drafts = owner.texts();
            drafts.view(&campaign, item, Place::World).unwrap();
            drafts.edited(campaign.id, hob, Place::World, "Kept.");
            fs::write(&path, &outside).unwrap();
            drafts.save_now(campaign.id, hob);
            drafts.fail_writes(campaign.id, hob, Some(28));
            let refused = drafts.overwrite(&campaign, hob).is_err();
            drafts.fail_writes(campaign.id, hob, None);
            fs::write(&path, &tagged).unwrap();
            if close {
                drafts.flush_for_close();
            } else {
                drafts.save_now(campaign.id, hob);
            }
            (refused, fs::read_to_string(&path).unwrap())
        });
        let kept = (true, format!("{tagged}Kept."));
        assert_eq!(
            retried,
            [kept.clone(), kept],
            "Ctrl+S and close keep the original properties after a failed Overwrite"
        );
        fs::write(&path, &outside).unwrap();
        // The file was replaced even when the folder sync failed. The draft shows
        // the warning and the write still has an Undo.
        texts.save_now(campaign.id, hob);
        splat_campaign::file_batch::fail_folder_sync(true);
        let saved = texts.overwrite(&campaign, hob);
        splat_campaign::file_batch::fail_folder_sync(false);
        let saved = saved.expect("World keeps Undo after a folder sync error");
        assert!(matches!(
            texts.view(&campaign, item, Place::World).unwrap().state,
            TextState::Failed(_)
        ));
        assert!(fs::read_to_string(&path).unwrap().ends_with("Kept."));
        saved.undo(&texts, &campaign).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        // X5: separating a copy (World's repair and Encounters' alike call `new_identity` with
        // the app's one store) saves the note's unsaved words first, then writes the new identity.
        let reed = create_entry(&campaign, "Reed", &WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(reed).unwrap()];
        let words = texts.view(&campaign, item, Place::World).unwrap().words;
        texts.edited(
            campaign.id,
            reed,
            Place::World,
            &format!("{words}Reed's words."),
        );
        let writes = || crate::note_draft::WRITES.get();
        let before = writes();
        let copy = DuplicateCopy::campaign(&campaign, &item.entry);
        let (separate, new) = new_identity(&texts, &campaign, &copy).unwrap();
        assert_eq!(writes() - before, 2, "X5: the words, then the identity");
        let separated = fs::read_to_string(dir.path().join(&item.entry.path)).unwrap();
        assert!(
            separated.ends_with("Reed's words.") && separated.contains(&new.to_string()),
            "X5: the new identity and the typed words together: {separated}"
        );
        // Its Undo puts back the saved words with the old identity, though the open text's draft
        // is for the old note and holds no bytes of the file now.
        splat_campaign::file_batch::fail_folder_sync(true);
        let undone = separate.undo(&texts, &campaign);
        splat_campaign::file_batch::fail_folder_sync(false);
        undone.expect("X5: the identity's Undo");
        assert!(
            texts.write_warning().is_some_and(
                |words| words.contains(&item.entry.path) && words.contains("did not confirm")
            ),
            "the closed note's Undo names the unconfirmed write"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(&item.entry.path)).unwrap(),
            separate.before(),
            "X5: the identity's Undo puts back the bytes"
        );

        // Lead re-check of b09391df3, Y1: a text is bound to its note in every disk read of its
        // draft. The campaign folder's read-only state refuses its save, as `save_entry` does.
        let notes = [
            "Reed Bay",
            "Amber Hull",
            "Coral Gate",
            "Salt Row",
            "Tern Point",
        ]
        .map(|name| create_entry(&campaign, name, &WorldType::NPC).unwrap());
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = |id: Uuid| &index.items[index.position(id).unwrap()];
        let file = |id: Uuid| campaign.path.join(&item(id).entry.path);
        let stranger = |name: &str| {
            frontmatter(Uuid::new_v4(), name, &WorldType::NPC).unwrap()
                + &format!("\n# {name}\nA copper bell.\n")
        };
        let world = Place::World;
        let [reed, amber, coral, salt, tern] = notes;
        let kept = fs::read_to_string(file(reed)).unwrap();
        texts.view(&campaign, item(reed), world).unwrap();
        texts.edited(campaign.id, reed, world, "A note from the shore.");
        let open = fs::metadata(&campaign.path).unwrap().permissions();
        let mut locked = open.clone();
        locked.set_readonly(true);
        fs::set_permissions(&campaign.path, locked).unwrap();
        texts.save_now(campaign.id, reed);
        fs::set_permissions(&campaign.path, open).unwrap();
        assert_eq!(
            fs::read_to_string(file(reed)).unwrap(),
            kept,
            "Y1: read-only root"
        );
        // A clean draft does not follow another note's bytes at its path, so typing then
        // saving writes nothing over that note.
        texts.view(&campaign, item(amber), world).unwrap();
        let other = stranger("Brass Hull");
        fs::write(file(amber), &other).unwrap();
        texts.poll(std::time::Instant::now());
        texts.edited(campaign.id, amber, world, "A line meant for Amber Hull.");
        texts.save_now(campaign.id, amber);
        assert_eq!(
            fs::read_to_string(file(amber)).unwrap(),
            other,
            "Y1: no follow"
        );
        // Unsaved words meet another note at the path: the note is gone from it, and
        // Overwrite cannot write there.
        texts.view(&campaign, item(coral), world).unwrap();
        texts.edited(campaign.id, coral, world, "Saved for the gate.");
        let other = stranger("Copper Gate");
        fs::write(file(coral), &other).unwrap();
        texts.save_now(campaign.id, coral);
        assert_eq!(
            texts.view(&campaign, item(coral), world).unwrap().state,
            TextState::Missing,
            "Y1: gone from its path"
        );
        assert!(texts.overwrite(&campaign, coral).is_err());
        assert_eq!(
            fs::read_to_string(file(coral)).unwrap(),
            other,
            "Y1: no overwrite"
        );
        // Z1: a draft is made for the note the DM opened. Sync put another note's bytes at its
        // path before the first open: no draft is made of them, and typing writes nothing there.
        let lime = create_entry(&campaign, "Lime Reach", &WorldType::NPC).unwrap();
        let copper = create_entry(&campaign, "Copper Mill", &WorldType::NPC).unwrap();
        let wick = create_entry(&campaign, "Grey Wick", &WorldType::NPC).unwrap();
        let moss = create_entry(&campaign, "Moss Gate", &WorldType::NPC).unwrap();
        let clay = create_entry(&campaign, "Clay Port", &WorldType::NPC).unwrap();
        let elm = create_entry(&campaign, "Elm Pier", &WorldType::NPC).unwrap();
        let later = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let later_item = |id: Uuid| &later.items[later.position(id).unwrap()];
        let later_file = |id: Uuid| campaign.path.join(&later_item(id).entry.path);
        let other = stranger("Cloud Mill");
        fs::write(later_file(lime), &other).unwrap();
        assert!(
            texts.view(&campaign, later_item(lime), world).is_err(),
            "Z1: no draft of another note's bytes"
        );
        texts.edited(campaign.id, lime, world, "The north gate opens.");
        texts.save_now(campaign.id, lime);
        assert_eq!(
            fs::read_to_string(later_file(lime)).unwrap(),
            other,
            "Z1: the first open"
        );
        // Z1: Reload after a conflict, sync puts another note at the path, then `Undo reload` and
        // Overwrite: the words come back, the note is gone from its path, and the other note
        // keeps its bytes.
        texts.view(&campaign, later_item(copper), world).unwrap();
        texts.edited(campaign.id, copper, world, "An oak bell.");
        let theirs = fs::read_to_string(later_file(copper)).unwrap() + "Pine tower.";
        fs::write(later_file(copper), &theirs).unwrap();
        texts.save_now(campaign.id, copper);
        texts.reload(campaign.id, copper).unwrap();
        let other = stranger("Bog Quay");
        fs::write(later_file(copper), &other).unwrap();
        texts.undo_reload(campaign.id, copper);
        assert_eq!(
            texts
                .view(&campaign, later_item(copper), world)
                .unwrap()
                .state,
            TextState::Missing,
            "Z1: Undo reload meets another note"
        );
        assert!(texts.overwrite(&campaign, copper).is_err());
        assert_eq!(
            fs::read_to_string(later_file(copper)).unwrap(),
            other,
            "Z1: Undo reload, then Overwrite"
        );
        assert_eq!(
            texts.words(campaign.id, copper).as_deref(),
            Some("An oak bell.")
        );
        // W1: bytes whose id cannot be read give no write. Another note whose properties do not
        // parse, at a note's path before its first open, keeps its bytes.
        let malformed = stranger("Rope Mill").replacen("---\n", "---\nweather: [\n", 1);
        assert!(splat::content::file_id(&malformed).whole().is_none());
        fs::write(later_file(wick), &malformed).unwrap();
        assert!(
            texts.view(&campaign, later_item(wick), world).is_err(),
            "W1: no draft of bytes whose id cannot be read"
        );
        texts.edited(campaign.id, wick, world, "A green cart.");
        texts.save_now(campaign.id, wick);
        assert_eq!(
            fs::read_to_string(later_file(wick)).unwrap(),
            malformed,
            "W1: the first open"
        );
        // W1: a note whose properties stop parsing under the DM's words: the words wait and
        // nothing is written; readable again with its id, the draft meets it as a save does.
        let moss_file = fs::read_to_string(later_file(moss)).unwrap();
        texts.view(&campaign, later_item(moss), world).unwrap();
        texts.edited(campaign.id, moss, world, "Words for the moss gate.");
        let broken = moss_file.replacen("---\n", "---\nweather: [\n", 1);
        fs::write(later_file(moss), &broken).unwrap();
        texts.save_now(campaign.id, moss);
        assert_eq!(
            fs::read_to_string(later_file(moss)).unwrap(),
            broken,
            "W1: nothing written over unreadable properties"
        );
        assert_eq!(
            texts
                .view(&campaign, later_item(moss), world)
                .unwrap()
                .state,
            TextState::Failed(crate::note_draft::UNREADABLE.into()),
            "W1: the words wait"
        );
        fs::write(later_file(moss), &moss_file).unwrap();
        texts.view(&campaign, later_item(moss), world).unwrap();
        texts.save_now(campaign.id, moss);
        assert!(
            fs::read_to_string(later_file(moss))
                .unwrap()
                .ends_with("Words for the moss gate."),
            "W1: readable again, the words save"
        );
        // Y3: while a text is in conflict, nothing else writes its note. A Status change
        // refuses with its reason, so no Log line is made from bytes the DM has not seen.
        let mut reader = Reader {
            played: Some("[[Northern Watch]]".into()),
            day: Some(3),
            ..owner.reader()
        };
        texts.view(&campaign, item(salt), world).unwrap();
        texts.edited(campaign.id, salt, world, "My tide times.");
        let outside = fields::patch(
            &fs::read_to_string(file(salt)).unwrap(),
            "status",
            "sheltered".into(),
        )
        .unwrap()
            + "The other map.";
        fs::write(file(salt), &outside).unwrap();
        texts.save_now(campaign.id, salt);
        assert!(matches!(
            texts.view(&campaign, item(salt), world).unwrap().state,
            TextState::Conflict { .. }
        ));
        assert!(
            reader
                .change(&campaign, item(salt), &index, "status", "waiting".into())
                .is_none(),
            "Y3: status refused while the text is in conflict"
        );
        assert_eq!(
            fs::read_to_string(file(salt)).unwrap(),
            outside,
            "Y3: status refused"
        );
        assert_eq!(
            texts.words(campaign.id, salt).as_deref(),
            Some("My tide times.")
        );
        // Z5: Reload takes the file's words, and the next Status change logs the prior value the
        // file holds (`sheltered`), not the one the index read before (`alive`).
        texts.reload(campaign.id, salt).unwrap();
        assert!(
            reader
                .change(&campaign, item(salt), &index, "status", "waiting".into())
                .is_some()
        );
        let logged = fs::read_to_string(file(salt)).unwrap();
        assert!(
            logged.contains("Status sheltered → waiting.") && !logged.contains("alive →"),
            "Z5: the prior value from the patched bytes: {logged}"
        );
        let result = reader.last_change().unwrap();
        assert_eq!(
            result.word, "Set Status to “waiting”. It was “sheltered”.",
            "W4: the result names the prior value the Log names"
        );
        // W2: a draft is found by its note, never by a path. A's typed words wait after B's file
        // was moved onto A's path; B, open in Lookup with words of its own, gets a Log line: B's
        // words are saved first, A's stay in A's draft, and the Log line's Undo refuses while B
        // has newer words.
        let clay_path = later_file(clay);
        texts.view(&campaign, later_item(clay), world).unwrap();
        texts.edited(campaign.id, clay, world, "The old port's words.");
        fs::rename(later_file(elm), &clay_path).unwrap();
        texts.save_now(campaign.id, clay);
        let moved = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let pier = &moved.items[moved.position(elm).unwrap()];
        texts.view(&campaign, pier, Place::Lookup).unwrap();
        texts.edited(campaign.id, elm, Place::Lookup, "The new pier's words.");
        assert!(
            reader
                .add_log_line(&campaign, pier, "A net arrived.")
                .is_some()
        );
        let saved = fs::read_to_string(&clay_path).unwrap();
        assert!(
            saved.contains("The new pier's words.") && saved.contains("A net arrived."),
            "W2: B's words, then its Log line: {saved}"
        );
        assert_eq!(
            texts.view(&campaign, pier, Place::Lookup).unwrap().state,
            TextState::Writing,
            "W2: no conflict with Splat's own Log line"
        );
        assert_eq!(
            texts.words(campaign.id, clay).as_deref(),
            Some("The old port's words.")
        );
        let logged = reader.last_change().unwrap();
        texts.edited(
            campaign.id,
            elm,
            Place::Lookup,
            "The new pier's words. A rope.",
        );
        assert!(
            logged.undo(&texts, &campaign).is_err(),
            "W2: the Undo does not write through B's unsaved words"
        );
        assert_eq!(fs::read_to_string(&clay_path).unwrap(), saved);
        // A rename made elsewhere during a conflict: the head and the title line are read from
        // the same bytes, so Overwrite keeps the new title.
        texts.view(&campaign, item(tern), world).unwrap();
        texts.edited(campaign.id, tern, world, "My tide times.");
        let outside = fs::read_to_string(file(tern))
            .unwrap()
            .replace("Tern Point", "Tern Sound")
            + "An outside line.";
        fs::write(file(tern), &outside).unwrap();
        texts.save_now(campaign.id, tern);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let renamed = &index.items[index.position(tern).unwrap()];
        texts.view(&campaign, renamed, world).unwrap();
        texts.overwrite(&campaign, tern).unwrap();
        let after = fs::read_to_string(file(tern)).unwrap();
        assert!(
            after.ends_with("# Tern Sound\n\nMy tide times."),
            "Y3: the new title kept: {after}"
        );
    }

    /// A line ending is not a word: a world note with `\r\n` endings gives its text's editor the
    /// same words as its `\n` twin (so the same drawn document); a walk asks for no save and
    /// leaves the file's bytes; a value change with no unsaved text keeps them (the plain path);
    /// one typed letter saves the whole file, head and text, with `\n`.
    #[test]
    fn a_crlf_note_is_read_with_line_feeds_and_rewritten_only_when_its_text_is() {
        use texts::Place;
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let twin = create_entry(&campaign, "Twin", &WorldType::NPC).unwrap();
        let path = dir.path().join("NPCs/Hob.md");
        let lf = fs::read_to_string(&path).unwrap();
        let body = "Keeps the gate.\n\n## Wants\n\nA warm cloak.\n";
        let lf = format!("{lf}{body}");
        let crlf = lf.replace('\n', "\r\n");
        fs::write(&path, &crlf).unwrap();
        let twin_path = dir.path().join("NPCs/Twin.md");
        let twin_file = fs::read_to_string(&twin_path).unwrap();
        fs::write(&twin_path, format!("{twin_file}{body}")).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut reader = Reader::default();
        let texts = reader.texts().clone();
        let item = &index.items[index.position(hob).unwrap()];
        let twin_item = &index.items[index.position(twin).unwrap()];
        let words = texts.view(&campaign, item, Place::World).unwrap().words;
        let twin_words = texts
            .view(&campaign, twin_item, Place::World)
            .unwrap()
            .words;
        assert!(
            !words.contains('\r'),
            "the editor's words have no \\r: {words:?}"
        );
        assert_eq!(words, twin_words, "the same words as the \\n twin");
        // A walk: nothing typed, nothing saved, the bytes kept.
        texts.edited(campaign.id, hob, Place::World, &words);
        texts.save_pending();
        texts.poll(std::time::Instant::now());
        assert!(
            texts.unsaved(campaign.id).is_empty(),
            "loading makes no draft dirty"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            crlf,
            "the file keeps its bytes"
        );
        // A value change with no unsaved text takes the plain path: the \r\n endings stay.
        assert!(
            reader
                .change(&campaign, item, &index, "status", "dead".into())
                .is_some()
        );
        let changed = fs::read_to_string(&path).unwrap();
        assert!(changed.contains("dead"), "the value changed");
        assert_eq!(
            changed.matches("\r\n").count(),
            changed.matches('\n').count(),
            "a value change keeps the file's \\r\\n endings: {changed:?}"
        );
        // One typed letter: the whole file, head and text, has \n endings.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        let words = texts.view(&campaign, item, Place::World).unwrap().words;
        texts.edited(campaign.id, hob, Place::World, &format!("{words}x"));
        texts.save_now(campaign.id, hob);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            !saved.contains('\r'),
            "the saved file has \\n endings: {saved:?}"
        );
        assert_eq!(saved, format!("{}x", changed.replace("\r\n", "\n")));
        // X3: the frame logic may run any number of times between two draws (the timer runs it
        // and asks for a draw; the draw runs it again): the note drawn last, with the keyboard,
        // is not saved early, not dropped, and keeps its typing history.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        // A draw draws the note with the keyboard, as the app's frame does.
        texts.begin_draw();
        let view = texts.view(&campaign, item, Place::World).unwrap();
        texts.writing(campaign.id, hob);
        texts.edited(campaign.id, hob, Place::World, &format!("{}y", view.words));
        let now = std::time::Instant::now();
        for _ in 0..3 {
            assert!(
                matches!(texts.poll(now), crate::lookup::Changed::Nothing),
                "X3: no reload while the DM writes"
            );
        }
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            saved,
            "X3: no save before its time"
        );
        assert!(
            texts.step(campaign.id, hob, Place::World, true)
                && texts.words(campaign.id, hob).as_deref() == Some(view.words.as_ref()),
            "X3: the note keeps its typing history"
        );
        // X2: a file that ends at its title or at its closing fence, with no last line break:
        // the first typed words start their own line, and the file opens again as the same
        // note with those words.
        let file = fs::read_to_string(&twin_path).unwrap();
        let fence = crate::session_notes::split_note(&file)
            .unwrap()
            .0
            .trim_end_matches('\n')
            .to_owned();
        let title = format!("{fence}\n\n# Twin");
        for head in [title, fence] {
            fs::write(&twin_path, &head).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(twin).unwrap()];
            let texts = Reader::default().texts().clone();
            assert_eq!(
                texts
                    .view(&campaign, item, Place::World)
                    .unwrap()
                    .words
                    .as_ref(),
                ""
            );
            texts.edited(campaign.id, twin, Place::World, "Keep the bell.");
            texts.save_now(campaign.id, twin);
            let saved = fs::read_to_string(&twin_path).unwrap();
            assert_eq!(saved, format!("{head}\nKeep the bell."), "X2: {head:?}");
            let reopened = Entry::parse(&item.entry.path, &saved).unwrap();
            assert_eq!(reopened.id, twin, "X2: the same note");
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(twin).unwrap()];
            let again = Reader::default().texts().clone();
            assert_eq!(
                again
                    .view(&campaign, item, Place::World)
                    .unwrap()
                    .words
                    .as_ref(),
                "Keep the bell.",
                "X2: the words read back"
            );
        }
        // Y3 ruling: the bytes alone cannot tell a typed `# Twin` first line from a title line
        // that was there when the note was made, so today's rule stays: a first line that is the
        // note's name after the front matter is its title line, and the text starts after it.
        // No byte is lost; the line shows as the title.
        let fence = format!("{}\n", fence_only(&fs::read_to_string(&twin_path).unwrap()));
        fs::write(&twin_path, &fence).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(twin).unwrap()];
        let texts = Reader::default().texts().clone();
        texts.view(&campaign, item, Place::World).unwrap();
        texts.edited(campaign.id, twin, Place::World, "# Twin\nMy tide times.");
        texts.save_now(campaign.id, twin);
        assert_eq!(
            fs::read_to_string(&twin_path).unwrap(),
            format!("{fence}# Twin\nMy tide times."),
            "Y3: the bytes as typed"
        );
        let again = Reader::default().texts().clone();
        assert_eq!(
            again
                .view(&campaign, item, Place::World)
                .unwrap()
                .words
                .as_ref(),
            "My tide times.",
            "Y3: the typed name line is the title line"
        );
    }

    /// The front matter of a note, with no line break after its closing fence.
    fn fence_only(file: &str) -> String {
        crate::session_notes::split_note(file)
            .unwrap()
            .0
            .trim_end_matches('\n')
            .to_owned()
    }

    #[test]
    fn a_change_in_play_writes_the_field_and_a_log_line_and_one_undo_removes_both() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let arena = create_entry(&campaign, "The Arena", &WorldType::LOCATION).unwrap();
        let cart = create_entry(&campaign, "Harvest Cart", &WorldType::from_words("team")).unwrap();
        let session = format!(
            "---\nsession_id: {}\nsession_title: ''\nsession_date: 2026-01-01\nsession_number: 1\n---\n# Session 1\n",
            Uuid::new_v4()
        );
        fs::create_dir_all(dir.path().join("Sessions")).unwrap();
        fs::write(dir.path().join("Sessions/Session 1.md"), session).unwrap();
        let path = dir.path().join("NPCs/Hob.md");
        let original = fs::read_to_string(&path).unwrap();
        let mut reader = Reader {
            played: Some("[[Session 1]]".into()),
            day: Some(2),
            ..Default::default()
        };
        let mut change = |key: &str, value: Value| {
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(hob).unwrap()];
            assert!(reader.change(&campaign, item, &index, key, value).is_some());
            reader.last_change().unwrap()
        };
        let status = change("status", "dead".into());
        let place = change("in", serde_yaml_ng::to_value(EntryRef::id(arena)).unwrap());
        let group = change("part_of", Value::Sequence(vec!["[[Harvest Cart]]".into()]));
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with(
                "## Log\n\n- [[Session 1]], Day 2: Status alive → dead.\n- [[Session 1]], Day 2: Place not set → [[The Arena]].\n- [[Session 1]], Day 2: Part of not set → [[Harvest Cart]].\n"
            ),
            "{text}"
        );
        // Round 26 FE3: a result is a sentence; only the Log keeps the arrow form.
        assert_eq!(status.word, "Set Status to “dead”. It was “alive”.");
        assert_eq!(place.word, "Set Place to “The Arena”.");
        assert_eq!(group.word, "Set Part of to “Harvest Cart”.");
        assert_eq!(group.kind, ChangeKind::PartOf);

        // Undo takes back the field and its Log line together.
        group
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        let without_group = fs::read_to_string(&path).unwrap();
        assert!(
            !without_group.contains("splat_part_of") && !without_group.contains("Harvest Cart")
        );
        assert!(without_group.ends_with("Place not set → [[The Arena]].\n"));
        fs::write(&path, &text).unwrap();

        // A home base stays separate from the place and memberships, and has one checked Undo.
        let home = change(
            "home",
            serde_yaml_ng::to_value(EntryRef::id(arena)).unwrap(),
        );
        assert_eq!(home.word, "Set Home base to “The Arena”.");
        assert!(
            home.after()
                .ends_with("- [[Session 1]], Day 2: Home base not set → [[The Arena]].\n")
        );
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(index.residents(arena), &[index.position(hob).unwrap()]);
        assert_eq!(index.place_of(hob), index.position(arena));
        assert_eq!(index.members(cart), &[index.position(hob).unwrap()]);
        home.undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            text,
            "Undo restores the original fields and Log"
        );

        // The session, the place and the group each show the line. The entry holds it.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let changes = index.world_changes(&dir.path().join("Sessions/Session 1.md"));
        assert_eq!(changes.len(), 3);
        assert!(
            changes
                .iter()
                .all(|(source, _)| index.items[*source].entry.id == hob)
        );
        for (id, words) in [
            (arena, "Place not set → The Arena."),
            (cart, "Part of not set → Harvest Cart."),
        ] {
            let about = index.lines_about(id);
            assert!(
                about.iter().any(|mention| {
                    index.items[mention.source].lines[mention.line.unwrap()]
                        .words()
                        .ends_with(words)
                }),
                "{words}"
            );
        }
        assert_eq!(index.members(cart).len(), 1);

        // F6: `Add to Log` writes the DM's words as one line with the stamp a change has at
        // that moment, and the session lists it. Its Undo takes back that line alone.
        let before_log = fs::read_to_string(&path).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        assert!(
            reader
                .add_log_line(&campaign, item, "Gave the gate key to Iselle.")
                .is_some()
        );
        let logged = fs::read_to_string(&path).unwrap();
        assert_eq!(
            logged,
            format!("{before_log}- [[Session 1]], Day 2: Gave the gate key to Iselle.\n")
        );
        let line = reader.last_change().unwrap();
        assert_eq!(line.word, "Added to the Log for “Hob”.");
        assert_eq!(line.undo_step("Hob").label(), "Undo add Log line");
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            index
                .world_changes(&dir.path().join("Sessions/Session 1.md"))
                .len(),
            4
        );
        line.undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before_log);
        // A done scene of an earlier session names that session, not the one played now; a
        // scene of the session played now keeps the day. The field shows the stamp its Enter
        // writes.
        let scene = |link: &str| SceneSession {
            id: Uuid::new_v4(),
            link: link.into(),
        };
        let (s0, s1) = (scene("[[Session 0]]"), scene("[[Session 1]]"));
        let enter = |reader: &mut Reader, stamp: &str, shown: &str| {
            let view = reader.log_view(item, &index, &campaign).expect("the field");
            assert!(
                view.stamp
                    .as_deref()
                    .is_some_and(|seen| seen.contains(shown)),
                "the field shows {shown}: {:?}",
                view.stamp
            );
            let _ = reader.log_enter(item, &campaign);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{before_log}- {stamp}: Paid the toll.\n")
            );
            let line = reader.last_change().unwrap();
            line.undo(&crate::world::texts::Texts::new(), &campaign)
                .unwrap();
        };
        for (scene, stamp, shown) in [
            (s0.clone(), "[[Session 0]]", "Session 0"),
            (s1.clone(), "[[Session 1]], Day 2", "Day 2"),
        ] {
            reader.open_scene_log((campaign.id, hob), "Hob", "", Some(scene));
            reader.set_log_words(campaign.id, hob, "Paid the toll.");
            enter(&mut reader, stamp, shown);
        }
        reader.played_id = Some(s1.id);
        reader.open_log(campaign.id, hob, "Hob", "");
        reader.set_log_words(campaign.id, hob, "Paid the toll.");
        reader.day = Some(3);
        reader.played = Some("[[Session 2]]".into());
        reader.played_id = Some(Uuid::new_v4());
        reader.relink_log_sessions(campaign.id, 1, |id| {
            (id == s1.id).then(|| "[[Ford]]".into())
        });
        enter(&mut reader, "[[Ford]], Day 2", "Ford, Day 2");
        reader.open_log(campaign.id, hob, "Hob", "");
        reader.set_log_words(campaign.id, hob, "Paid the toll.");
        reader.day = Some(4);
        reader.use_current_stamp(campaign.id, hob);
        enter(&mut reader, "[[Session 2]], Day 4", "Day 4");
        reader.day = Some(2);
        reader.played = Some(s1.link.clone());
        reader.played_id = Some(s1.id);
        // Words typed from Session 0's scene keep Session 0 when a Session 1 scene opens the
        // field again before Enter, and a rename of Session 0's note while the field is open
        // gives the field and its line the new name.
        reader.open_scene_log((campaign.id, hob), "Hob", "", Some(s0.clone()));
        reader.set_log_words(campaign.id, hob, "Paid the toll.");
        reader.open_scene_log((campaign.id, hob), "Hob", "Met the ferryman", Some(s1));
        reader.relink_log_sessions(campaign.id, 2, |id| {
            (id == s0.id).then(|| "[[Session 0 Ford]]".into())
        });
        let _ = reader.log_enter(item, &campaign);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before_log,
            "Enter waits for the choice"
        );
        reader.choose_log((campaign.id, hob), false);
        enter(&mut reader, "[[Session 0 Ford]]", "Session 0 Ford");

        // The session file moves while the line is discarded. Undo must pick up the
        // new name even though the listing stays the same after the move.
        let playing = reader.current_stamp();
        let other = Uuid::new_v4();
        let session = playing.session.unwrap();
        reader.open_log(other, hob, "Hob", "Other campaign.");
        reader.open_log(campaign.id, hob, "Hob", "Paid the toll.");
        reader.discard_log(campaign.id, hob, "Paid the toll.");
        let ticket = reader
            .held
            .results
            .get(&recovery(Recovery::Log, campaign.id, hob))
            .unwrap()
            .ticket_for_caller_test();
        let renamed = |reader: &mut Reader| {
            reader.relink_log_sessions(campaign.id, 3, |id| {
                (id == session).then(|| "[[River]]".into())
            });
        };
        reader.played = Some("[[River]]".into());
        renamed(&mut reader);
        reader.undo_result(ticket, Some(hob), &campaign);
        renamed(&mut reader);
        reader.relink_log_sessions(campaign.id, 3, |_| panic!("unchanged fields and listing"));
        assert_eq!(
            reader.line_stamp_of((other, hob)).as_deref(),
            Some("[[Session 1]], Day 2"),
            "the copy in another campaign keeps its own name"
        );
        enter(&mut reader, "[[River]], Day 2", "River, Day 2");

        // After play ends the DM can also choose the current, empty stamp.
        reader.open_log(campaign.id, hob, "Hob", "Paid the toll.");
        reader.played_id = None;
        reader.played = None;
        reader.day = None;
        let view = reader.log_view(item, &index, &campaign).unwrap();
        assert_eq!(view.use_current.as_deref(), Some("Remove session and day"));
        assert!(view.stamp.is_some());
        reader.use_current_stamp(campaign.id, hob);
        let view = reader.log_view(item, &index, &campaign).unwrap();
        assert!(view.stamp.is_none() && view.use_current.is_none());
        let _ = reader.log_enter(item, &campaign);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{before_log}- Paid the toll.\n")
        );
        reader
            .last_change()
            .unwrap()
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        reader.played_id = playing.session;
        reader.played = playing.link;
        reader.day = playing.day;

        fs::write(&path, &without_group).unwrap();
        let text = without_group;
        // Choosing the value that is already there writes nothing.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        let same_place = serde_yaml_ng::to_value(EntryRef::id(arena)).unwrap();
        assert!(
            reader
                .change(&campaign, item, &index, "in", same_place)
                .is_none()
        );
        assert!(
            reader
                .change(&campaign, item, &index, "status", "dead".into())
                .is_none()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        // W3: each kind of value, written in the file by an outside editor after the index read
        // it, then chosen in play: decided from the bytes, nothing is written and no Log line.
        let guild =
            create_entry(&campaign, "Tow Guild", &WorldType::from_words("faction")).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        let groups = Value::Sequence(vec![index.link_to(index.position(guild).unwrap()).into()]);
        for (key, value) in [
            ("status", Value::from("missing")),
            ("creature", Value::from("Guard")),
            ("in", serde_yaml_ng::to_value(EntryRef::id(guild)).unwrap()),
            (
                "home",
                serde_yaml_ng::to_value(EntryRef::id(arena)).unwrap(),
            ),
            ("part_of", groups),
        ] {
            let outside = fields::patch(
                &fs::read_to_string(&path).unwrap(),
                key,
                edit::stored_value(&index, value.clone()),
            )
            .unwrap();
            fs::write(&path, &outside).unwrap();
            assert!(
                reader.change(&campaign, item, &index, key, value).is_none(),
                "W3: {key}"
            );
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                outside,
                "W3: {key} already in the file writes nothing"
            );
        }

        // With no session, a change writes no Log line.
        fs::write(&path, &original).unwrap();
        assert!(original.ends_with("## Log\n"));
        reader.played = None;
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        reader.change(&campaign, item, &index, "status", "dead".into());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace("splat_status: alive", "splat_status: dead"),
            "the empty Log stays untouched"
        );
        // With no session, `Add to Log` still writes the line the DM asked for, with the day
        // alone; with no day either, the words alone.
        for (day, line) in [(Some(2), "- Day 2: Rode north."), (None, "- Rode north.")] {
            reader.day = day;
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(hob).unwrap()];
            let before = fs::read_to_string(&path).unwrap();
            reader.add_log_line(&campaign, item, "Rode north.");
            let after = fs::read_to_string(&path).unwrap();
            assert!(after.ends_with(&format!("## Log\n\n{line}\n")), "{after}");
            fs::write(&path, &before).unwrap();
        }

        // A pause in one Status edit must not become a separate event in play.
        fs::write(&path, &original).unwrap();
        reader.played = Some("[[Session 1]]".into());
        reader.day = Some(2);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        reader.open_item(item);
        reader.press_change("status", item);
        let field = InlineField::Status;
        reader.set_field_text(campaign.id, field, "captured by");
        reader.save_fields_due(reader.next_field_save().unwrap(), &index, &campaign);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "pause in play"
        );
        assert_eq!(reader.field_words(field), Some("captured by"));
        reader.set_field_text(campaign.id, field, "captured by the Iron Factors");
        reader.save_field(field, item, &index, &campaign);
        let changed = original.replace(
            "splat_status: alive",
            "splat_status: captured by the Iron Factors",
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!(
                "{changed}\n- [[Session 1]], Day 2: Status alive → captured by the Iron Factors.\n"
            ),
            "save the complete Status and one Log line"
        );
        reader
            .last_change()
            .unwrap()
            .undo(reader.texts(), &campaign)
            .unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "undo the entire edit"
        );
    }

    /// Layout PR 9b-R1c: a change's result reads its file on disk only when the index's load
    /// is new (the app loads the index again when a file changes), never on a quiet frame; an
    /// outside edit then ends the result at that load.
    #[test]
    fn a_change_result_reads_its_file_only_at_a_new_index_load() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let path = dir.path().join("NPCs/Hob.md");
        let load = |campaign: &Campaign| {
            std::sync::Arc::new(ContentIndex::load(&[], Some(campaign)).unwrap())
        };
        let stands = |reader: &Reader| reader.last_change().is_some();
        // Each frame of the reader checks the disk (`check_disk`, the GPUI pane's call).
        let mut reader = Reader::default();
        let mut index = load(&campaign);
        let frames = |reader: &mut Reader, index: &ContentIndex, count: usize| {
            for _ in 0..count {
                reader.check_disk(index, Some(&campaign));
            }
        };
        frames(&mut reader, &index, 3);
        // The DM changes the status while the reader shows the entry; the app then loads the
        // index again for the written file.
        {
            let at = index.position(hob).unwrap();
            let _ = reader.change(&campaign, &index.items[at], &index, "status", "away".into());
            assert!(stands(&reader), "9b-R1c-setup: the change's result stands");
        }
        index = load(&campaign);
        frames(&mut reader, &index, 3);
        // Another campaign with a note at the same relative path is read: its check reads none
        // of this campaign's owners, so Hob's result stays (#1186 review, 4).
        {
            let other_dir = tempfile::tempdir().unwrap();
            let other = Campaign {
                id: Uuid::new_v4(),
                ..sample_campaign(other_dir.path())
            };
            let _ = create_entry(&other, "Hob", &WorldType::NPC).unwrap();
            let reads_before = READER_FILE_READS.get();
            reader.check_disk(&load(&other), Some(&other));
            assert!(
                READER_FILE_READS.get() == reads_before && stands(&reader),
                "another campaign's load reads none of this campaign's files, and the result stands"
            );
            // Back in this campaign, its own load checks its own owners again.
            frames(&mut reader, &index, 1);
            assert!(stands(&reader), "back home, the result stands");
        }
        batch::fail_read(Some(&path));
        index = load(&campaign);
        frames(&mut reader, &index, 1);
        batch::fail_read(None);
        assert!(stands(&reader), "a failed read keeps the field change");
        let reads = || READER_FILE_READS.get();
        let before = reads();
        frames(&mut reader, &index, 5);
        assert!(
            reads() == before && stands(&reader),
            "9b-R1c-quiet: quiet frames read no file ({} reads), and the result stands",
            reads() - before
        );
        // An outside edit: nothing reads it until the app loads the index again.
        let words = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{words}\nOutside words.\n")).unwrap();
        frames(&mut reader, &index, 2);
        assert!(
            reads() == before && stands(&reader),
            "9b-R1c-no-load: before the index's load, no read and the result stands"
        );
        index = load(&sample_campaign(dir.path()));
        frames(&mut reader, &index, 2);
        assert!(
            reads() == before + 1 && !stands(&reader),
            "9b-R1c-load: at the new load, one read ({}), and the result ends",
            reads() - before
        );
        // Many notes' results kept: an unchanged draw of one note's footer looks up its own
        // owners and looks at no other note's result (#1186 review, 5).
        let at = index.position(hob).unwrap();
        let item = &index.items[at];
        let _ = reader.change(&campaign, item, &index, "status", "home".into());
        let change = reader.last_change().expect("Hob's change");
        for n in 0..300 {
            reader.held.results.record(ReaderResult::Change(
                NoteOwner {
                    campaign: campaign.id,
                    id: Uuid::new_v4(),
                    path: format!("NPCs/Other {n}.md"),
                },
                change.clone(),
            ));
        }
        let _ = reader.footer_plain(item, &index, Some(&campaign), |_, _| {});
        let looked = crate::design::results::projection_work().looked;
        let lines = reader.footer_plain(item, &index, Some(&campaign), |_, _| {});
        let looked = crate::design::results::projection_work().looked - looked;
        assert!(
            !lines.is_empty() && looked <= 4,
            "an unchanged draw looks at its own note's results only, not the 300 others ({looked})"
        );
    }

    #[test]
    fn a_log_line_follows_the_disk_and_a_failed_write_keeps_the_words() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let hob = create_entry(&campaign, "Hob", &WorldType::NPC).unwrap();
        let oren = create_entry(&campaign, "Oren", &WorldType::NPC).unwrap();
        let path = dir.path().join("NPCs/Hob.md");
        let reader = || Reader {
            played: Some("[[Session 1]]".into()),
            ..Default::default()
        };
        // The same draft must still target the original reminder after a restart.
        let story = create_made(&campaign, "The fire", &WorldType::STORYLINE, "").unwrap();
        let story_path = dir.path().join(&story.relative);
        let before = story.text().replace(
            "## Reminders",
            "## Reminders\n\n- [[Hob]]: Ask about the fire. ^fire",
        );
        fs::write(&story_path, &before).unwrap();
        let mut lookup = reader();
        let key = (campaign.id, hob);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        lookup.open_log(campaign.id, hob, "Hob", "the ropes");
        lookup.held.log_fields.get_mut(&key).unwrap().field.words =
            "Told who burned the ropes.".into();

        // An edit in Obsidian removes the empty Log while the field holds typed words.
        // The line goes after that edit, in a new Log heading.
        let original = fs::read_to_string(&path).unwrap();
        let edited = format!(
            "{}Seen at the ford.\n",
            original.strip_suffix("## Log\n").unwrap()
        );
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        let other = &index.items[index.position(oren).unwrap()];
        lookup.open_item(other);
        lookup.press_change("status", other);
        lookup.set_field_text(campaign.id, InlineField::Status, "on the road");
        lookup.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        // Clear before the next checkpoint. The parked edit must replace the older words.
        lookup.set_field_text(campaign.id, InlineField::Status, "on the run");
        lookup.clear();
        lookup.played = reader().played;
        let fire = &index.items[index.position(story.id).unwrap()];
        lookup.open_reminder(campaign.id, fire, fire.reminders[0].clone(), None);
        lookup.set_log_words(campaign.id, story.id, "Hob saw smoke.");
        let scene = SceneSession {
            id: Uuid::new_v4(),
            link: "[[Session 2]]".into(),
        };
        let fire_key = (campaign.id, story.id);
        lookup.open_scene_log(fire_key, "The fire", "Met the mayor.", Some(scene));
        let _ = lookup.log_enter(fire, &campaign);
        assert_eq!(
            fs::read_to_string(&story_path).unwrap(),
            before,
            "the scene cannot clear the parked cue"
        );
        lookup.choose_log(fire_key, true);
        lookup.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        fs::write(&path, &edited).unwrap();
        drafts.restart();
        lookup = reader();
        lookup.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        lookup.played = Some("[[Session 2]]".into());
        let _ = lookup.log_enter(fire, &campaign);
        let recorded = fs::read_to_string(&story_path).unwrap();
        assert!(
            recorded.contains("[[Session 2]]: Met the mayor."),
            "recover the new scene with its stamp"
        );
        assert!(
            recorded.contains("Ask about the fire."),
            "the scene leaves the cue intact"
        );
        lookup
            .last_change()
            .unwrap()
            .undo(&lookup.held.texts, &campaign)
            .unwrap();
        // Checkpoint after Undo. The next crash falls between recording the
        // outcome and retiring that draft, not before the scene Undo.
        lookup.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        let prompt = lookup.log_view(fire, &index, &campaign).unwrap();
        assert_eq!(prompt.use_current.as_deref(), Some("Use Session 2"));
        assert_eq!(
            prompt.reminder.as_deref(),
            Some("Hob · Ask about the fire.")
        );
        assert_eq!(prompt.words, "Hob saw smoke.");
        assert_eq!(fs::read_to_string(&story_path).unwrap(), before);
        let _ = lookup.log_enter(fire, &campaign);
        let saved = fs::read_to_string(&story_path).unwrap();
        assert!(
            saved.contains("[[Session 1]]: Hob saw smoke. · [[Hob]] ^fire")
                && !saved.contains("Ask about the fire")
        );
        let mut reverse = reader();
        reverse.open_scene_log(fire_key, "The fire", "Keep the key.", None);
        reverse.open_reminder(campaign.id, fire, fire.reminders[0].clone(), None);
        let _ = reverse.log_enter(fire, &campaign);
        assert_eq!(
            fs::read_to_string(&story_path).unwrap(),
            saved,
            "a reminder cannot submit the scene"
        );
        reverse.choose_log(fire_key, false);
        assert_eq!(
            reverse.log_view(fire, &index, &campaign).unwrap().words,
            "Keep the key.",
            "resume keeps the scene"
        );
        lookup.played = reader().played;
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(
            lookup.log_view(item, &index, &campaign).unwrap().words,
            "Told who burned the ropes."
        );
        assert!(
            lookup
                .add_log_line(&campaign, item, "Told who burned the ropes.")
                .is_some()
        );
        let a = fs::read_to_string(&path).unwrap();
        assert_eq!(
            a,
            format!("{edited}\n## Log\n\n- [[Session 1]]: Told who burned the ropes.\n")
        );
        assert!(
            !lookup.held.log_fields.contains_key(&key),
            "Enter closes the field"
        );
        // Crash between writing the note and retiring its local draft.
        drafts.restart();
        let mut after = reader();
        after.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        assert!(
            after.log_view(item, &index, &campaign).is_none(),
            "the submitted line cannot return"
        );
        assert!(
            after.log_view(fire, &index, &campaign).is_none(),
            "a recorded outcome cannot return as a draft"
        );
        after.open_item(other);
        assert_eq!(after.field_words(InlineField::Status), Some("on the run"));
        // A deliberate repeat starts from the new file and remains a draft.
        after.open_log(campaign.id, hob, "Hob", "Told who burned the ropes.");
        after.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        drafts.restart();
        let oren_path = dir.path().join("NPCs/Oren.md");
        let outside = fs::read_to_string(&oren_path)
            .unwrap()
            .replace("alive", "Captured");
        fs::write(&oren_path, &outside).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let other = &index.items[index.position(oren).unwrap()];
        let mut repeat = reader();
        repeat.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        assert_eq!(
            repeat.log_view(item, &index, &campaign).unwrap().words,
            "Told who burned the ropes."
        );
        // The newly loaded index already holds the outside status. Save must still
        // compare against the value the inline edit began with before restart.
        repeat.open_item(other);
        let _ = repeat.save_field(InlineField::Status, other, &index, &campaign);
        assert_eq!(fs::read_to_string(&oren_path).unwrap(), outside);
        let conflict = repeat
            .draft_view(other, &index, &campaign)
            .unwrap()
            .conflict
            .unwrap();
        assert!(conflict.effects.iter().any(|(label, words)| {
            label == "Status" && words.contains("Captured") && words.contains("on the run")
        }));

        // Act A in Lookup, an unrelated act B in the World page's reader, then Undo of A: A's
        // line goes, B's stays.
        let mut world = reader();
        let oren_before = fs::read_to_string(&oren_path).unwrap();
        world
            .add_log_line(&campaign, other, "Paid the toll.")
            .unwrap();
        let oren_after = fs::read_to_string(&oren_path).unwrap();
        assert_ne!(oren_before, oren_after);
        assert!(
            lookup
                .last_change()
                .unwrap()
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .is_ok()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(fs::read_to_string(&oren_path).unwrap(), oren_after);

        // A failed write names the file, writes nothing, and keeps the field with its words.
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        lookup.open_log(campaign.id, hob, "Hob", "");
        lookup.held.log_fields.get_mut(&key).unwrap().field.words = "Kept.".into();
        let folder = dir.path().join("NPCs");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        let failed = lookup.add_log_line(&campaign, item, "Kept.");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(failed.is_none());
        assert!(
            lookup
                .error
                .as_deref()
                .is_some_and(|error| error.contains("NPCs/Hob.md"))
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(lookup.held.log_fields[&key].field.words, "Kept.");

        // Round 29 FC10, ruling Q-t: a Log field of Hob open in BOTH readers, and an edit form
        // of Hob in one of them, with its save row on screen: each pass the shell shares the
        // readers' state. The one save row says the cause; the other reader's footer does not
        // repeat it. Then the same with the readers exchanged.
        world.open_log(campaign.id, hob, "Hob", "");
        lookup.compact = true;
        let at = index.position(hob).unwrap();
        let drawn =
            |mut world: Reader, mut lookup: Reader, form_in_world: bool| -> (Reader, Reader) {
                {
                    let form = if form_in_world {
                        &mut world
                    } else {
                        &mut lookup
                    };
                    form.begin_edit(&campaign, &index.items[at]);
                }
                let mut shares = 0;
                for pass in 1..=6 {
                    // The form's save row is on screen this pass (the view's record of it).
                    let form = if form_in_world {
                        &mut world
                    } else {
                        &mut lookup
                    };
                    form.begin_draw();
                    form.form_drawn = Some(hob);
                    lookup.sync_forms(&mut world);
                    // Review of f29ef2c0: unchanged passes copy no Log keys again; a field that
                    // opens or closes in one reader is the only thing that makes the other copy
                    // them.
                    if pass == 3 {
                        shares = LOG_KEY_SHARES.get();
                    }
                }
                assert_eq!(
                    LOG_KEY_SHARES.get(),
                    shares,
                    "no copy of the Log keys on an unchanged pass"
                );
                let (form, other) = if form_in_world {
                    (&mut world, &mut lookup)
                } else {
                    (&mut lookup, &mut world)
                };
                assert!(
                    form.save_row_names_log(key) && !form.footer_names_log(key),
                    "one save row says the cause (form in World: {form_in_world})"
                );
                assert!(
                    !other.footer_names_log(key),
                    "the other reader's footer is quiet while the form's save row is on screen"
                );
                // The form's save row is no longer drawn (its page is hidden): the other reader's
                // footer says it, once.
                form.begin_draw();
                form.sync_forms(other);
                assert!(other.footer_names_log(key));
                form.edits.clear();
                (world, lookup)
            };
        let (world, lookup) = drawn(world, lookup, true);
        let (mut world, mut lookup) = drawn(world, lookup, false);
        // A Log field in Lookup only, the form in World: World's save row says it too.
        world.held.log_fields.clear();
        world.begin_edit(&campaign, item);
        lookup.sync_forms(&mut world);
        assert!(world.save_row_names_log(key));
        world.edits.clear();

        // A note that cannot be read, and a note renamed or deleted under the open field: the
        // act names the file and writes nothing.
        fs::write(&path, [0xff, 0xfe, b'\n']).unwrap();
        assert!(lookup.add_log_line(&campaign, item, "Kept.").is_none());
        assert!(
            lookup
                .error
                .as_deref()
                .is_some_and(|error| error.contains("NPCs/Hob.md"))
        );
        assert_eq!(fs::read(&path).unwrap(), [0xff, 0xfe, b'\n']);
        fs::remove_file(&path).unwrap();
        assert!(lookup.add_log_line(&campaign, item, "Kept.").is_none());
        assert!(
            lookup
                .error
                .as_deref()
                .is_some_and(|error| error.contains("NPCs/Hob.md"))
        );
        assert!(!path.exists());
        assert_eq!(lookup.held.log_fields[&key].field.words, "Kept.");

        // A done scene's words fill only an empty field: words the DM typed stay, and nothing
        // selects them. Clearing Lookup's search keeps them too.
        lookup.open_log(campaign.id, hob, "Hob", "the ropes");
        assert_eq!(lookup.held.log_fields[&key].field.words, "Kept.");
        lookup.clear();
        assert_eq!(lookup.held.log_fields[&key].field.words, "Kept.");
        // The app gives the reader the session being played again on each frame.
        lookup.played = Some("[[Session 1]]".into());
        // Each field keeps its own request to select its words.
        lookup.open_log(campaign.id, oren, "Oren", "paid the toll");
        assert!(!lookup.held.log_fields[&key].select);
        assert!(lookup.held.log_fields[&(campaign.id, oren)].select);

        // Typed Log words are unsaved work: the campaign switch's guard and the close warning
        // count them, by the entry's name. An empty field holds nothing to lose.
        assert!(lookup.has_unsaved_edits());
        assert!(
            lookup
                .unsaved_edits()
                .iter()
                .any(|(id, name)| *id == hob && name == "Hob")
        );
        let mut empty = reader();
        empty.open_log(campaign.id, oren, "Oren", "");
        assert!(!empty.has_unsaved_edits() && empty.unsaved_edits().is_empty());

        // A copied note in another campaign has the same ID. Its reader shows no field with
        // this campaign's words, so Enter there cannot write them into the copy.
        let other_dir = tempfile::tempdir().unwrap();
        let other = sample_campaign(other_dir.path());
        fs::create_dir_all(other_dir.path().join("NPCs")).unwrap();
        fs::write(other_dir.path().join("NPCs/Hob.md"), &edited).unwrap();
        let index = ContentIndex::load(&[], Some(&other)).unwrap();
        let copy = &index.items[index.position(hob).unwrap()];
        assert!(
            lookup.log_view(copy, &index, &other).is_none(),
            "another campaign's reader shows this campaign's typed words"
        );
        assert!(!lookup.held.log_fields.contains_key(&(other.id, hob)));

        // Every draft that the guards count has a field in view. A renamed played session
        // does not hide typed words. The session is part of the stamp, not the field’s key.
        fs::write(&path, &edited).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(hob).unwrap()];
        lookup.played = Some("[[Renamed Session]]".into());
        assert!(lookup.has_unsaved_edits());
        assert!(
            lookup
                .log_view(item, &index, &campaign)
                .is_some_and(|field| field.name == "Log line for Hob" && field.words == "Kept."),
            "the guarded words have a field after the session is renamed"
        );

        // Round 29 P-1 review: the same entry open in World's page and in Lookup, each with its
        // own Log draft. Typing, Add and Cancel change only the chosen draft.
        {
            let mut page = Reader {
                played: Some("[[Session 1]]".into()),
                ..Default::default()
            };
            let mut compact = Reader {
                played: Some("[[Session 1]]".into()),
                compact: true,
                ..Default::default()
            };
            page.open_log(campaign.id, hob, "Hob", "");
            compact.open_log(campaign.id, hob, "Hob", "");
            let words = |page: &Reader, compact: &Reader| {
                [page, compact].map(|reader| {
                    reader
                        .held
                        .log_fields
                        .get(&key)
                        .map(|open| open.field.words.clone())
                })
            };
            compact.set_log_words(campaign.id, hob, "Paid the ferryman.");
            assert_eq!(
                words(&page, &compact),
                [Some(String::new()), Some("Paid the ferryman.".into())],
                "typing changes Lookup's draft only"
            );
            page.set_log_words(campaign.id, hob, "Lost the map.");
            let _ = compact.log_enter(item, &campaign);
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                text.contains("Paid the ferryman.") && !text.contains("Lost the map."),
                "Lookup's Add writes Lookup's words only: {text}"
            );
            assert_eq!(
                words(&page, &compact),
                [Some("Lost the map.".into()), None],
                "Add closes Lookup's draft only"
            );
            page.discard_log(campaign.id, hob, "Lost the map.");
            assert_eq!(
                words(&page, &compact),
                [None, None],
                "Discard closes the page's draft"
            );
            assert!(!fs::read_to_string(&path).unwrap().contains("Lost the map."));
        }

        // An entry that is gone: its draft waits for no guard, and the pane's footer says the
        // words, so nothing is lost without a word.
        let hob_text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(index.position(hob).is_none());
        lookup.forget_gone_log_lines(&index);
        assert!(lookup.unsaved_edits().iter().all(|(id, _)| *id != hob));
        let item = &index.items[index.position(oren).unwrap()];
        let _ = item;
        let notices: Vec<_> = lookup
            .gone_logs(campaign.id)
            .map(edit::gone_words)
            .collect();
        assert!(
            notices.contains(
                &"\u{201c}Hob\u{201d} was deleted. The Log line was not added: \u{201c}Kept.\u{201d}"
                    .to_owned()
            ),
            "{notices:?}"
        );
        // The notice stays through Clear, opening another entry, and Copy.
        lookup.clear();
        let notices = |lookup: &mut Reader| lookup.gone_logs(campaign.id).count();
        assert_eq!(notices(&mut lookup), 1);
        // The entry comes back with its ID, the DM types again, and it goes again: both lost
        // drafts keep their notice (Astra's review of PR 287).
        fs::write(&path, &hob_text).unwrap();
        let again = ContentIndex::load(&[], Some(&campaign)).unwrap();
        lookup.forget_gone_log_lines(&again);
        lookup.open_log(campaign.id, hob, "Hob", "");
        // The words keep every byte the DM typed, for Copy text (review round 1 of PR 287).
        let again = "  \"Again.\"\nsecond line\n  ";
        lookup.held.log_fields.get_mut(&key).unwrap().field.words = again.into();
        fs::remove_file(&path).unwrap();
        lookup.forget_gone_log_lines(&ContentIndex::load(&[], Some(&campaign)).unwrap());
        assert_eq!(notices(&mut lookup), 2);
        let gone: Vec<_> = lookup.gone_logs(campaign.id).cloned().collect();
        assert!(gone.iter().any(|gone| gone.words == again), "{gone:?}");
        // A notice belongs to its campaign: another campaign's footer does not show it.
        let other = Campaign {
            id: Uuid::new_v4(),
            ..campaign.clone()
        };
        assert!(lookup.gone_logs(other.id).next().is_none());
        let first = gone.iter().find(|gone| gone.words == "Kept.").unwrap().id;
        let (_, copied) = lookup.footer_press(
            design::outcome::Press {
                id: FooterAct::GoneCopy(first),
                ticket: None,
            },
            None,
            &campaign,
            None,
        );
        assert!(matches!(copied, Some(model::Effect::Copy(words)) if words == "Kept."));
        assert_eq!(notices(&mut lookup), 2, "Copy leaves both drafts in view");
        // Its close icon ends it, and keeps its words for `Undo dismiss` (ruling R3).
        let _ = lookup.footer_press(
            design::outcome::Press {
                id: FooterAct::GoneDismiss(first),
                ticket: None,
            },
            None,
            &campaign,
            None,
        );
        assert_eq!(notices(&mut lookup), 1);
        assert!(
            !lookup.held.dismissed.is_empty(),
            "R3: the dismissed words keep an Undo"
        );

        // Oren's saved status is still available for Copy without keeping a lock on
        // the campaign when the note itself is gone on restart.
        fs::remove_file(dir.path().join("NPCs/Oren.md")).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        drafts.restart();
        let mut reopened = reader();
        reopened.recover(
            &mut drafts,
            splat_content::recovery::Kind::LOOKUP_READER,
            &campaign,
            Some(&index),
        );
        reopened.forget_gone_log_lines(&index);
        assert!(!reopened.has_unsaved_edits());
        assert!(reopened.gone_logs(campaign.id).any(|gone| {
            gone.field == GoneField::Status && gone.name == "Oren" && gone.words == "on the run"
        }));
    }

    #[test]
    fn an_add_to_fight_refusal_belongs_to_its_campaign_and_run() {
        let (campaign, run, entry) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut reader = Reader {
            run_owner: Some((campaign, run)),
            error: Some("An older action's error.".into()),
            ..Default::default()
        };
        reader.refuse(entry, "This encounter has ended.".into(), None);
        assert_eq!(
            reader.refusal_for(entry, None),
            Some("This encounter has ended.")
        );
        // Another entry has none; the refusal waits for its own.
        assert_eq!(reader.refusal_for(Uuid::new_v4(), None), None);
        // A successful retry ends it, and no other error.
        reader.added_to_fight(entry);
        assert_eq!(reader.refusal_for(entry, None), None, "retry");
        assert_eq!(reader.error.as_deref(), Some("An older action's error."));
        // Another campaign, or no run, ends it for good: coming back does not bring it back.
        for owner in [
            Some((Uuid::new_v4(), run)),
            Some((campaign, Uuid::new_v4())),
            None,
        ] {
            reader.run_owner = Some((campaign, run));
            reader.refuse(entry, "This encounter has ended.".into(), None);
            reader.run_owner = owner;
            assert_eq!(reader.refusal_for(entry, None), None, "{owner:?}");
            reader.run_owner = Some((campaign, run));
            assert_eq!(reader.refusal_for(entry, None), None, "back {owner:?}");
        }
        assert_eq!(reader.error.as_deref(), Some("An older action's error."));
    }

    #[test]
    fn title_line_actions_keep_their_words_beside_or_under_the_title() {
        // Edit, Start fight and Add to Log with their words (round 27 FC4, FJ3, FM5, FF5).
        let widths = [60.0, 100.0, 108.0];
        let title = 150.0;
        let all = 60.0 + 100.0 + 108.0 + 2.0 * design::XS;
        let fits = title + design::L - design::S + all;
        // All of them fit after the title: they share its line.
        assert_eq!(title_line_rows(fits, fits, title, &widths), None);
        // One pixel short: all of them move together under the title, none goes away, in one
        // row while the line holds them.
        assert_eq!(
            title_line_rows(fits - 1.0, fits - 1.0, title, &widths),
            Some(vec![0, 0, 0])
        );
        // A line too narrow for all three takes as many as fit, in order, on more rows.
        let two = 60.0 + design::XS + 100.0;
        assert_eq!(
            title_line_rows(two, two, title, &widths),
            Some(vec![0, 0, 1])
        );
        assert_eq!(
            title_line_rows(two - 1.0, two - 1.0, title, &widths),
            Some(vec![0, 1, 2])
        );
        // A long title alone sends them under it, with room to spare under the title.
        assert_eq!(
            title_line_rows(600.0, 600.0, 600.0, &widths),
            Some(vec![0, 0, 0])
        );
        // No actions: nothing to place.
        assert_eq!(title_line_rows(10.0, 10.0, 600.0, &[]), None);
    }

    #[test]
    fn groups_save_as_a_list_and_an_empty_list_leaves_no_property() {
        let before = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: world\nsplat_name: Zarel\nsplat_type: npc\n---\n\n# Zarel\n\nKeep this.\n";
        let groups = Value::Sequence(vec!["[[Arena Guild]]".into(), "[[Verori]]".into()]);
        let joined = fields::patch(before, "part_of", groups).unwrap();
        let entry = Entry::parse("Zarel.md", &joined).unwrap();
        let names: Vec<_> = part_of(&entry)
            .into_iter()
            .map(|group| link_name(group, "Group"))
            .collect();
        assert_eq!(names, ["Arena Guild", "Verori"]);
        assert!(joined.ends_with("# Zarel\n\nKeep this.\n"));
        let left = fields::patch(&joined, "part_of", Value::Sequence(Vec::new())).unwrap();
        assert_eq!(left, before);

        let commented = before.replace("\n---\n", "\nsplat_allies:\n- '[[Ford]]'\n- '[[Port]]'\n# Keep this note about rivals.\nsplat_rivals: ['[[Gate]]']\n---\n");
        let reduced = fields::patch(
            &commented,
            "allies",
            Value::Sequence(vec!["[[Ford]]".into()]),
        )
        .unwrap();
        assert_eq!(reduced, commented.replace("- '[[Port]]'\n", ""));

        // Every list editor preserves comments and aliases on the values that stay.
        for (key, flat, first, second) in [
            (
                "participants",
                "splat_participants",
                "[[Mara|the fox]]",
                "[[Finn]]",
            ),
            (
                "relationships",
                "splat_relationships",
                "Owes [[Mara]]",
                "Knows [[Finn]]",
            ),
            ("aliases", "aliases", "The Fox", "Zarel, the red"),
            ("aliases", "alias", "The Fox", "Zarel, the red"),
            ("tags", "tags", "harbor", "guild"),
            ("tags", "tag", "harbor", "guild"),
        ] {
            let with = |raw: &str| {
                before.replace(
                    "splat_type: npc",
                    &format!("splat_type: npc\n{flat}: {raw}"),
                )
            };
            let original = with(&format!("['{first}'] # keep this"));
            if key == "aliases" {
                for input in [&original, &with(&format!("'{first}' # keep this"))] {
                    let renamed = fields::keep_alias(input, second).unwrap();
                    assert!(renamed.contains("'The Fox'") && renamed.contains("# keep this"));
                    assert_eq!(
                        aliases(&Entry::parse("Zarel.md", &renamed).unwrap()),
                        [first, second]
                    );
                    assert_eq!(fields::keep_alias(&renamed, first).unwrap(), renamed);
                }
                assert!(fields::keep_alias(&with("[17]"), second).is_err());
            }
            let updated = fields::patch(
                &original,
                key,
                Value::Sequence(vec![first.into(), second.into()]),
            )
            .unwrap();
            assert!(
                updated.contains(&format!("{flat}: ['{first}',")),
                "{updated}"
            );
            assert!(updated.contains("] # keep this\n"), "{updated}");
            assert!(updated.contains(second), "{updated}");
            assert_eq!(
                fields::patch(&updated, key, Value::Sequence(vec![])).unwrap(),
                before
            );

            let malformed = with("[17]");
            assert!(fields::patch(&malformed, key, Value::Sequence(vec![first.into()])).is_err());
            let other = fields::patch(&malformed, "occupation", "Sailor".into()).unwrap();
            assert_eq!(
                other,
                malformed.replace("\n---\n", "\nsplat_occupation: Sailor\n---\n")
            );
        }
    }

    #[test]
    fn dates_count_back_from_day_one_and_say_a_span_once() {
        assert_eq!(ago("About 2 years ago"), Some(2 * 12 * 30 * 24 * 60));
        assert_eq!(ago("a year ago"), ago("1 year ago"));
        assert_eq!(ago("long ago"), None);
        assert_eq!(ago("2 years"), None);
        let event = |dates: &str| {
            Entry::parse(
                "Event.md",
                &format!("---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: world\nsplat_name: Event\nsplat_type: event\n{dates}\n---\n"),
            )
            .unwrap()
        };
        assert_eq!(
            date_words(&event(
                "splat_when: 70 years ago\nsplat_until: 45 years ago"
            ))
            .as_deref(),
            Some("70 to 45 years ago")
        );
        assert_eq!(
            date_words(&event("splat_when: 2 years ago\nsplat_until: 6 months ago")).as_deref(),
            Some("2 years ago to 6 months ago")
        );
        assert_eq!(date_words(&event("splat_status: done")), None);
        assert_eq!(
            when(&event("splat_when: '  '\nsplat_until: 5 years ago")),
            None
        );
        assert_eq!(until(&event("splat_until: ''")), None);
        assert!(
            date_warning(&event("splat_until: 1 year ago"))
                .unwrap_or_default()
                .contains("Add When")
        );
        assert!(
            date_warning(&event(
                "splat_when: 10 years ago\nsplat_until: 12 years ago"
            ))
            .unwrap_or_default()
            .contains("earlier")
        );
        assert_eq!(
            date_warning(&event("splat_when: after dusk\nsplat_until: dawn")),
            None
        );
        // Most entries of a type decide its folder. Of two equal folders, the first by name.
        let entries = [
            ("Places/A.md", "location"),
            ("Places/B.md", "location"),
            ("Old/C.md", "location"),
            ("Zed/D.md", "team"),
            ("Alpha/E.md", "team"),
            ("F.md", "lore"),
        ];
        let folder = |kind| {
            common_folder(
                entries
                    .iter()
                    .map(|&(path, kind)| (path, WorldType::from_words(kind))),
                &WorldType::from_words(kind),
            )
        };
        assert_eq!(folder("location").as_deref(), Some("Places"));
        assert_eq!(folder("team").as_deref(), Some("Alpha"));
        assert_eq!(folder("lore").as_deref(), Some(""));
        assert_eq!(folder("npc"), None);
        assert_eq!(type_group(&WorldType::from_words("lore")), "Lore");
        assert_eq!(type_group(&WorldType::from_words("company")), "Companies");
    }

    #[test]
    fn obsidian_paths_encode_query_characters_spaces_and_unicode() {
        assert_eq!(
            design::outcome::obsidian_url(Path::new("/vault/A & B/#é?.md")),
            "obsidian://open?path=/vault/A%20%26%20B/%23%C3%A9%3F.md"
        );
    }

    #[test]
    fn making_an_npc_links_its_creature_and_keeps_that_creatures_file() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = sample_campaign(dir.path());
        let mut entry = note_entry("Creatures/Varra.md", "Varra", "A captain.".into());
        entry.kind = "creature".into();
        let before = crate::note_draft::WRITES.get();
        let made = make_npc_note(&campaign, &entry).unwrap();
        let id = made.id;
        let text = fs::read_to_string(dir.path().join("NPCs/Varra.md")).unwrap();
        let npc = Entry::parse("NPCs/Varra.md", &text).unwrap();
        assert_eq!(npc.id, id);
        assert_eq!(creature(&npc), Some(Reference::Id(entry.id)));
        assert!(
            crate::note_draft::WRITES.get() == before + 1 && made.text() == text,
            "one creation write owns the complete linked NPC"
        );
        assert!(
            make_npc_note(&campaign, &entry).is_err(),
            "another NPC cannot take the same path"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("NPCs/Varra.md")).unwrap(),
            text
        );
        let path = dir.path().join(&made.relative);
        let outside = format!("{text}From Obsidian.\n");
        fs::write(&path, &outside).unwrap();
        assert!(
            unmake(&campaign, &made, &texts::Texts::new()).is_err()
                && fs::read_to_string(&path).unwrap() == outside,
            "an outside edit keeps the whole NPC"
        );
    }
}

#[cfg(test)]
mod first_image_tests {
    /// The portrait's image: the first one the reader shows, so not one in a comment or in
    /// code, in both forms of an image (PR 1179 review).
    #[test]
    fn the_first_image_shown() {
        let shown = "`![[code.png]]`\n\n![Ana](ana.png)\n\n![[later.png]]\n";
        assert_eq!(super::first_image(shown).as_deref(), Some("ana.png"));
        let commented = format!("%% ![[old.png]] %%\n\n{shown}");
        assert_eq!(super::first_image(&commented).as_deref(), Some("ana.png"));
        assert_eq!(
            super::first_image("![[a map.png|200]] ![x](https://a/b.png)").as_deref(),
            Some("a map.png")
        );
        assert_eq!(super::first_image("![x](https://a/b.png)"), None);
    }
}
