//! Which note a `[[link]]` leads to: the one rule for every reader. Lookup and the rename
//! writer (`ContentIndex::resolve_link`) and the use index (`uses::UseTarget`) each read a
//! link's words with [`LinkText::of`], an entry's names with [`names_of`], and choose among
//! the notes a name finds with [`leads`]. No caller has its own copy of this rule.
use super::{Entry, Reference};
use uuid::Uuid;

/// A link's words as every reader reads them: the part before `|` (the shown words), split at
/// the first `#` into the note's name and the heading part, each trimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkText<'a> {
    pub name: &'a str,
    pub heading: Option<&'a str>,
}

impl<'a> LinkText<'a> {
    pub fn of(target: &'a str) -> Self {
        let target = target.split('|').next().unwrap_or(target);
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

    /// The name, file name or path the link compares with [`names_of`]: in lower case, without
    /// `.md`. None for a link to a heading of its own note.
    pub fn lower(&self) -> Option<String> {
        (!self.name.is_empty()).then(|| self.name.trim_end_matches(".md").to_lowercase())
    }
}

/// Every name a link can open `entry` by, in lower case: its name, file name, path (without
/// `.md`) and aliases.
pub fn names_of(entry: &Entry) -> Vec<String> {
    let path = entry.path.trim_end_matches(".md").to_lowercase();
    let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
    let mut names = vec![entry.name.trim().to_lowercase(), stem, path];
    names.extend(
        super::formats::aliases(entry)
            .iter()
            // Aliases compare without regard to ASCII case only, as Lookup always did.
            .map(|alias| alias.trim().to_ascii_lowercase()),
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
