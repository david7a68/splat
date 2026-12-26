use super::{Entry, Reference};
use uuid::Uuid;

pub const NOTE_LINK: &str = "splat-note:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inside<'a> {
    pub target: &'a str,
    pub label: Option<&'a str>,
    pub escaped: bool,
}

impl<'a> Inside<'a> {
    pub fn of(inside: &'a str) -> Self {
        match inside.split_once('|') {
            Some((target, label)) => match target.strip_suffix('\\') {
                Some(target) => Self {
                    target,
                    label: Some(label),
                    escaped: true,
                },
                None => Self {
                    target,
                    label: Some(label),
                    escaped: false,
                },
            },
            None => Self {
                target: inside,
                label: None,
                escaped: false,
            },
        }
    }

    /// The parts of words that are one `[[link]]` and nothing else.
    pub fn whole(words: &'a str) -> Option<Self> {
        let inside = words.strip_prefix("[[")?.strip_suffix("]]")?;
        (!inside.contains("]]")).then(|| Self::of(inside))
    }

    /// The words that a reader shows.
    pub fn shown(&self) -> &'a str {
        self.label.unwrap_or(self.target).trim()
    }

    pub fn bar(&self) -> &'static str {
        if self.escaped { "\\|" } else { "|" }
    }
}

/// The words that a reader shows for words that are one link of either kind and nothing else.
pub fn shown(words: &str) -> Option<&str> {
    if let Some(link) = Inside::whole(words) {
        return Some(link.shown());
    }
    let (label, rest) = words.strip_prefix('[')?.split_once("](")?;
    rest.ends_with(')').then(|| label.trim())
}

/// A missing canvas can be repaired, but only a note can be created from a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFile {
    Note,
    Canvas,
    Attachment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkText<'a> {
    pub name: &'a str,
    pub heading: Option<&'a str>,
}

impl<'a> LinkText<'a> {
    pub fn of(target: &'a str) -> Self {
        let target = Inside::of(target).target;
        match target.split_once('#') {
            Some((name, heading)) => Self {
                name: name.trim(),
                heading: Some(heading.trim()),
            },
            None => Self {
                name: target.trim(),
                heading: None,
            },
        }
    }

    pub fn whole(target: &'a str) -> Self {
        Self {
            name: Inside::of(target).target.trim(),
            heading: None,
        }
    }

    pub fn exact(&self) -> Option<Reference> {
        if self.name.is_empty() {
            return None;
        }
        Some(
            Uuid::parse_str(self.name)
                .map_or_else(|_| Reference::Key(self.name.into()), Reference::Id),
        )
    }

    /// A wiki link can name an attachment or a canvas. A full stop alone is part of
    /// a note's name, as in `St.Elia`.
    pub fn file(self) -> LinkFile {
        const OTHER: &[&str] = &[
            "base", "pdf", "htm", "html", "json", "avif", "bmp", "gif", "heic", "heif", "svg",
            "tif", "tiff", "aac", "flac", "m4a", "mp3", "ogg", "opus", "wav", "webm", "3gp", "mkv",
            "mov", "mp4", "ogv", "txt", "csv", "tsv", "rtf", "doc", "docx", "odt", "xls", "xlsx",
            "ods", "ppt", "pptx", "odp", "epub", "zip", "7z", "rar", "tar", "gz",
        ];
        let Some((_, extension)) = self.name.rsplit_once('.') else {
            return LinkFile::Note;
        };
        if extension.eq_ignore_ascii_case("canvas") {
            LinkFile::Canvas
        } else if super::art::FORMATS
            .iter()
            .chain(OTHER)
            .any(|format| extension.eq_ignore_ascii_case(format))
        {
            LinkFile::Attachment
        } else {
            LinkFile::Note
        }
    }

    pub fn event(&self) -> Option<&'a str> {
        if !self.name.eq_ignore_ascii_case("timeline") {
            return None;
        }
        self.heading?.strip_prefix('^').filter(|id| !id.is_empty())
    }

    pub fn lower(&self) -> Option<String> {
        (!self.name.is_empty()).then(|| fold(self.name.trim_end_matches(".md")))
    }
}

pub fn fold(words: &str) -> String {
    words.to_lowercase()
}

/// A part of some words, and the words that take its place.
pub type Edit = (std::ops::Range<usize>, String);

/// The words after `edits`, which are in order and do not overlap.
pub fn with_edits(words: &str, edits: &[Edit]) -> String {
    let mut after = String::with_capacity(words.len());
    let mut copied = 0;
    for (at, new) in edits {
        after.push_str(&words[copied..at.start]);
        after.push_str(new);
        copied = at.end;
    }
    after + &words[copied..]
}

pub fn same_name(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        left.eq_ignore_ascii_case(right)
    } else {
        fold(left) == fold(right)
    }
}

/// Only a plain first heading that repeats the name belongs to the title.
pub fn title_line(line: &str, name: &str) -> bool {
    line.strip_prefix("# ")
        .is_some_and(|title| same_name(title.trim(), name.trim()))
}

/// The original bytes after that heading, including any blank lines.
pub fn after_title<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    title_line(first, name).then_some(rest)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelativePath {
    pub path: String,
    pub section: String,
}

impl RelativePath {
    pub fn wiki(name: &str) -> Option<Self> {
        let name = name.trim();
        (name.starts_with("./") || name.starts_with("../")).then(|| Self {
            path: name.strip_suffix(".md").unwrap_or(name).to_owned(),
            section: String::new(),
        })
    }

    pub fn stem_range(destination: &str) -> Option<std::ops::Range<usize>> {
        let link = Self::of(destination)?;
        let start = link.path.rfind('/').map_or(0, |at| at + 1);
        let mut bytes = decoded_bytes(destination.trim());
        let offset = destination.len() - destination.trim_start().len();
        let first = bytes.nth(start)?.0;
        let end = bytes
            .nth(link.path.len().checked_sub(start + 1)?)
            .map_or(destination.trim().len(), |(at, _)| at);
        Some(offset + first..offset + end)
    }

    /// A Markdown destination that can be a note.
    pub fn of(destination: &str) -> Option<Self> {
        let mut link = Self::file(destination)?;
        let file = link.path.rsplit('/').next().unwrap_or_default();
        if let Some((name, extension)) = file.rsplit_once('.') {
            if !extension.eq_ignore_ascii_case("md") || link.path.len() == extension.len() + 1 {
                return None;
            }
            let end = link.path.len() - file.len() + name.len();
            link.path.truncate(end);
        }
        Some(link)
    }

    /// A Markdown destination that is a canvas. The path keeps its ending.
    pub fn canvas(destination: &str) -> Option<Self> {
        Self::file(destination).filter(|link| link.path.ends_with(".canvas"))
    }

    /// A Markdown destination that is a file, and no address or heading of this note.
    fn file(destination: &str) -> Option<Self> {
        let destination = destination.trim();
        if destination.is_empty() || destination.starts_with(['#', '/']) {
            return None;
        }
        if let Some(colon) = destination.find(':')
            && !destination[..colon].contains(['/', '#'])
        {
            return None;
        }
        let decoded = percent_decoded(destination)?;
        let (path, heading) = match decoded.split_once('#') {
            Some((path, heading)) => (path, Some(heading)),
            None => (decoded.as_str(), None),
        };
        (!path.is_empty() && !path.ends_with('/')).then(|| Self {
            path: path.to_owned(),
            section: heading.map_or_else(String::new, |heading| format!("#{heading}")),
        })
    }

    pub fn event(&self) -> Option<&str> {
        LinkText {
            name: self.path.trim(),
            heading: self.section.strip_prefix('#').map(str::trim),
        }
        .event()
    }

    pub fn only_placed(&self) -> bool {
        self.path.starts_with("./") || self.path.starts_with("../")
    }

    /// The path that this counts to from the folder of its file: in the campaign, or from the root
    /// of the disk when the folder is outside it.
    pub fn placed(&self, folder: &str) -> Option<String> {
        if matches!(self.path.rsplit('/').next(), Some("" | "." | "..")) {
            return None;
        }
        let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
        for part in self.path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        let disk = if folder.starts_with('/') { "/" } else { "" };
        Some(format!("{disk}{}", parts.join("/")))
    }

    /// The same path in the campaign at `root`, also from a folder outside it.
    pub fn placed_in(&self, root: &std::path::Path, folder: &str) -> Option<String> {
        let placed = self.placed(folder)?;
        if !placed.starts_with('/') {
            return Some(placed);
        }
        let inside = std::path::Path::new(&placed).strip_prefix(root).ok()?;
        Some(inside.to_str()?.to_owned())
    }
}

/// The words of a destination, without its `%20` and its `\(`.
pub fn percent_decoded(text: &str) -> Option<String> {
    String::from_utf8(decoded_bytes(text).map(|(_, byte)| byte).collect()).ok()
}

fn decoded_bytes(text: &str) -> impl Iterator<Item = (usize, u8)> + '_ {
    let bytes = text.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        let byte = *bytes.get(at)?;
        let (len, byte) = match byte {
            b'%' => text
                .get(at + 1..at + 3)
                .and_then(|hex| Some((3, u8::from_str_radix(hex, 16).ok()?))),
            b'\\' => {
                let next = bytes.get(at + 1).filter(|next| next.is_ascii_punctuation());
                next.map(|next| (2, *next))
            }
            _ => None,
        }
        .unwrap_or((1, byte));
        at += len;
        Some((start, byte))
    })
}

pub fn names_of(entry: &Entry) -> Vec<String> {
    let path = fold(entry.path.trim_end_matches(".md"));
    let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
    let mut names = vec![fold(entry.name.trim()), stem, path];
    names.extend(
        super::formats::aliases(entry)
            .iter()
            .map(|alias| fold(alias)),
    );
    names.sort_unstable();
    names.dedup();
    names
}

pub fn copy_origin(entry: &Entry) -> Option<Reference> {
    let mut found = Vec::new();
    super::references(entry.fields.get("splat_origin")?, &mut found).ok()?;
    found.into_iter().next()
}

pub trait LinkIndex {
    type At: Copy + Eq + std::hash::Hash;

    fn exact(&self, reference: &Reference) -> Option<Self::At>;

    fn named(&self, lower: &str) -> Vec<Self::At>;

    fn origin(&self, at: Self::At) -> Option<Self::At>;

    fn campaign_own(&self, at: Self::At) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leads<At> {
    Own,
    One(At),
    Many(Vec<At>),
    Missing,
}

pub fn leads_to<'a, I: LinkIndex>(index: &I, target: &'a str) -> (Leads<I::At>, LinkText<'a>) {
    let link = LinkText::of(target);
    if link.heading.is_some() {
        let whole = LinkText::whole(target);
        if whole
            .lower()
            .is_some_and(|lower| !index.named(&lower).is_empty())
        {
            return (leads(index, &whole), whole);
        }
    }
    (leads(index, &link), link)
}

pub fn leads<I: LinkIndex>(index: &I, link: &LinkText) -> Leads<I::At> {
    let (Some(exact), Some(lower)) = (link.exact(), link.lower()) else {
        return Leads::Own;
    };
    if let Some(at) = index.exact(&exact) {
        return Leads::One(at);
    }
    let found = campaign_copies_first(index.named(&lower), |at| {
        index.campaign_own(at).then(|| index.origin(at)).flatten()
    });
    match found.as_slice() {
        [] => Leads::Missing,
        &[at] => Leads::One(at),
        _ => Leads::Many(found),
    }
}

/// A campaign copy hides only its own original among the files with this name.
pub fn campaign_copies_first<At: Copy + Eq + std::hash::Hash>(
    found: Vec<At>,
    campaign_origin: impl Fn(At) -> Option<At>,
) -> Vec<At> {
    if found.len() < 2 {
        return found;
    }
    let originals: std::collections::HashSet<_> =
        found.iter().filter_map(|&at| campaign_origin(at)).collect();
    found
        .into_iter()
        .filter(|at| !originals.contains(at))
        .collect()
}
