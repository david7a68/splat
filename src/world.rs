//! Plain notes and typed entries in the campaign's World share one text editor.
#[path = "world/attach.rs"]
pub mod attach;
#[path = "world/canvas.rs"]
pub mod canvas;
#[path = "world/checks.rs"]
pub mod checks;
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
pub use files as creation;
#[path = "world/lines.rs"]
pub mod lines;
#[path = "world/passage.rs"]
pub mod passage;
pub use passage::Passage;
#[path = "world/properties.rs"]
pub mod properties;
#[path = "world/reader.rs"]
pub mod reader;
pub use reader::*;
#[path = "world/related.rs"]
pub mod related;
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
    design::{self, reader as style},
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
use splat::content::{Entry, Reference, art::FORMATS, overrides::Overrides};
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
    Several(String, usize),
    Outside(String),
    Missing,
}

impl Images {
    pub fn add(&mut self, path: &str, file: PathBuf) {
        let path = path.replace('\\', "/");
        self.add_tails(&path, &file);
        self.exact.insert(path, file);
    }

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

pub fn is_image(target: &str) -> bool {
    let file = target.rsplit('/').next().unwrap_or(target).to_lowercase();
    FORMATS
        .iter()
        .any(|extension| file.ends_with(&format!(".{extension}")))
}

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

fn scanned(path: &Path) -> Option<fs::Metadata> {
    if hidden(path) {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    (!meta.file_type().is_symlink()).then_some(meta)
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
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

fn role_of(relative: &str, front: Option<&str>, inside_sessions: Option<&Path>) -> Option<Role> {
    let has = |name: &str| front.is_some_and(|front| front.lines().any(|l| l.starts_with(name)));
    if has("splat_")
        || has("timeline_version:")
        || has("trackers_version:")
        || has(crate::sheet_writer::KEY)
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
        && (first == sessions::TEMPLATES || first == sessions::RECORDINGS)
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

fn timeline_at(path: &Path, sessions_folder: &Path) -> bool {
    path.parent() == Some(sessions_folder)
        && path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(timeline::FILE))
}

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
    let transcript = if path.starts_with(&recordings) {
        Some(transcript_name(path)?)
    } else {
        None
    };
    let text = read()?;
    let source_text = crate::lookup::text_hash(&text);
    let text = splat_content::normalise_line_endings(text.trim_start_matches('\u{feff}'));
    let (front, body) =
        sessions::split_note(&text).map_or((None, text.as_ref()), |(f, b)| (Some(f), b));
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
    if !sessions_folder.starts_with(root) {
        walk(sessions_folder, &mut files);
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    node: (u64, i64, i64),
}

impl Stamp {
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

pub fn stamps(root: &Path, into: &mut HashMap<PathBuf, Stamp>) {
    let mut files = Vec::new();
    walk(root, &mut files);
    for path in files {
        let counted = splat::content::is_note_file(&path)
            || path.extension().is_some_and(|e| {
                e == "json" || FORMATS.contains(&e.to_string_lossy().to_lowercase().as_str())
            });
        if counted && let Some(stamp) = Stamp::of(&path) {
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
    })
}

fn outside_code(body: &str, mut plain: impl FnMut(&str, &mut String)) -> String {
    outside_code_at(body, |part, _, output| plain(part, output))
}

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

pub fn links_in(body: &str) -> Vec<String> {
    if !body.contains("[[") {
        return Vec::new();
    }
    let mut links = Vec::new();
    outside_code(body, |part, _| {
        for (_, _, target, _) in each_link(part) {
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

pub fn rename_note_links(text: &str, old: &str, new: &str) -> (String, usize) {
    let (front, body) = crate::session_notes::split_note(text).unwrap_or(("", text));
    let (after, count) = rename_links_in_words(body, old, new);
    (format!("{front}{after}"), count)
}

pub fn rename_links_in_words(words: &str, old: &str, new: &str) -> (String, usize) {
    rename_links_with(words, |name| {
        name.eq_ignore_ascii_case(old).then(|| new.to_owned())
    })
}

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
            let event = splat::content::links::LinkText::of(&target)
                .event()
                .is_some();
            match (!event).then(|| new_name(name)).flatten() {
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

pub fn with_links(body: &str, images: &Images) -> String {
    with_named_links(body, images, &HashMap::new())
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

pub fn with_named_links(body: &str, images: &Images, names: &HashMap<String, String>) -> String {
    with_named_links_recorded(body, images, names, |_| NOTE_LINK).0
}

pub fn with_named_links_keeping_embeds(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
) -> String {
    rewrite_links(body, images, names, |_| NOTE_LINK, true).0
}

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

pub fn with_named_links_recorded(
    body: &str,
    images: &Images,
    names: &HashMap<String, String>,
    prefix: impl Fn(&str) -> &'static str,
) -> (String, Vec<(std::ops::Range<usize>, usize)>) {
    rewrite_links(body, images, names, prefix, false)
}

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

fn reader_field<'a>(entry: &'a Entry, key: &str) -> Option<&'a Value> {
    world_field(entry, key).filter(|value| !empty_optional(value))
}

#[derive(PartialEq)]
enum GroupKey {
    Found(usize),
    Link(String),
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

fn group_keys(index: &ContentIndex, groups: &[Value]) -> Vec<GroupKey> {
    groups.iter().map(|group| group_key(index, group)).collect()
}

#[cfg(test)]
fn has_group(index: &ContentIndex, groups: &[Value], group: &Value) -> bool {
    group_keys(index, groups).contains(&group_key(index, group))
}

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

const NOT_FOUND: &str = " · Not found";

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

pub fn status(entry: &Entry) -> &str {
    world_field(entry, "status")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub fn aliases(entry: &Entry) -> Vec<&str> {
    splat::content::formats::aliases(entry)
}

pub fn part_of(entry: &Entry) -> Vec<&Value> {
    world_field(entry, "part_of")
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .collect()
}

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
    pub npc: bool,
}

impl StartFight {
    pub fn addition(&self, entry: Uuid) -> Option<AddToFight> {
        Some(AddToFight {
            entry,
            stat_block: self.creature?,
            npc: self.npc,
        })
    }
}

pub fn is_world(item: &Item) -> bool {
    item.entry.kind == "world" || item.is_world_note()
}

pub fn takes_log(item: &Item, index: &ContentIndex) -> bool {
    edit::editable(item, index)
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

pub fn template_hint(index: &ContentIndex, kind: &WorldType) -> Option<String> {
    if let Some(name) = campaign_template(index, kind) {
        Some(format!("Template · {name}"))
    } else {
        kind.definition()
            .map(|_| format!("Built-in {} headings", type_label(kind)))
    }
}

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

fn typed_text(
    campaign: &Campaign,
    id: Uuid,
    name: &str,
    kind: &WorldType,
    has_details: bool,
) -> Result<String, String> {
    use crate::note_template::{fill_world, named, note_from};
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

#[cfg(any(test, feature = "test-support"))]
pub fn create_entry(campaign: &Campaign, name: &str, kind: &WorldType) -> Result<Uuid, String> {
    create_made(campaign, name, kind, "").map(|made| made.id)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkProblem {
    PlaceNotFound,
    HomeNotFound,
    PlaceMatches(usize),
    StatBlockNotFound,
    GroupNotFound,
    RelationshipNotFound(&'static str),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteFault {
    Duplicate,
    Unread(usize),
    Tables(usize),
    Links(Vec<LinkProblem>),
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

    pub fn words(&self) -> String {
        match self {
            Self::Duplicate => "Same note in two files".into(),
            Self::Unread(count) => design::count(*count, "value not read", "values not read"),
            Self::Tables(count) => design::count(*count, "table fault", "table faults"),
            Self::Links(problems) => link_problem_words(problems),
            Self::Renamed(None) => "File name differs".into(),
            Self::Renamed(Some(file)) => format!("File name differs · {file}"),
        }
    }

    pub fn narrow_words(&self) -> Option<String> {
        match self {
            Self::Renamed(Some(file)) => Some(file.clone()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NoteFaults {
    by_position: imbl::HashMap<usize, NoteFault>,
    listed: imbl::OrdMap<usize, usize>,
    notes: usize,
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

    pub fn of_note(&self, at: usize) -> Option<&NoteFault> {
        self.by_position.get(&at)
    }

    pub fn listed(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.listed.values().copied()
    }

    pub fn notes(&self) -> usize {
        self.notes
    }
}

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

#[cfg(any(test, feature = "test-support"))]
pub fn create_generated(
    campaign: &Campaign,
    npc: &crate::npc_generator::Generated,
) -> Result<Uuid, String> {
    create_made(campaign, &npc.name, &WorldType::NPC, &npc.details()).map(|made| made.id)
}

pub fn common_folder<'a>(
    entries: impl Iterator<Item = (&'a str, WorldType)>,
    kind: &WorldType,
) -> Option<String> {
    type_folders(entries.filter(|(_, other)| other == kind)).preferred(kind)
}

#[derive(Clone, Default)]
pub(crate) struct TypeFolders(imbl::OrdMap<WorldType, Folders>);

#[derive(Clone, Default)]
struct Folders {
    counts: imbl::HashMap<String, usize>,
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
    sessions_folder: &Path,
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
    (timeline_at(&path, sessions_folder)
        || relative.eq_ignore_ascii_case(splat_campaign::trackers::ledger::FILE)
        || role_of(relative, None, path.strip_prefix(sessions_folder).ok()).is_none())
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

pub fn new_body(name: &str) -> String {
    format!("# {name}\n")
}

fn is_unwritten(entry: &Entry) -> bool {
    let body = entry.body.trim();
    let (title, sections) = body.split_once('\n').unwrap_or((body, ""));
    body.is_empty()
        || (title.strip_prefix("# ") == Some(entry.name.as_str())
            && (sections.is_empty() || world_type(entry).has_starter_sections(sections)))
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

pub fn create_made(
    campaign: &Campaign,
    name: &str,
    kind: &WorldType,
    details: &str,
) -> Result<MadeNote, String> {
    create_placed(campaign, None, None, name, kind, details)
}

fn made_changed(made: &MadeNote) -> String {
    batch::Refusal::Changed.words(Path::new(&made.relative))
}

pub fn made_unchanged(campaign_root: &Path, made: &MadeNote) -> Result<(), String> {
    if !made_here(campaign_root, &made.relative, &made.act)? {
        return Err(made_changed(made));
    }
    made.act.verify()
}

fn made_here(
    root: &Path,
    relative: &str,
    act: &batch::FileAct<Option<String>, String>,
) -> Result<bool, String> {
    Ok(note_path(root, relative)? == act.files()[0].path)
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

fn removed_creation(path: &Path, removed: batch::Written<Vec<u8>>) -> Result<(), UnmakeError> {
    match removed {
        Ok(_) => Ok(()),
        Err(reason) => {
            let words = reason.words(path);
            if matches!(reason, batch::Refusal::Changed) || reason.missing() {
                Err(UnmakeError::Ended(words))
            } else {
                Err(UnmakeError::Retry(words))
            }
        }
    }
}

pub fn unmake(
    campaign: &Campaign,
    made: &MadeNote,
    _texts: &texts::Texts,
) -> Result<(), UnmakeError> {
    let boards = crate::canvas::stamps(&campaign.path).map_err(UnmakeError::Retry)?;
    let entry = splat::content::Entry::parse(&made.relative, made.text())
        .unwrap_or_else(|_| note_entry(&made.relative, &made.name, String::new()));
    let mut target = files::Target::for_links(&entry);
    target.id = made.id;
    crate::canvas::check_removal(&campaign.path, &target, &boards, None)
        .map_err(UnmakeError::Retry)?;
    unmake_checked(campaign, made, None)
}

fn unmake_checked(
    campaign: &Campaign,
    made: &MadeNote,
    placement: Option<batch::Change>,
) -> Result<(), UnmakeError> {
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
        .map_err(UnmakeError::Retry);
    }
    removed_creation(
        &file.path,
        batch::remove_read(&file.path, file.after.as_bytes()),
    )
}

const EMPTY_ENTRY_NAME: &str = "Type a name first.";
const TAKEN_ENTRY_NAME: &str = " already exists. Change the name, then try again.";
const INVALID_ENTRY_PATH: &str =
    "Use a visible file name in the campaign. Check each folder and the name before .md.";

pub fn entry_name_error(why: &str) -> bool {
    matches!(why, EMPTY_ENTRY_NAME | INVALID_ENTRY_PATH) || why.ends_with(TAKEN_ENTRY_NAME)
}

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

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SuggestedPlace {
    pub name: String,
    link: Value,
    location: Uuid,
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
        (item.entry.id == self.location
            && world_type(&item.entry) == WorldType::LOCATION
            && edit::editable(item, index)
            && !index.in_place_loop(item.entry.id))
        .then_some(&item.entry)
    }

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

    pub fn draft_use(&self) -> texts::DraftUse {
        texts::DraftUse::of(None, None, self.link.as_str().unwrap_or_default())
    }

    pub fn uses(&self, target: &files::Target) -> bool {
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

pub const TYPE_HELP: &str = "A type adds the fields for that kind of note, such as an NPC’s place and stat block. Its text stays the same.";
pub const TYPE_STORAGE: &str = "Splat adds fields that start with splat_ (the type, name and an ID) to the front matter \
     at the top of the file.";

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
        let text = &*splat_content::normalise_line_endings(text);
        let converted = if let Some((front, _)) = sessions::split_note(text) {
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

struct PlannedNote {
    relative: String,
    name: String,
    kind: WorldType,
    place: Option<Value>,
}

impl PlannedNote {
    fn of(
        campaign: &Campaign,
        index: &ContentIndex,
        name: &str,
        kind: &WorldType,
        place: Option<Value>,
    ) -> Result<(Value, Self), String> {
        let relative = planned_entry(campaign, Some(index), name, kind)?;
        let link = new_note_link(index, name, &relative)?.into();
        let (name, kind) = (name.to_owned(), kind.clone());
        Ok((
            link,
            Self {
                relative,
                name,
                kind,
                place,
            },
        ))
    }

    fn make(self, texts: &texts::Texts, campaign: &Campaign) -> Result<MadeNote, String> {
        let place = self.place.map(|place| ("in", place));
        let made = create_at(campaign, self.relative, place, &self.name, &self.kind, "")?;
        texts.file_written(&campaign.path.join(&made.relative));
        Ok(made)
    }
}

fn logged_in_play(key: &str) -> bool {
    matches!(key, "in" | "home" | "part_of" | "status")
}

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

struct ValueSet {
    before: Option<Value>,
    unread: bool,
    after: Option<String>,
}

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

fn change_words(label: &str, before: Option<&str>, after: Option<&str>) -> String {
    match (before, after) {
        (None, Some(after)) => format!("Set {label} to “{after}”."),
        (Some(before), Some(after)) => format!("Set {label} to “{after}”. It was “{before}”."),
        (Some(before), None) => format!("Cleared {label}. It was “{before}”."),
        (None, None) => format!("Cleared {label}."),
    }
}

pub fn npc_definition(mut stat: Entry, name: &str) -> Entry {
    stat.fields.insert("splat_run_npc_name".into(), name.into());
    stat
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

pub fn separate_choice(noun: IdentityNoun, file: &str) -> design::outcome::ChoiceWords {
    match noun {
        IdentityNoun::Note => crate::choice!("Make {} a separate note", file),
        IdentityNoun::Entry => crate::choice!("Make {} a separate entry", file),
    }
    .whole_objects()
}

pub enum KeptBy<'a> {
    Encounters(&'a [String]),
    Links,
}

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
        let (entry, after) = copy.separate(before, id)?;
        noun = Some(IdentityNoun::of(&entry));
        Ok(after)
    })?;
    let noun = noun.ok_or("This note could not be read.")?;
    let file = relative.rsplit('/').next().unwrap_or(relative);
    let label = format!("Undo separate {file}");
    let change = written.change(campaign.id, relative, noun.result(file), label)?;
    Ok((change, id))
}

pub fn repair_in_world(path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| Entry::parse("note.md", &text).ok())
        .is_some_and(|entry| entry.kind == "world")
}

pub enum Go {
    Item(usize, Option<String>),
    Own(Option<String>),
    Many(Vec<usize>, Option<String>),
    Missing(String),
    Timeline(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReaderStatus {
    Row,
    KindLine,
}

impl ReaderStatus {
    pub fn of(item: &Item, index: &ContentIndex, campaign: bool) -> Self {
        let entry = &item.entry;
        let set = !status(entry).trim().is_empty();
        let row = if entry.kind != "world" || !campaign || !item.is_private() {
            false
        } else if index.duplicate_world.contains_key(&entry.path) {
            set
        } else {
            true
        };
        if row { Self::Row } else { Self::KindLine }
    }

    pub(crate) fn kind_words(self, item: &Item, duplicate: bool) -> String {
        match self {
            Self::Row => type_label(&world_type(&item.entry)),
            Self::KindLine if duplicate => crate::library::presentation::subtitle(&item.entry),
            Self::KindLine => item.subtitle.clone(),
        }
    }
}

pub fn title_line_rows(room: f32, line: f32, title: f32, widths: &[f32]) -> Option<Vec<usize>> {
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

pub const UNSAVED_NPC: &str = "Unsaved NPC";
