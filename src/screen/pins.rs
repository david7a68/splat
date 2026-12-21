//! A pinned entry, and the one rule that finds its file in the index.
use super::resolved::Resolved;
use crate::lookup::ContentIndex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use splat_content::content::Reference;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PinRef(String);

/// An entry that one file gives now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    at: usize,
    id: Uuid,
}

impl Found {
    pub fn at(self) -> usize {
        self.at
    }

    pub fn id(self) -> Uuid {
        self.id
    }

    pub fn path(self, index: &ContentIndex) -> &str {
        &index.items[self.at].entry.path
    }
}

pub fn resolve(index: &ContentIndex, reference: &Reference) -> Resolved<Found> {
    let files = match reference {
        Reference::Id(id) => index.files_with_id(*id),
        Reference::Key(key) => index.files_with_key(key),
    };
    let found = |files: &[usize]| {
        Resolved::from_matches(files.iter().map(|&at| Found {
            at,
            id: index.items[at].entry.id,
        }))
    };
    match files {
        [at] => found(index.files_with_id(index.items[*at].entry.id)),
        files => found(files),
    }
}

pub fn resolve_at(index: &ContentIndex, at: usize) -> Resolved<Found> {
    resolve(
        index,
        &Reference::Id(index.items[index.entry_of(at)].entry.id),
    )
}

impl PinRef {
    /// The key while one file has it, since it lives through a new package version, else the id.
    fn of(index: &ContentIndex, one: Found) -> Self {
        let entry = &index.items[one.at].entry;
        match &entry.key {
            Some(key) if index.files_with_key(key).len() == 1 => Self(key.clone()),
            _ => Self(entry.id.to_string()),
        }
    }

    pub fn resolve(&self, index: &ContentIndex) -> Resolved<Found> {
        let reference = match Uuid::parse_str(&self.0) {
            Ok(id) => Reference::Id(id),
            Err(_) => Reference::Key(self.0.clone()),
        };
        resolve(index, &reference)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub entry: PinRef,
    pub name: String,
    /// Fields that this Splat does not know.
    #[serde(flatten)]
    pub(super) later: Map<String, Value>,
}

impl Pin {
    pub fn of(index: &ContentIndex, one: Found) -> Self {
        Self {
            entry: PinRef::of(index, one),
            name: index.items[one.at].entry.name.clone(),
            later: Map::new(),
        }
    }
}
