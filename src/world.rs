//! Plain notes and typed entries in the campaign's World share one text editor.
#[path = "world/attach.rs"]
pub mod attach;
#[path = "world/canvas.rs"]
pub mod canvas;
#[path = "world/checks.rs"]
pub mod checks;
#[path = "world/creation.rs"]
mod creation;
pub use creation::*;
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
#[path = "world/lines.rs"]
pub mod lines;
#[path = "world/passage.rs"]
pub mod passage;
pub use crate::stamp::Stamp;
pub use passage::Passage;
#[path = "world/properties.rs"]
pub mod properties;
#[path = "world/reader.rs"]
pub mod reader;
pub use crate::link_rename::{relink, rename_links_with};
pub use reader::*;
#[path = "world/related.rs"]
pub mod related;
#[path = "world/repair.rs"]
pub mod repair;
#[path = "world/sections.rs"]
mod sections;
#[path = "world/stories.rs"]
pub mod stories;
#[path = "world/suggestions.rs"]
mod suggestions;
pub(crate) use suggestions::FieldUses;
pub use suggestions::{SavedValues, Suggestions};
#[path = "world/texts.rs"]
pub mod texts;

use crate::{
    content_workspace::{DuplicateCopy, EntryRef, patch_fields},
    design::{self, reader as style},
    library::note_path,
    lookup::{ContentIndex, Item},
    markdown_view::{FILE_LINK, NOTE_LINK},
    persistence::{Campaign, Module},
    roster::{GroupMember, RunGroup},
    session_notes as sessions,
};
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use serde_yaml_ng::{Mapping, Value};
use splat::character::stable_id;
use splat::content::links::with_edits;
use splat::content::{
    Entry, Reference, art::FORMATS, hidden, overrides::Overrides, resource_key,
    written::Written as Read,
};
use splat_campaign::file_batch as batch;
use splat_campaign::timeline;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    hash::Hash,
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

pub const NOTE_KIND: &str = "world_note";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    World,
    Session,
    Transcript,
}

#[derive(Debug)]
pub struct PlainNote {
    pub path: String,
    pub name: String,
    pub role: Role,
    pub body: String,
    pub(crate) source_text: u64,
    pub(crate) session_front: Option<u64>,
    /// The properties of a session note that hold a link.
    pub(crate) session_links: Option<String>,
    pub(crate) properties: Option<Arc<properties::Cached>>,
}

#[derive(Default)]
pub struct Scan {
    pub notes: Vec<PlainNote>,
    pub images: Images,
}

#[derive(Clone, Debug, Default)]
pub struct Images {
    vault_prefix: Option<String>,
    exact: HashMap<String, PathBuf>,
    tails: HashMap<String, Vec<PathBuf>>,
    outside: std::collections::HashSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImageFound<'a> {
    Found(&'a Path),
    Several(String),
    Outside(String),
    Missing,
}

/// A path, and the same path without each of its folders in turn.
fn tails(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| Some(path.split_once('/')?.1))
}

impl Images {
    pub fn add(&mut self, path: &str, file: PathBuf) {
        let path = path.replace('\\', "/");
        self.add_tails(&path, &file);
        self.exact.insert(path, file);
    }

    fn add_tails(&mut self, path: &str, file: &Path) {
        for tail in tails(&path.to_lowercase()) {
            let files = self.tails.entry(tail.to_owned()).or_default();
            files.push(file.to_path_buf());
        }
    }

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
        let name = wanted.rsplit('/').next().unwrap_or(wanted);
        match self.tails.get(&wanted.to_lowercase()).map(Vec::as_slice) {
            Some([file]) => ImageFound::Found(file),
            Some([_, _, ..]) => ImageFound::Several(name.to_owned()),
            _ if self.outside.contains(&name.to_lowercase()) => {
                ImageFound::Outside(name.to_owned())
            }
            _ => ImageFound::Missing,
        }
    }

    pub fn remove(&mut self, path: &str) {
        let path = path.replace('\\', "/");
        let Some(file) = self.exact.remove(&path) else {
            return;
        };
        for tail in tails(&path.to_lowercase()) {
            if let Some(files) = self.tails.get_mut(tail) {
                files.retain(|other| *other != file);
            }
        }
    }

    pub fn add_outside(&mut self, name: &str) {
        self.outside.insert(name.to_lowercase());
    }
}

pub fn is_image(target: &str) -> bool {
    let file = target.rsplit('/').next().unwrap_or(target).to_lowercase();
    FORMATS
        .iter()
        .any(|extension| file.ends_with(&format!(".{extension}")))
}

pub fn image_words(found: &ImageFound, target: &str, name: impl Fn(&str) -> String) -> String {
    match found {
        ImageFound::Several(file) => format!(
            "(Several images are named {}. Write the folder in the link.)",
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
        if hidden(&at) || fs::symlink_metadata(&at).is_ok_and(|meta| !meta.is_dir()) {
            return false;
        }
    }
    true
}

fn walk(root: &Path, files: &mut Vec<PathBuf>) {
    let _ = splat::content::walk_files(root, &mut |file| files.extend(file));
}

/// Whether the note is a file of Splat's own, such as an entry or the timeline.
pub fn is_own_file(front: &str) -> bool {
    let own = [
        "splat_",
        "timeline_version:",
        "trackers_version:",
        crate::sheet_writer::KEY,
    ];
    front
        .lines()
        .any(|line| own.iter().any(|name| line.starts_with(name)))
}

fn session_subfolder(name: &std::ffi::OsStr) -> bool {
    name == sessions::TEMPLATES || name == sessions::RECORDINGS
}

fn role_of(relative: &str, front: Option<&str>, inside_sessions: Option<&Path>) -> Option<Role> {
    let has = |name: &str| front.is_some_and(|front| front.lines().any(|l| l.starts_with(name)));
    if front.is_some_and(is_own_file)
        || splat_campaign::trackers::ledger::is_ledger(relative, front)
    {
        return None;
    }
    if has("session_id:")
        || front.is_some_and(|yaml| {
            yaml.contains("session_id") && sessions::parse_note(Path::new(""), yaml).is_some()
        })
    {
        return Some(Role::Session);
    }
    if let Some(inside) = inside_sessions
        && let Some(Component::Normal(first)) = inside.components().next()
        && session_subfolder(first)
    {
        return None;
    }
    Some(Role::World)
}

fn transcript_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if let Some(stem) = name.strip_suffix(".marked.md") {
        return Some(format!("{stem}, transcript"));
    }
    let stem = name.strip_suffix(".transcript.md")?;
    (!path.with_file_name(format!("{stem}.marked.md")).exists())
        .then(|| format!("{stem}, transcript"))
}

fn timeline_name(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(timeline::FILE))
}

fn timeline_at(path: &Path, sessions_folder: &Path) -> bool {
    path.parent() == Some(sessions_folder) && timeline_name(path)
}

/// The path, the name and the role of a plain note in the index. `None`: the index has no such
/// file.
pub(crate) fn plain_name(
    root: &Path,
    sessions_folder: &Path,
    path: &Path,
    front: Option<&str>,
) -> Option<(String, String, Role)> {
    if timeline_at(path, sessions_folder) {
        return None;
    }
    let relative = indexed_path(root, path);
    if path.starts_with(sessions_folder.join(sessions::RECORDINGS)) {
        return Some((relative, transcript_name(path)?, Role::Transcript));
    }
    let role = role_of(&relative, front, path.strip_prefix(sessions_folder).ok())?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    Some((relative, name.into_owned(), role))
}

pub(crate) fn plain_note(
    root: &Path,
    sessions_folder: &Path,
    path: &Path,
    before: Option<&ContentIndex>,
    read: impl FnOnce() -> Option<String>,
) -> Option<PlainNote> {
    if !splat::content::is_note_file(path) {
        return None;
    }
    let text = read()?;
    let source_text = crate::lookup::text_hash(&text);
    let text = splat_content::normalise_line_endings(text.trim_start_matches('\u{feff}'));
    let (front, body) =
        sessions::split_note(&text).map_or((None, text.as_ref()), |(f, b)| (Some(f), b));
    let (path, name, role) = plain_name(root, sessions_folder, path, front)?;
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
        session_links: front
            .filter(|front| role == Role::Session && front.contains("[["))
            .map(|front| crate::link_rename::names_as_read(front).to_lowercase()),
        properties,
    })
}

pub fn indexed_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
pub fn scan(root: &Path, sessions_folder: &Path) -> Scan {
    let campaign = Campaign::local(Uuid::nil(), "", root);
    scan_after(&campaign, sessions_folder, &Default::default(), None)
}

pub fn scan_after(
    campaign: &Campaign,
    sessions_folder: &Path,
    other_campaigns: &splat::content::OtherCampaigns,
    before: Option<&ContentIndex>,
) -> Scan {
    let root = &campaign.path;
    let mut scan = Scan::default();
    scan.images.vault_prefix = attach::vault_prefix(root);
    let mut files = Vec::new();
    walk(root, &mut files);
    if !sessions_folder.starts_with(root) {
        let mut folders = sessions::CampaignFolders::new(Some(campaign.files_in(sessions_folder)));
        let _ = splat::content::walk_files(sessions_folder, &mut |file| {
            if let Ok(path) = file
                && folders.check_note(&path).is_ok()
            {
                files.push(path);
            }
        });
    }
    if let Some(folder) = attach::vault_attachments(root)
        && let Ok(entries) = fs::read_dir(folder)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_image(&name) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
                scan.images.add_outside(&name);
            }
        }
    }
    for path in files {
        if path
            .strip_prefix(root)
            .is_ok_and(|relative| other_campaigns.contains(relative))
        {
            continue;
        }
        if is_image(&path.to_string_lossy()) {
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

pub(crate) fn tracked(path: &Path) -> bool {
    splat::content::is_note_file(path)
        || path.extension().is_some_and(|e| {
            e == "json" || FORMATS.contains(&e.to_string_lossy().to_lowercase().as_str())
        })
}

pub fn stamps(root: &Path, into: &mut HashMap<PathBuf, Stamp>) {
    let mut files = Vec::new();
    walk(root, &mut files);
    for path in files {
        if tracked(&path)
            && let Some(stamp) = Stamp::at(&path)
        {
            into.insert(path, stamp);
        }
    }
}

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
        copy: false,
    })
}

/// The links that a reader draws: the place, whether it is an embed, and the target.
pub fn visible_links(text: &str) -> impl Iterator<Item = (usize, bool, String)> + '_ {
    let read = text.contains("[[").then(|| Read::of_body(text));
    let drawn = read.into_iter().flat_map(|read| {
        let links = read.shown().filter(|link| link.drawn);
        links.collect::<Vec<_>>()
    });
    drawn.map(|link| {
        let target = link.inside.target.trim().to_owned();
        (link.at.start - usize::from(link.embed), link.embed, target)
    })
}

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

pub fn first_image(body: &str) -> Option<String> {
    let comments = crate::note_editor::comments::Commented::of(body);
    let mut images = crate::note_editor::parse(body).filter_map(|(event, range)| match event {
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            ..
        }) if !comments.holds(range.start) => Some((link_type, dest_url.to_string())),
        _ => None,
    });
    images.find_map(|(kind, target)| {
        let target = match kind {
            LinkType::WikiLink { .. } => target,
            _ if target.contains(':') => return None,
            _ => splat::content::links::percent_decoded(&target).unwrap_or(target),
        };
        is_image(&target).then_some(target)
    })
}

/// `first_image` of a note of the campaign. Most notes have none, and they cost no parse.
pub(crate) fn first_picture(body: &str) -> Option<String> {
    body.contains("![").then(|| first_image(body)).flatten()
}

/// The place of each link to a note that a reader does not hide, and the name in it.
pub fn links_in(body: &str) -> Vec<(usize, String)> {
    named_links(body, Read::of_body)
}

/// The same for a whole file, or for its properties with their `---` lines.
pub fn links_in_file(text: &str) -> Vec<(usize, String)> {
    named_links(text, Read::of_note)
}

fn named_links<'a>(words: &'a str, read: fn(&'a str) -> Read<'a>) -> Vec<(usize, String)> {
    if !words.contains("[[") {
        return Vec::new();
    }
    names_in(&read(words))
}

pub(crate) fn names_in(read: &Read<'_>) -> Vec<(usize, String)> {
    let names = read.shown().filter_map(|link| {
        let text = splat::content::links::LinkText::of(link.inside.target);
        let named = text.event().is_none() && !text.name.is_empty();
        named.then(|| (link.at.start, text.name.to_lowercase()))
    });
    names.collect()
}

pub(crate) fn redirect_links(text: &str, target_id: impl Fn(&str) -> Option<Uuid>) -> String {
    redirect_links_at(text, |_, target| target_id(target))
}

pub(crate) fn redirect_links_at(
    text: &str,
    mut target_id: impl FnMut(usize, &str) -> Option<Uuid>,
) -> String {
    let read = Read::of_body(text);
    let edits = read.shown().filter_map(|link| {
        let target = link.inside.target.trim();
        let (_, heading) = target.split_at(target.find('#').unwrap_or(target.len()));
        let id = target_id(link.at.start, target).filter(|_| !link.embed)?;
        let words = link.inside.label.unwrap_or(target);
        let own = link.inside.label.map(|_| link.inside.bar());
        let bar = own.unwrap_or_else(|| read.bar(link.at.start));
        Some((link.at, format!("[[{id}{heading}{bar}{words}]]")))
    });
    with_edits(text, &edits.collect::<Vec<_>>())
}

pub fn link_words(target: &str, names: &HashMap<String, String>) -> String {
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

pub(crate) fn plain_named_links(text: &str, names: &HashMap<String, String>) -> String {
    let links = each_link(text).into_iter();
    let edits = links.map(|(range, _, target, words)| {
        (range, words.unwrap_or_else(|| link_words(&target, names)))
    });
    with_edits(text, &edits.collect::<Vec<_>>())
}

fn before_delimiter_row(body: &str, at: usize) -> bool {
    let Some(end) = body[at..].find('\n') else {
        return false;
    };
    let next = body[at + end + 1..].split('\n').next().unwrap_or("").trim();
    lines::separator_row(next)
}

/// The text with each link as Markdown shows it: the name of its note, and its image or note.
pub fn with_named_links(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
    keep_embeds: bool,
) -> String {
    let (mut edits, mut tables) = (Vec::new(), 0_usize);
    for (event, source) in crate::note_editor::parse(body) {
        let Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. }) = event else {
            tables += usize::from(matches!(event, Event::Start(Tag::Table(_))));
            tables -= usize::from(matches!(event, Event::End(TagEnd::Table)));
            continue;
        };
        let LinkType::WikiLink { has_pothole } = link_type else {
            continue;
        };
        if has_pothole && tables == 0 && before_delimiter_row(body, source.end) {
            continue;
        }
        let Some((_, embed, target, words)) = each_link(&body[source.clone()]).into_iter().next()
        else {
            continue;
        };
        if keep_embeds && embed && !is_image(&target) {
            continue;
        }
        if embed && is_image(&target) {
            let escape = |c: char| c.is_ascii_punctuation().then_some('\\');
            let escaped = |c| escape(c).into_iter().chain([c]);
            let words = match images.find(&target) {
                ImageFound::Found(path) => format!("[image](<{FILE_LINK}{}>)", path.display()),
                found => image_words(&found, &target, |words| {
                    words.chars().flat_map(escaped).collect()
                }),
            };
            edits.push((source, words));
            continue;
        }
        let words = words.unwrap_or_else(|| link_words(&target, names));
        let shown = words.replace('[', "\\[").replace(']', "\\]");
        let target = target.replace(['<', '>'], "");
        edits.push((source, format!("[{shown}](<{NOTE_LINK}{target}>)")));
    }
    with_edits(body, &edits)
}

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

fn world_field<'a>(entry: &'a Entry, name: &str) -> Option<&'a Value> {
    let world = entry.fields.get("splat_world")?;
    match name {
        "tags" => entry.fields.get("tags").or_else(|| entry.fields.get("tag")),
        "aliases" => world.get(name).or_else(|| entry.fields.get("alias")),
        _ => world.get(name),
    }
}

pub fn reader_field<'a>(entry: &'a Entry, key: &str) -> Option<&'a Value> {
    world_field(entry, key).filter(|value| !empty_optional(value))
}

/// Whether the field is text that names no note, as `Delete and keep the names as text` leaves it. A
/// link, an id or a key is no text, and neither is the name, the path or an alias of a note, or a path
/// that starts with `./` or `../`.
fn only_text(entry: &Entry, key: &str, index: &ContentIndex) -> bool {
    let text = reader_field(entry, key).and_then(Value::as_str);
    text.map(str::trim).is_some_and(|text| {
        let exact = Uuid::try_parse(text).is_ok() || resource_key(text);
        let name = splat::content::links::fold(text.trim_end_matches(".md"));
        let path = splat::content::links::RelativePath::wiki(text).is_some();
        let note = |at: usize| index.items[at].is_private() || index.items[at].in_world();
        !exact && !path && !text.contains('[') && !index.named_items(&name).any(note)
    })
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

pub fn world_type(entry: &Entry) -> WorldType {
    WorldType::from_words(
        world_field(entry, "type")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )
}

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

fn fact_word(words: &str) -> Option<String> {
    let normal = WorldType::from_words(words);
    (!normal.is_none()).then(|| type_label(&normal))
}

/// The status as Splat shows it: `alive` in the file is `Alive` on every page.
pub fn status_words(entry: &Entry) -> String {
    crate::design::reader::human_label(status(entry).trim())
}

/// A name in a list or a link needs only the status that is unusual.
pub fn status_beside_name(entry: &Entry) -> String {
    let status = status_words(entry);
    if status == "Alive" && world_type(entry) == WorldType::NPC {
        return String::new();
    }
    status
}

pub fn status(entry: &Entry) -> &str {
    world_field(entry, "status")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub use splat::content::formats::aliases;

pub fn when(entry: &Entry) -> Option<&str> {
    reader_field(entry, "when")?.as_str()
}

fn until(entry: &Entry) -> Option<&str> {
    reader_field(entry, "until")?.as_str()
}

pub fn ago(date: &str) -> Option<u64> {
    let date = date.trim().to_lowercase();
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

pub fn date_words(entry: &Entry) -> Option<String> {
    let when = when(entry)?.trim();
    let Some(until) = until(entry).map(str::trim) else {
        return Some(when.to_owned());
    };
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

/// A World note joins the roster through its stat block. Keep its name, aliases,
/// identity and links. Its own words, tags and dates do not appear on the roster.
pub fn same_roster_fields(before: &Entry, after: &Entry) -> bool {
    fn fields(entry: &Entry) -> Option<Mapping> {
        if !matches!(entry.kind.as_str(), "world" | NOTE_KIND)
            || !entry.flags.is_empty()
            || !entry.inventory.is_empty()
        {
            return None;
        }
        let mut fields = (*entry.fields).clone();
        fields.remove("tag");
        fields.remove("tags");
        if entry.kind == "world" {
            let world = fields.get_mut("splat_world")?.as_mapping_mut()?;
            for key in ["status", "when", "until"] {
                world.remove(key);
            }
            if !world.contains_key("creature") {
                world.remove("type");
            }
        }
        Some(fields)
    }
    before.kind == after.kind
        && fields(before)
            .zip(fields(after))
            .is_some_and(|(a, b)| a == b)
}

pub fn fights(entry: &Entry) -> bool {
    world_type(entry)
        .definition()
        .is_some_and(|definition| definition.suggests("creature"))
        || world_field(entry, "creature").is_some_and(|v| !v.is_null())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFight {
    pub name: String,
    pub creature: Option<Uuid>,
    pub npc: Option<Uuid>,
    pub count: u64,
}

impl StartFight {
    pub fn addition(&self, entry: Uuid) -> Option<AddToFight> {
        Some(AddToFight {
            entry,
            stat_block: self.creature?,
            npc: self.npc.is_some(),
        })
    }

    /// Why no fight can take the creature: several files have its id.
    pub fn refused(&self, index: &ContentIndex) -> Option<String> {
        index.one_file(self.creature?).err()
    }
}

pub fn is_world(item: &Item) -> bool {
    item.entry.kind == "world" || item.is_world_note()
}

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
                .map(|at| index.items[at].entry.id),
            npc: Some(entry.id),
            count: 1,
        });
    }
    (entry.kind == "creature"
        && index.usable_in_play(item)
        && crate::lookup::entry_origin(Some(entry), item.is_private())
            != crate::lookup::Origin::Sheet)
        .then(|| StartFight {
            name: entry.name.clone(),
            creature: Some(entry.id),
            npc: None,
            count: 1,
        })
}

pub fn link_name(value: &Value, fallback: &str) -> String {
    let link = value.as_str().or_else(|| value.get("link")?.as_str());
    let words = link.and_then(|link| link.trim_matches(['[', ']']).split('|').next_back());
    words.unwrap_or(fallback).to_owned()
}

pub(crate) fn creature(entry: &Entry) -> Option<Reference> {
    reference(world_field(entry, "creature")?)
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldDefinition {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub command: &'static str,
    pub prompt: &'static str,
    extra_fields: &'static [&'static str],
    default_status: Option<&'static str>,
    /// The usual words of its status, the most usual first.
    pub(crate) statuses: &'static [&'static str],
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
        $extra:expr, $status:expr, $statuses:expr, $sections:expr;)+) => {
        impl WorldType {
            $(pub const $id: Self = WorldDefinition::$id.kind();)+
        }
        impl WorldDefinition {
            $(pub const $id: Self = Self {
                key: $key, label: $label, description: $description,
                command: concat!("Create ", $label), prompt: $prompt,
                extra_fields: $extra, default_status: $status, statuses: $statuses,
                sections: $sections,
            };)+
        }
        pub const BUILTINS: &[WorldDefinition] = &[$(WorldDefinition::$id,)+];
    };
}

world_types! {
    NPC: "npc", "NPC", "A person you play", "NPC name",
        &["home", "creature", "occupation", "species", "pronouns", "disposition", "role"],
        Some("alive"), &["alive", "dead", "missing"], sections::NPC;
    LOCATION: "location", "location", "A place", "Location name",
        &["category", "controlled_by", "population", "government", "environment", "connected_locations"],
        None, &["standing", "ruined", "abandoned"], sections::LOCATION;
    ORGANIZATION: "organization", "organization", "A group or guild", "Organization name",
        &["home", "category", "leader", "disposition", "allies", "rivals", "territory"],
        None, &["active", "in hiding", "disbanded"], sections::ORGANIZATION;
    EVENT: "event", "event", "World history", "Event name",
        &["when", "until", "category", "participants", "caused_by", "related_storyline", "outcome"],
        None, &["planned", "under way", "over"], sections::EVENT;
    STORYLINE: "storyline", "storyline", "A lead or goal", "Storyline title",
        &["category", "priority", "quest_giver", "involved_parties", "relevant_locations",
          "parent_storyline", "reward"], Some("lead"), &stories::STAGES, stories::TEMPLATE;
}

impl WorldType {
    pub const NONE: Self = Self(std::borrow::Cow::Borrowed(""));

    pub fn definition(&self) -> Option<&'static WorldDefinition> {
        BUILTINS
            .iter()
            .find(|definition| definition.key == self.as_str())
    }

    pub fn has_starter_sections(&self, body: &str) -> bool {
        self.definition()
            .is_some_and(|kind| body.trim() == kind.sections.trim())
    }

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

    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }

    /// Why a note cannot keep this type: the check of the saved format.
    pub fn problem(&self) -> Option<String> {
        (!self.is_none() && !splat::content::formats::type_word(self.as_str())).then(|| {
            format!(
                "“{}” cannot be a type. Start with a letter. Use at most 40 letters, numbers, spaces, - or _.",
                self.as_str()
            )
        })
    }
}

pub fn type_group(kind: &WorldType) -> String {
    match kind.as_str() {
        "npc" => "NPCs".into(),
        "location" => "Locations".into(),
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

/// The icon of a type, where a note has no picture.
pub fn type_icon(kind: &WorldType) -> &'static str {
    use crate::design::icons;
    match kind.as_str() {
        "npc" => icons::PERSON,
        "location" => icons::PLACE,
        "event" => icons::TIMELINE,
        "storyline" => icons::CAMPAIGN,
        _ if is_group(kind) => icons::GROUP,
        _ => icons::DOCUMENT,
    }
}

pub fn uses_template(index: &ContentIndex, kind: &WorldType) -> bool {
    campaign_template(index, kind).is_some()
}

fn campaign_template<'a>(
    index: &'a ContentIndex,
    kind: &WorldType,
) -> Option<Result<&'a crate::note_template::Preview, &'a String>> {
    if kind.is_none() {
        return None;
    }
    if let Some(why) = &index.template_hints.folder_error {
        return Some(Err(why));
    }
    index
        .template_hints
        .previews
        .get(&template_name(kind))
        .map(Result::as_ref)
}

fn template_problem<'a>(index: &'a ContentIndex, kind: &WorldType) -> Option<&'a String> {
    match campaign_template(index, kind)? {
        Ok(preview) => preview.properties.as_ref().err(),
        Err(why) => Some(why),
    }
}

/// A template may change after the preview. Its next read can resolve this
/// refusal, but cannot resolve a problem with the name, place or write.
#[derive(Debug)]
pub enum CreateError {
    Template(WorldType, String),
    Other(String),
}

impl From<&str> for CreateError {
    fn from(why: &str) -> Self {
        Self::Other(why.to_owned())
    }
}

impl From<String> for CreateError {
    fn from(why: String) -> Self {
        Self::Other(why)
    }
}

impl From<CreateError> for String {
    fn from(error: CreateError) -> Self {
        match error {
            CreateError::Template(_, why) | CreateError::Other(why) => why,
        }
    }
}

impl CreateError {
    /// A template read can only answer a refusal for that type.
    pub fn follow(current: &mut Option<Self>, index: &ContentIndex) {
        if let Some(Self::Template(kind, why)) = current {
            match template_problem(index, kind) {
                Some(now) => why.clone_from(now),
                None => *current = None,
            }
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Template(_, why) | Self::Other(why) => why,
        }
    }
}

/// The name of the template for this type, in lower case.
pub(crate) fn template_name(kind: &WorldType) -> String {
    type_label(kind).to_ascii_lowercase()
}

/// The new notes of a type that this campaign has of its own start from the template `name`.
pub fn is_own_template(index: &ContentIndex, name: &str) -> bool {
    index.world_lists.own_template(name)
}

/// The campaign's own template for the type.
pub fn template_hint(index: &ContentIndex, kind: &WorldType) -> Option<String> {
    Some(campaign_template(index, kind)?.ok()?.hint.clone())
}

fn entry_fields(
    id: Uuid,
    name: &str,
    kind: &WorldType,
    existing: &properties::Properties,
) -> Vec<(&'static str, Option<Value>)> {
    let mut fields = vec![
        ("splat_schema", 2.into()),
        ("splat_id", id.to_string().into()),
        ("splat_kind", "world".into()),
        ("splat_name", name.into()),
        ("splat_type", kind.as_str().into()),
    ];
    if let Some(definition) = kind.definition() {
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
        .into_iter()
        .map(|(key, value)| (key, Some(value)))
        .collect()
}

fn typed_text(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    id: Uuid,
    name: &str,
    kind: &WorldType,
    has_details: bool,
) -> Result<String, CreateError> {
    use crate::note_template::{by_type, fill_world, note_from};
    let refused = |why| CreateError::Template(kind.clone(), why);
    let template = by_type(campaign, index, kind).map_err(refused)?;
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
    let mut filled = fill_world(
        template.body.map_err(refused)?,
        name,
        &campaign.name,
        &stamp,
    );
    let (front, body) = sessions::split_note(&filled).unwrap_or(("", &filled));
    let properties = properties::Properties::read(Some(front));
    let text = body.trim_start_matches(['\r', '\n']);
    if edit::editor_body(body, name).len() == text.len() {
        let at = front.len();
        filled.insert_str(at, &format!("# {name}\n\n"));
    }
    let fields = mapping(entry_fields(id, name, kind, &properties));
    note_from(&filled, &fields, &template.name).map_err(Into::into)
}

fn mapping(fields: Vec<(&'static str, Option<Value>)>) -> Mapping {
    let fields = fields.into_iter();
    fields
        .filter_map(|(key, value)| Some((key.into(), value?)))
        .collect()
}

fn frontmatter(id: Uuid, name: &str, kind: &WorldType) -> Result<String, String> {
    let fields = mapping(entry_fields(id, name, kind, &properties::Properties::None));
    let yaml = splat::content::yaml::words(&fields)?;
    Ok(format!("---\n{yaml}---\n"))
}

pub fn renamed_file(item: &Item, index: &ContentIndex) -> Option<String> {
    if item.entry.kind != "world" || index.duplicate_world.contains_key(&item.entry.path) {
        return None;
    }
    let stem = Path::new(&item.entry.path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    (stem != item.entry.name).then(|| stem.into_owned())
}

/// The words of the first fault of a note.
fn note_fault(at: usize, index: &ContentIndex) -> Option<String> {
    let item = &index.items[at];
    let entry = &item.entry;
    let tables = crate::roll_table::fault_count(&entry.body);
    if let Some(copies) = index.duplicate_copies(item) {
        Some(IdentityNoun::Note.warning(copies.len()))
    } else if !entry.flags.is_empty() {
        let count = entry.flags.len();
        Some(design::count(count, "value not read", "values not read"))
    } else if tables > 0 {
        Some(design::count(tables, "table fault", "table faults"))
    } else {
        broken_links(item, index).or_else(|| {
            let stem = renamed_file(item, index)?;
            Some(match index.shared_folder(at).is_some() {
                true => format!("File name differs · {stem}.md"),
                false => "File name differs".into(),
            })
        })
    }
}

/// The fault belongs to the note. Only the open menu needs the order of its group.
#[derive(Clone, Debug, Default)]
pub struct NoteFaults {
    faults: imbl::OrdMap<usize, String>,
    listed: std::sync::OnceLock<Arc<[usize]>>,
}

impl NoteFaults {
    pub fn of(index: &ContentIndex) -> Self {
        let notes = index.world_pages().iter().copied();
        let faults = notes.filter_map(|at| Some((at, note_fault(at, index)?)));
        Self {
            faults: faults.collect(),
            listed: Default::default(),
        }
    }

    pub(crate) fn changed(&mut self, at: usize, index: &ContentIndex, reordered: bool) {
        let fault = note_fault(at, index);
        if reordered || fault.is_some() != self.faults.contains_key(&at) {
            self.listed.take();
        }
        match fault {
            Some(fault) => self.faults.insert(at, fault),
            None => self.faults.remove(&at),
        };
    }

    pub fn of_note(&self, at: usize) -> Option<&str> {
        self.faults.get(&at).map(String::as_str)
    }

    pub fn count(&self) -> usize {
        self.faults.len()
    }
}

impl ContentIndex {
    pub fn notes_to_fix(&self) -> &[usize] {
        let faults = self.note_faults();
        faults.listed.get_or_init(|| {
            let groups = self.world_groups(self.world_pages().iter().copied());
            groups
                .into_values()
                .flatten()
                .filter_map(|(at, _)| faults.faults.contains_key(&at).then_some(at))
                .collect()
        })
    }
}

/// The link of a note that names no note, or more than one, and how many when there are more.
pub fn broken_links(item: &Item, index: &ContentIndex) -> Option<String> {
    let entry = &item.entry;
    let mut problems = Vec::new();
    let mut add = |words: String| problems.push(words);
    // Keep the count in view even when the list must cut a long field name.
    let matches = |label: &str, count: usize| format!("{count} matches · {label}");
    let ambiguous = |label: &str, value: &Value| match index.name_choice(value) {
        Some(crate::lookup::card::Destination::Several { files, .. }) => {
            Some(matches(label, files.len()))
        }
        _ => None,
    };
    if reader_field(entry, "in").is_some() && index.place_of(entry.id).is_none() {
        match index.place_choices(entry.id).len() {
            0 if only_text(entry, "in", index) => {}
            0 => add("Place not found".into()),
            count => add(matches("Place", count)),
        }
    }
    for (key, label) in [("home", "Home base"), ("creature", "Stat block")] {
        if let Some(value) = reader_field(entry, key)
            && index.world_target(entry, key).is_none()
        {
            add(ambiguous(label, value).unwrap_or_else(|| format!("{label} not found")));
        }
    }
    if index.in_place_loop(entry.id) {
        add("Place loop".into());
    }
    let (kind, found) = (world_type(entry), index.groups_of(entry));
    for (at, value) in link_values(entry, "part_of").iter().enumerate() {
        let target = match found.get(at) {
            Some((name, target)) if *name == link_name(value, "Group") => *target,
            _ => index.world_value_target(value),
        };
        if target.is_none() && !empty_optional(value) {
            add(ambiguous("Group", value).unwrap_or_else(|| "Group not found".into()));
        }
    }
    related::each_relationship(entry, index, |key, _, target| {
        if let Err(value) = target {
            let label = link_label(key, &kind);
            add(ambiguous(label, value).unwrap_or_else(|| format!("{label} link not found")));
        }
    });
    let count = problems.len();
    match count {
        0 | 1 => problems.pop(),
        _ => Some(design::count(
            count,
            "link needs fixing",
            "links need fixing",
        )),
    }
}

/// How many notes of each type each folder has.
#[derive(Clone, Default)]
pub(crate) struct TypeFolders(imbl::OrdMap<WorldType, FolderCounts>);

#[derive(Clone, Default)]
struct FolderCounts {
    by_name: imbl::OrdMap<String, usize>,
    by_count: imbl::OrdSet<(std::cmp::Reverse<usize>, String)>,
}

impl TypeFolders {
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &WorldType> {
        self.0.keys()
    }

    /// Whether a type appeared or disappeared.
    pub(crate) fn change(&mut self, path: &str, kind: WorldType, add: bool) -> bool {
        if kind.is_none() {
            return false;
        }
        use std::cmp::Reverse;
        let folder = path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder)
            .to_owned();
        let folders = self.0.entry(kind.clone()).or_default();
        let first = folders.by_name.is_empty();
        let old = folders.by_name.get(&folder).copied().unwrap_or_default();
        if old > 0 {
            folders.by_count.remove(&(Reverse(old), folder.clone()));
        }
        let new = if add { old + 1 } else { old - 1 };
        if new == 0 {
            folders.by_name.remove(&folder);
        } else {
            folders.by_name.insert(folder.clone(), new);
            folders.by_count.insert((Reverse(new), folder));
        }
        if folders.by_name.is_empty() {
            self.0.remove(&kind);
            return true;
        }
        first
    }

    /// The folder with the most notes of a type, the first by name when two are equal.
    pub(crate) fn preferred(&self, kind: &WorldType) -> Option<String> {
        let (_, folder) = self.0.get(kind)?.by_count.iter().next()?;
        Some(folder.clone())
    }
}

pub(crate) fn type_folders<'a>(entries: impl Iterator<Item = (&'a str, WorldType)>) -> TypeFolders {
    let mut types = TypeFolders::default();
    for (path, kind) in entries {
        types.change(path, kind, true);
    }
    types
}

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
    sessions_folder: impl FnOnce() -> Option<PathBuf>,
) -> Option<String> {
    let stem = relative.strip_suffix(".md").unwrap_or(relative);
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
    // Only these names need the current session folder. It can be above the campaign.
    let folder = (timeline_name(&path) || path.iter().any(session_subfolder))
        .then(|| sessions_folder().unwrap_or_else(|| campaign.path.join(sessions::DEFAULT_FOLDER)));
    let (timeline, inside) = match folder.as_deref() {
        Some(folder) => (timeline_at(&path, folder), path.strip_prefix(folder).ok()),
        None => (false, None),
    };
    (timeline
        || relative.eq_ignore_ascii_case(splat_campaign::trackers::ledger::FILE)
        || role_of(relative, None, inside).is_none())
    .then(|| format!("{relative} is reserved. Choose another name."))
}

pub fn new_entry_path(index: Option<&ContentIndex>, name: &str, kind: &WorldType) -> String {
    let folder = index
        .and_then(|index| index.type_folder(kind))
        .unwrap_or_else(|| default_folder(kind));
    path_in(&folder, name)
}

fn default_folder(kind: &WorldType) -> String {
    match kind.as_str() {
        "" => "Notes".into(),
        _ => sessions::file_safe(&type_group(kind)),
    }
}

pub fn new_body(name: &str) -> String {
    format!("# {name}\n")
}

/// A note with headings only, or with nothing.
pub fn has_no_words(body: &str) -> bool {
    body.lines().all(|line| {
        let words = line.trim_start_matches('#');
        line.trim().is_empty() || words.len() < line.len() && !words.starts_with(|c| c != ' ')
    })
}

fn plain_body(name: &str, details: &str) -> String {
    let mut text = new_body(name);
    if !details.is_empty() {
        text.push('\n');
        text.push_str(details);
    }
    text
}

fn is_unwritten(entry: &Entry) -> bool {
    let body = entry.body.trim();
    body.is_empty()
        || splat::content::links::after_title(body, &entry.name).is_some_and(|sections| {
            sections.is_empty() || world_type(entry).has_starter_sections(sections)
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeNote {
    pub id: Uuid,
    pub name: String,
    pub relative: String,
    act: batch::FileAct<Option<String>, String>,
}

impl MadeNote {
    pub fn text(&self) -> &str {
        &self.act.files()[0].after
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn create_made(
    campaign: &Campaign,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, String> {
    create_placed(campaign, None, None, name, kind, details).map_err(Into::into)
}

/// Check every created note before Undo changes its host or removes its placement.
pub fn made_unchanged(root: &Path, made: &MadeNote) -> Result<(), String> {
    if note_path(root, &made.relative)? != made.act.files()[0].path {
        return Err(batch::Refusal::Changed.words(Path::new(&made.relative)));
    }
    made.act.verify_undo()
}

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

fn removed_creation(path: &Path, removed: batch::Written) -> Result<(), UnmakeError> {
    match removed {
        Ok(()) => Ok(()),
        Err(reason) if matches!(reason, batch::Refusal::Changed) || reason.missing() => {
            Err(UnmakeError::Ended(reason.words(path)))
        }
        Err(reason) => Err(UnmakeError::Retry(reason.words(path))),
    }
}

/// Removes a note that a link made, while it is as Splat wrote it.
pub fn unmake(campaign: &Campaign, made: &MadeNote) -> Result<(), UnmakeError> {
    campaign
        .read_folder()
        .and_then(|folder| folder.other_campaigns.check_destination(&made.relative))
        .map_err(UnmakeError::Retry)?;
    let boards = crate::canvas::stamps(&campaign.path).map_err(UnmakeError::Retry)?;
    let entry = Entry::parse(&made.relative, made.text())
        .unwrap_or_else(|_| note_entry(&made.relative, &made.name, String::new()));
    let mut target = files::Target::for_links(&entry);
    target.id = made.id;
    crate::canvas::check_removal(&campaign.path, &target, &boards, None)
        .map_err(UnmakeError::Retry)?;
    let file = &made.act.files()[0];
    if note_path(&campaign.path, &made.relative).map_err(UnmakeError::Retry)? != file.path {
        let changed = batch::Refusal::Changed.words(Path::new(&made.relative));
        return Err(UnmakeError::Ended(changed));
    }
    removed_creation(
        &file.path,
        batch::remove_untouched_creation(&file.path, &batch::Print::of(file.after.as_bytes())),
    )
}

pub const EMPTY_ENTRY_NAME: &str = "Type a name first.";
const TAKEN_ENTRY_NAME: &str = " already exists. Change the name, then try again.";
const INVALID_ENTRY_PATH: &str =
    "Use a visible file name in the campaign. Check each folder and the name before .md.";

pub fn entry_name_error(why: &str) -> bool {
    matches!(why, EMPTY_ENTRY_NAME | INVALID_ENTRY_PATH) || occupied_entry(why).is_some()
}

pub fn occupied_entry(why: &str) -> Option<&str> {
    why.strip_suffix(TAKEN_ENTRY_NAME)
}

pub fn entry_path_problem(index: &ContentIndex, relative: &str) -> Option<String> {
    let campaign = index.campaign.as_ref()?;
    let folder = || index.timeline_folder.clone();
    if let Some(problem) = invalid_entry_path(relative, campaign, folder) {
        return Some(problem);
    }
    let unread = index.broken_paths.position(relative).is_some();
    if let Err(why) = index.other_campaigns.check_destination(relative) {
        return Some(why);
    }
    (unread || index.campaign_file(campaign.id, relative).is_some())
        .then(|| format!("{relative}{TAKEN_ENTRY_NAME}"))
}

pub fn npc_destination(index: &ContentIndex, name: &str) -> Result<String, String> {
    if name.trim().is_empty() {
        return Err(EMPTY_ENTRY_NAME.to_owned());
    }
    destination(index, name, &WorldType::NPC)
}

/// The file of a new note, or why there can be none.
pub fn destination(index: &ContentIndex, name: &str, kind: &WorldType) -> Result<String, String> {
    let relative = new_entry_path(Some(index), name, kind);
    if let Some(why) = kind
        .problem()
        .or_else(|| entry_path_problem(index, &relative))
    {
        return Err(why);
    }
    if let Some(why) = template_problem(index, kind) {
        return Err(why.clone());
    }
    Ok(relative)
}

/// A failed root read still permits explicit Create at a free path and
/// the placement of that note. Neither file may be in a nested campaign.
pub fn check_explicit_create((id, root): (Uuid, &Path), file: &str) -> Result<(), String> {
    let owners = splat::content::campaign_paths(root, id, file)?;
    if owners.contains(file) {
        owners.check_destination(file)?;
    }
    Ok(())
}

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
    if let Some(problem) = kind.problem() {
        return Err(problem);
    }
    let relative = new_entry_path(index, name, kind);
    let folder = || sessions::folder(campaign).ok();
    if let Some(problem) = invalid_entry_path(&relative, campaign, folder) {
        return Err(problem);
    }
    if note_path(&campaign.path, &relative)?.exists() {
        return Err(format!("{relative}{TAKEN_ENTRY_NAME}"));
    }
    let index = index.filter(|i| i.belongs_to(campaign));
    if let Some(index) = index {
        index.other_campaigns.check_destination(&relative)?;
        // Check for a newly synced campaign in a subfolder. A failed read of
        // the open root still allows an explicit Create at a free path.
        for folder in Path::new(&relative).ancestors().skip(1) {
            if folder.as_os_str().is_empty() {
                break;
            }
            let file = campaign.path.join(folder).join("Campaign.md");
            if Stamp::at(&file).is_none_or(|now| index.stamp_of(&file) == Some(now)) {
                continue;
            }
            let name = indexed_path(&campaign.path, &file);
            let text = file_fault::read_note(&campaign.path, &name)?;
            if splat::content::another_campaign(campaign.id, &name, &text) {
                return Err(format!(
                    "{name} changed. Check the campaign folder before creating {relative}."
                ));
            }
        }
        check_explicit_create(campaign.place(), &relative)?;
    } else {
        // The link picker can open before the campaign's index is ready.
        campaign
            .read_folder()?
            .other_campaigns
            .check_destination(&relative)?;
    }
    Ok(relative)
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SuggestedPlace {
    pub name: String,
    link: Value,
    location: Uuid,
    pub chosen: bool,
}

impl SuggestedPlace {
    /// Whether a new note of this type starts in the place where the DM is. A storyline and a group
    /// have more than one place, so the DM chooses it.
    pub fn suits(kind: &WorldType) -> bool {
        *kind != WorldType::STORYLINE && !is_group(kind)
    }

    pub fn available(index: &ContentIndex) -> bool {
        index.type_folder(&WorldType::LOCATION).is_some()
    }

    pub fn picked(index: &ContentIndex, id: Uuid) -> Option<Self> {
        Self::at(index, index.position(id)?, true)
    }

    pub fn eligible(index: &ContentIndex, at: usize) -> bool {
        let entry = &index.items[at].entry;
        world_type(entry) == WorldType::LOCATION && Self::at(index, at, true).is_some()
    }

    pub fn id(&self, index: &ContentIndex) -> Option<Uuid> {
        Some(self.resolve(index)?.id)
    }

    fn resolve<'a>(&self, index: &'a ContentIndex) -> Option<&'a Entry> {
        let item = &index.items[index.world_value_target(&self.link)?];
        (item.entry.id == self.location
            && world_type(&item.entry) == WorldType::LOCATION
            && edit::editable(item, index)
            && !index.in_place_loop(item.entry.id))
        .then_some(&item.entry)
    }

    fn checked_link(&self, campaign: &Campaign, index: &ContentIndex) -> Option<Value> {
        if index.campaign.as_ref()?.place() != campaign.place() {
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

    pub fn draft_use(&self) -> texts::DraftUse {
        texts::DraftUse::of(None, None, self.link.as_str().unwrap_or_default())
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
            location: entry.id,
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
) -> Result<MadeNote, CreateError> {
    let relative = planned_entry(campaign, index, name, kind)?;
    let place = place.filter(|_| !kind.is_none());
    let field = place.map(|place| {
        let link = index.and_then(|index| place.checked_link(campaign, index));
        let name = &place.name;
        let why = || format!("Cannot verify “{name}”. Choose a location again or clear the place.");
        Ok::<_, String>(("in", link.ok_or_else(why)?))
    });
    let id = crate::hermetic::new_uuid();
    let text = new_text(campaign, index, id, field.transpose()?, name, kind, details)?;
    create_at(campaign, id, relative, name, kind, text).map_err(Into::into)
}

/// A typed note whose maker finds it again by this id, whatever its name is then.
pub fn create_known(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    id: Uuid,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, CreateError> {
    let relative = planned_entry(campaign, index, name, kind)?;
    let text = new_text(campaign, index, id, None, name, kind, details)?;
    create_at(campaign, id, relative, name, kind, text).map_err(Into::into)
}

/// The words of a new note, with those of the template of its type.
fn new_text(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    id: Uuid,
    field: Option<(&str, Value)>,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<String, CreateError> {
    let name = entry_title(name);
    let mut text = if kind.is_none() {
        plain_body(name, details)
    } else {
        let text = typed_text(campaign, index, id, name, kind, !details.is_empty())?;
        match field {
            Some((key, value)) => fields::patch(&text, key, value)?,
            None => text,
        }
    };
    if !details.is_empty() && !kind.is_none() {
        let (_, body) =
            sessions::split_note(&text).ok_or_else(|| "Cannot find the note’s text.".to_owned())?;
        let titled = body.trim_start_matches(['\r', '\n']);
        let end = titled.find(['\r', '\n']).unwrap_or(titled.len());
        let details = if end == titled.len() {
            details
        } else {
            details.strip_suffix('\n').unwrap_or(details)
        };
        text.insert_str(text.len() - titled.len() + end, &format!("\n\n{details}"));
    }
    Ok(text)
}

fn create_at(
    campaign: &Campaign,
    id: Uuid,
    relative: String,
    name: &str,
    kind: &WorldType,
    text: String,
) -> Result<MadeNote, String> {
    let path = note_path(&campaign.path, &relative)?;
    #[allow(
        clippy::disallowed_methods,
        reason = "create a new World note at a free path"
    )]
    let act = if kind.is_none() {
        batch::FileAct::write(vec![batch::Change {
            path,
            before: None,
            after: text,
        }])?
    } else {
        crate::file_act::save_entry(&campaign.path, &relative, None, &text)?
            .1
            .into_act()
    };
    splat::content::campaign_note_written(&campaign.path, campaign.id, &relative);
    let id = if kind.is_none() {
        note_id(&relative)
    } else {
        id
    };
    Ok(MadeNote {
        id,
        name: entry_title(name).to_owned(),
        relative,
        act,
    })
}

fn make_entry(
    texts: &texts::Texts,
    campaign: &Campaign,
    item: &Item,
    kind: &WorldType,
) -> Result<(Uuid, Change), String> {
    let relative = &item.entry.path;
    let id = if item.is_world_note() {
        texts.guard_identity(item.entry.id)?;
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
        let text = &*splat_content::normalise_line_endings(text);
        let converted = if let Some((front, _)) = sessions::split_note(text) {
            let properties = properties::Properties::read(Some(front));
            if let Some(words) = properties.unread_words() {
                return Err(words);
            }
            patch_fields(text, &entry_fields(id, name, kind, &properties))?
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
        "Undo change to Type".into(),
    )?;
    Ok((id, change))
}

fn stored_link(entry: &Entry) -> Value {
    Value::String(
        entry.key.clone().unwrap_or_else(|| {
            format!("[[{}|{}]]", entry.path.trim_end_matches(".md"), entry.name)
        }),
    )
}

fn picked_link(index: &ContentIndex, at: usize, multiple: bool) -> Value {
    let entry = &index.items[at].entry;
    let link = if multiple {
        // The picker adds a new value. A generated ID needs no display label
        // in the property. Labels the DM wrote belong to the existing links.
        let text = index.link_to(at);
        if splat::content::links::Inside::whole(&text)
            .is_some_and(|link| Uuid::parse_str(link.target) == Ok(entry.id))
        {
            return entry.id.to_string().into();
        }
        text.into()
    } else {
        stored_link(entry)
    };
    if index.world_value_target(&link) == Some(at) {
        link
    } else {
        entry.id.to_string().into()
    }
}

fn logged_in_play(key: &str) -> bool {
    matches!(key, "in" | "home" | "part_of" | "status")
}

/// Whether notes of this type have members.
pub(crate) fn is_group(kind: &WorldType) -> bool {
    matches!(kind.as_str(), "organization" | "faction")
}

fn log_words(
    index: &ContentIndex,
    (key, label): (&str, &str),
    before: Option<&Value>,
    after: &Value,
) -> String {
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

/// The value of a field in a file, and the file with another one, if it is another one.
fn set_value(
    index: &ContentIndex,
    text: &str,
    key: &str,
    shown: &Value,
    stored: Value,
    stamp: Option<&str>,
) -> Result<(Option<Value>, Option<String>), String> {
    let entry = Entry::parse("World.md", text)?;
    if let Some(reason) = details::unread(&entry, key) {
        return Err(reason);
    }
    let before = world_field(&entry, key)
        .filter(|value| !empty_optional(value) && !is_empty_list(value))
        .cloned();
    if holds_value(index, key, before.as_ref(), shown, &stored) {
        return Ok((before, None));
    }
    let mut after = fields::patch(text, key, stored)?;
    if let Some(stamp) = stamp.filter(|_| logged_in_play(key)) {
        let label = match key {
            "status" => "Status",
            key => link_label(key, &world_type(&entry)),
        };
        let words = log_words(index, (key, label), before.as_ref(), shown);
        after = lines::add_log(&after, &format!("{stamp}: {words}"))?;
    }
    Ok((before, Some(after)))
}

fn is_empty_list(value: &Value) -> bool {
    value.as_sequence().is_some_and(Vec::is_empty)
}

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

fn change_words(label: &str, before: &str, after: &str) -> String {
    match (before.trim(), after.trim()) {
        ("", "") => format!("Cleared {label}."),
        ("", after) => format!("Set {label} to “{after}”."),
        (before, "") => format!("Cleared {label}. It was “{before}”."),
        (before, after) => format!("Set {label} to “{after}”. It was “{before}”."),
    }
}

/// Keep the person separate from the creature that provides the numbers.
pub fn npc_definition(mut stat: Entry, name: &str, id: Uuid) -> Entry {
    // An NPC with the numbers of a player character is still an NPC, and no second player.
    for player in ["splat_external", "splat_party"] {
        stat.fields.remove(player);
    }
    stat.fields.insert("splat_run_npc_name".into(), name.into());
    set_run_npc_id(&mut stat, id);
    stat
}

pub fn set_run_npc_id(stat: &mut Entry, id: Uuid) {
    stat.fields
        .insert("splat_run_npc_id".into(), id.to_string().into());
}

pub fn run_npc_id(stat: &Entry) -> Option<Uuid> {
    stat.fields.get("splat_run_npc_id")?.as_str()?.parse().ok()
}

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
    let frozen = npc_definition(stat_block.clone(), &npc.name, npc.id);
    let group = RunGroup::empty(npc.id, npc.path.clone(), npc.name.clone());
    Arc::new(RunGroup {
        side: side.to_owned(),
        members: vec![GroupMember {
            file: None,
            entry: Arc::new(frozen),
            count: 1,
            overrides,
        }],
        problem,
        ..group
    })
}

pub fn make_npc_note(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    entry: &Entry,
) -> Result<MadeNote, String> {
    make_named_npc_note(campaign, index, entry.id, &entry.name)
}

pub fn make_named_npc_note(
    campaign: &Campaign,
    index: Option<&ContentIndex>,
    creature: Uuid,
    name: &str,
) -> Result<MadeNote, String> {
    let kind = &WorldType::NPC;
    let relative = planned_entry(campaign, index, name, kind)?;
    let link = serde_yaml_ng::to_value(EntryRef::id(creature)).map_err(|e| e.to_string())?;
    let id = crate::hermetic::new_uuid();
    let text = new_text(
        campaign,
        index,
        id,
        Some(("creature", link)),
        name,
        kind,
        "",
    )?;
    create_at(campaign, id, relative, name, kind, text)
}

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

    pub fn warning(self, count: usize) -> String {
        match (self, count) {
            (Self::Entry, 2) => crate::library::SAME_ENTRY.to_owned(),
            (Self::Note, 2) => "Same note in two files".to_owned(),
            _ => format!("Same {} in {count} files", self.word()),
        }
    }

    fn result(self, filename: &str) -> String {
        format!("{filename} is now a separate {}.", self.word())
    }
}

/// A single separation cannot resolve a group of three or more.
pub fn remaining_copies(count: usize) -> String {
    format!("{} files will still share the ID.", count - 1)
}

/// The original choice and the receipt for the side of the repair now on disk.
pub struct Separation {
    copy: DuplicateCopy,
    change: Change,
    id: Uuid,
}

impl Separation {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn words(&self) -> &str {
        &self.change.word
    }

    pub fn retiring(&self) -> bool {
        texts::file_id(self.copy.path(), self.change.undo.written()) == Some(self.id)
    }

    pub fn swap(
        &mut self,
        texts: &texts::Texts,
        campaign: &Campaign,
        modules: &[Module],
    ) -> Result<(), String> {
        self.copy
            .check_swap(campaign, modules, self.id, self.change.undo.written())?;
        if self.retiring() {
            self.change.undo(texts, campaign)?;
        } else {
            // Redo leaves the original ID with the other file. Its links and Log stay there.
            texts.undo_write(campaign, self.copy.path(), &self.change.undo)?;
        }
        self.change.undo = self.change.undo.restored();
        Ok(())
    }
}

pub fn new_identity(
    texts: &texts::Texts,
    campaign: &Campaign,
    copy: &DuplicateCopy,
    modules: &[Module],
) -> Result<Separation, String> {
    let expected = copy.in_campaign(campaign, modules)?;
    let relative = copy.path();
    let id = crate::hermetic::new_uuid();
    let mut noun = None;
    let written = texts.write(campaign, relative, expected, |before| {
        let (entry, after) = copy.separate(before, id)?;
        noun = Some(IdentityNoun::of(&entry));
        Ok(after)
    })?;
    let noun = noun.ok_or("This note could not be read.")?;
    let file = copy.short_path();
    let label = format!("Undo separate {file}");
    let change = written.change(campaign.id, relative, noun.result(file), label)?;
    Ok(Separation {
        copy: copy.clone(),
        change,
        id,
    })
}

pub enum Go {
    Item(usize, Option<String>),
    Own(Option<String>),
    Many(Vec<usize>, Option<String>),
    Missing(String),
    Timeline(String),
    /// A canvas of the campaign, by its name.
    Canvas(String),
}

/// Whether the note's values have a row for its status. The line under the title has it otherwise.
fn has_status_row(item: &Item, index: &ContentIndex) -> bool {
    let entry = &item.entry;
    entry.kind == "world"
        && item.is_private()
        && (!index.duplicate_world.contains_key(&entry.path) || !status(entry).trim().is_empty())
}

pub const UNSAVED_NPC: &str = "Unsaved NPC";
