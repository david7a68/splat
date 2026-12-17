//! The one entry reader. The Library, Lookup, the run's side panel, and campaign
//! entries all call `show`, so an entry looks the same everywhere (T6.4).
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use splat::content::{Entry, Reference};

/// Both catalogues use the same rule for resolving an explicit spell.
pub fn unique_spell(
    links: &dyn Links,
    mut positions: impl Iterator<Item = usize>,
) -> Result<(usize, String), &'static str> {
    let first = positions.next().ok_or("No matching entry")?;
    if positions.next().is_some() {
        return Err("More than one matching entry");
    }
    let entry = links.entry(first).ok_or("No matching entry")?;
    if entry.kind != "spell" {
        return Err("The entry is not a spell");
    }
    Ok((first, entry.name.clone()))
}

/// What the reader's links can open. An index belongs to the implementer.
pub trait Links {
    /// The one entry a reference names, or nothing if it is missing or ambiguous.
    fn find(&self, reference: &Reference) -> Option<(usize, String)>;
    /// Like `find`, for a reference that must name a spell.
    fn find_spell(&self, reference: &Reference) -> Result<(usize, String), &'static str>;
    /// Spells named in the words of a stat block paragraph.
    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)>;
    /// The one spell with this name, in any case.
    fn spell_named(&self, name: &str) -> Option<(usize, String)>;
    /// The entry at a place that `find`, `find_spell` or `spell_named` gave.
    fn entry(&self, index: usize) -> Option<&Entry>;
    /// Whether the linked entry is printed SRD prose. Authored Markdown keeps its layout.
    fn is_builtin(&self, index: usize) -> bool;
    /// Who owns the file at that place, when the links know it (the Library's catalogue: two
    /// packages can hold one path and one id); a followed link carries it to the press.
    fn owner(&self, _index: usize) -> Option<String> {
        None
    }
    /// Whether a link to the entry at `index` has a card: its file is the one the link index
    /// knows by its id and path (`ContentIndex::entry`). The Library's links say no for a file
    /// whose id and path another loaded file has: the index cannot tell which of them it holds.
    fn has_card(&self, _index: usize) -> bool {
        true
    }
    /// Where an entry's resolved Spellcasting is kept, with the content's other caches; `None`
    /// to resolve it on each call.
    fn spell_cache(&self) -> Option<&super::spells::SpellCache> {
        None
    }
    /// The version of what the links find: a new one whenever that changes, so a reader keeps
    /// what it worked out through the links (an entry's resolved Spellcasting) by it.
    fn revision(&self) -> crate::design::memo::Revision;
}

/// Tests: work over an entry's words, counted where it is done (`splat::content::work`).
#[cfg(any(test, feature = "test-support"))]
pub use splat::content::work::{EntryWork, entry_work, entry_work_done};

/// For an entry shown with nothing to link to.
pub struct NoLinks;
impl Links for NoLinks {
    fn find(&self, _: &Reference) -> Option<(usize, String)> {
        None
    }
    fn find_spell(&self, _: &Reference) -> Result<(usize, String), &'static str> {
        Err("No matching entry")
    }
    fn spells_named_in(&self, _: &str) -> Vec<(usize, String)> {
        Vec::new()
    }
    fn spell_named(&self, _: &str) -> Option<(usize, String)> {
        None
    }
    fn entry(&self, _: usize) -> Option<&Entry> {
        None
    }
    fn is_builtin(&self, _: usize) -> bool {
        false
    }
    fn revision(&self) -> crate::design::memo::Revision {
        // Nothing to find, and that never changes.
        static NONE: std::sync::LazyLock<crate::design::memo::Revision> =
            std::sync::LazyLock::new(|| crate::design::memo::Revised::new(()).revision());
        *NONE
    }
}

/// Where an entry comes from.
pub struct Origin<'a> {
    pub path: &'a str,
    pub owner: &'a str,
    pub builtin: bool,
}

/// Values from an open run. The saved entry stays unchanged.
pub struct RunValues {
    pub armor_class: Option<i64>,
    pub hp: Option<i64>,
    pub current_hp: Option<i64>,
    pub initiative: Option<i64>,
    pub speed: Option<String>,
}
