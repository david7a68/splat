//! Which note a `[[link]]` leads to: the one rule for every reader. Lookup and the rename
//! writer (`ContentIndex::resolve_link`) and the use index (`uses::UseTarget`) each read a
//! link's words with [`LinkText::of`], an entry's names with [`names_of`], and choose among
//! the notes a name finds with [`leads`]. No caller has its own copy of this rule.
use super::{Entry, Reference};
use uuid::Uuid;

/// A Markdown link to another note.
pub const NOTE_LINK: &str = "splat-note:";

/// A link's inside (the words between `[[` and `]]`) as its target and its shown words: split at
/// the first `|`. In a Markdown table the bar is written `\|` (`escaped`), so the target's last
/// `\` is the escape, not a letter of it. The one split of every reader and writer of links.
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

    /// The bar between the target and the shown words, as this link writes it.
    pub fn bar(&self) -> &'static str {
        if self.escaped { "\\|" } else { "|" }
    }
}

/// A link's words as every reader reads them: the target (`Inside`), split at the first `#`
/// into the note's name and the heading part, each trimmed.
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

    /// The whole target (`Inside`) as one note's name, `#` and all (`Room #3`): what the
    /// resolve step tries first (`leads_to`).
    pub fn whole(target: &'a str) -> Self {
        Self {
            name: Inside::of(target).target.trim(),
            heading: None,
        }
    }

    /// What names one note exactly: an id, else the name as a key. None for a link to a
    /// heading of its own note (`[[#Ford]]`).
    pub fn exact(&self) -> Option<Reference> {
        if self.name.is_empty() {
            return None;
        }
        Some(
            Uuid::parse_str(self.name)
                .map_or_else(|_| Reference::Key(self.name.into()), Reference::Id),
        )
    }

    /// The Timeline event this link names (`[[Timeline#^<id>|…]]`, the form `timeline::reference`
    /// writes), else `None`. Such a link names no note, even when a note is named `Timeline`: the
    /// resolver opens the event, and the use index and the rename writers leave it alone.
    pub fn event(&self) -> Option<&'a str> {
        if !self.name.eq_ignore_ascii_case("timeline") {
            return None;
        }
        self.heading?.strip_prefix('^').filter(|id| !id.is_empty())
    }

    /// The name, file name or path the link compares with [`names_of`]: folded ([`fold`]),
    /// without `.md`. None for a link to a heading of its own note.
    pub fn lower(&self) -> Option<String> {
        (!self.name.is_empty()).then(|| fold(self.name.trim_end_matches(".md")))
    }
}

/// The one case fold for names that a link or a requirement compares: Unicode lower case, so
/// `[[Élan]]` finds the alias `élan`. Link words, an entry's names, file names, paths and
/// aliases ([`names_of`]) and a load's requirement index (`formats::Readable`) all fold
/// through it.
pub fn fold(words: &str) -> String {
    words.to_lowercase()
}

/// Compare two link names by the same rule as the index, without allocating for ASCII names.
pub fn same_name(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        left.eq_ignore_ascii_case(right)
    } else {
        fold(left) == fold(right)
    }
}

/// A relative Markdown link's destination (`[Gate](Places/Gate%20House.md#Door)`,
/// `[Keep](../Keep.md)`), read as Obsidian follows it: its `%` escapes read, its section split
/// off, `.md` taken away. Lookup's reader and rename writer (`ContentIndex::relative_link`) and
/// the use index (`uses::of_file`) read a destination only through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelativePath {
    /// The path as written, without `.md`.
    pub path: String,
    /// `#` and the heading, or empty.
    pub section: String,
}

impl RelativePath {
    /// The name part of an explicitly relative wiki link. Unlike a Markdown
    /// destination its percent signs are literal. The heading belongs to the link.
    pub fn wiki(name: &str) -> Option<Self> {
        let name = name.trim();
        (name.starts_with("./") || name.starts_with("../")).then(|| Self {
            path: name.strip_suffix(".md").unwrap_or(name).to_owned(),
            section: String::new(),
        })
    }

    /// The file stem's bytes as written. A folder separator, extension or heading can
    /// itself contain percent escapes. A rename keeps those bytes exactly.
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

    /// None for a link with a scheme (`https:`, `splat-note:`), one to a place in the same
    /// note (`#Door`), one from the vault's root (`/`), and one to a file that is not a note
    /// (`map.png`).
    pub fn of(destination: &str) -> Option<Self> {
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
        let file = path.rsplit('/').next().unwrap_or(path);
        let path = match file.rsplit_once('.') {
            Some((_, extension)) if extension.eq_ignore_ascii_case("md") => {
                &path[..path.len() - extension.len() - 1]
            }
            Some(_) => return None,
            None => path,
        };
        if file.is_empty() || path.is_empty() {
            return None;
        }
        Some(Self {
            path: path.to_owned(),
            section: heading.map_or_else(String::new, |heading| format!("#{heading}")),
        })
    }

    /// The Timeline event this link names (`[Rest](Timeline.md#^<id>)`), by the rule of a
    /// `[[link]]` (`LinkText::event`), else `None`.
    pub fn event(&self) -> Option<&str> {
        LinkText {
            name: self.path.trim(),
            heading: self.section.strip_prefix('#').map(str::trim),
        }
        .event()
    }

    /// It starts with `./` or `../`: it names only the place it gives from its note's folder.
    /// Any other path that names no note there is read from the campaign's root, then as a
    /// name, as a `[[link]]` is.
    pub fn only_placed(&self) -> bool {
        self.path.starts_with("./") || self.path.starts_with("../")
    }

    /// The path read from `folder` (the folder of the note the link is in, from the campaign's
    /// root), each `.` and `..` taken away: none when it leaves the campaign's folder.
    pub fn placed(&self, folder: &str) -> Option<String> {
        if folder.starts_with('/') || matches!(self.path.rsplit('/').next(), Some("" | "." | ".."))
        {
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
        Some(parts.join("/"))
    }
}

/// `text` with each `%XX` escape read as its byte; none when the bytes are not UTF-8.
pub fn percent_decoded(text: &str) -> Option<String> {
    String::from_utf8(decoded_bytes(text).map(|(_, byte)| byte).collect()).ok()
}

/// Each decoded byte with the position where it starts in the original text.
fn decoded_bytes(text: &str) -> impl Iterator<Item = (usize, u8)> + '_ {
    let bytes = text.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        let byte = *bytes.get(at)?;
        let escaped = (byte == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        at += if escaped.is_some() { 3 } else { 1 };
        Some((start, escaped.unwrap_or(byte)))
    })
}

/// Every name a link can open `entry` by, folded ([`fold`]): its name, file name, path (without
/// `.md`) and aliases.
pub fn names_of(entry: &Entry) -> Vec<String> {
    let path = fold(entry.path.trim_end_matches(".md"));
    let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
    let mut names = vec![fold(entry.name.trim()), stem, path];
    names.extend(
        super::formats::aliases(entry)
            .iter()
            .map(|alias| fold(alias.trim())),
    );
    names.sort_unstable();
    names.dedup();
    names
}

/// The entry `entry` was copied from (its copy origin, `splat_origin`), as a reference.
pub fn copy_origin(entry: &Entry) -> Option<Reference> {
    let mut found = Vec::new();
    super::references(entry.fields.get("splat_origin")?, &mut found).ok()?;
    found.into_iter().next()
}

/// The notes a reader can open, as each reader holds them.
pub trait LinkIndex {
    /// A place of a note in the reader's index.
    type At: Copy + Eq;
    /// The note with this id, or with this key as written.
    fn exact(&self, reference: &Reference) -> Option<Self::At>;
    /// The notes with this name, file name, path or alias in lower case ([`names_of`]), in
    /// the reader's order.
    fn named(&self, lower: &str) -> Vec<Self::At>;
    /// The note this one was copied from (`copy_origin`), when the reader has it.
    fn origin(&self, at: Self::At) -> Option<Self::At>;
    /// The note is the campaign's own (its campaign package), not a package's.
    fn campaign_own(&self, at: Self::At) -> bool;
}

/// Where a link leads (`leads`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leads<At> {
    /// A heading of the note the link is in (`[[#Ford]]`).
    Own,
    One(At),
    /// A name that more than one note has: the reader asks which.
    Many(Vec<At>),
    Missing,
}

/// Where a link's words (`target`, the part before `|` at most) lead in `index`, and the link as
/// read: first the whole words as one note's name (a `#` can be part of a name: `[[Room #3]]`
/// opens the note `Room #3`); only when no note has that name, the words split at the first `#`
/// into the note and its heading ([`LinkText::of`]). The one resolve step of every reader.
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

/// Where `link` leads in `index`: an id; else a key as written; else a name, file name, path or
/// alias in any case. When a name finds the campaign's own copy and the entry it was copied
/// from, it leads to the copy (`CONTEXT.md`, Campaign copy); any other two notes with the name
/// are a choice.
pub fn leads<I: LinkIndex>(index: &I, link: &LinkText) -> Leads<I::At> {
    let (Some(exact), Some(lower)) = (link.exact(), link.lower()) else {
        return Leads::Own;
    };
    if let Some(at) = index.exact(&exact) {
        return Leads::One(at);
    }
    let found = campaign_copies_first(
        index.named(&lower),
        |at| index.origin(at),
        |at| index.campaign_own(at),
    );
    match found.as_slice() {
        [] => Leads::Missing,
        &[at] => Leads::One(at),
        _ => Leads::Many(found),
    }
}

/// The notes a name found, without each one that a found campaign's own copy was copied from:
/// the campaign's copy stands for its original. Only the campaign's own copy wins: a package's
/// copy of an entry (also one shared from this campaign) and its original stay a choice, as do
/// notes that are not a copy and its original. The one rule for Lookup, its card, the rename
/// writer and the use index.
pub fn campaign_copies_first<At: Copy + Eq>(
    found: Vec<At>,
    origin: impl Fn(At) -> Option<At>,
    campaign_own: impl Fn(At) -> bool,
) -> Vec<At> {
    if found.len() < 2 {
        return found;
    }
    let originals: Vec<At> = found
        .iter()
        .filter(|&&at| campaign_own(at))
        .filter_map(|&at| origin(at))
        .filter(|original| found.contains(original))
        .collect();
    found
        .into_iter()
        .filter(|at| !originals.contains(at))
        .collect()
}
