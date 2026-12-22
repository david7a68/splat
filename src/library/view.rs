//! The one entry reader.
#![allow(deprecated)]
use splat::content::{Entry, Reference};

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

pub trait Links {
    fn find(&self, reference: &Reference) -> Option<(usize, String)>;
    fn find_spell(&self, reference: &Reference) -> Result<(usize, String), &'static str>;
    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)>;
    fn spell_named(&self, name: &str) -> Option<(usize, String)>;
    fn entry(&self, index: usize) -> Option<&Entry>;
    fn is_builtin(&self, index: usize) -> bool;
    fn owner(&self, _index: usize) -> Option<String> {
        None
    }
    fn has_card(&self, _index: usize) -> bool {
        true
    }
    fn spell_cache(&self) -> Option<&super::spells::SpellCache> {
        None
    }
    fn revision(&self) -> crate::design::memo::Revision;
}

#[cfg(any(test, feature = "test-support"))]
pub use splat::content::work::{EntryWork, entry_work, entry_work_done};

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
        static NONE: std::sync::LazyLock<crate::design::memo::Revision> =
            std::sync::LazyLock::new(|| crate::design::memo::Revised::new(()).revision());
        *NONE
    }
}

pub struct Origin<'a> {
    pub path: &'a str,
    pub owner: &'a str,
    pub builtin: bool,
}

pub struct RunValues {
    pub armor_class: Option<i64>,
    pub hp: Option<i64>,
    pub current_hp: Option<i64>,
    pub initiative: Option<i64>,
    pub speed: Option<String>,
}
