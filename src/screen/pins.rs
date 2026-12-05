//! A pinned entry and the one rule for resolving it to a file in the content index.
use super::resolved::Resolved;
use crate::lookup::ContentIndex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use splat_content::content::Reference;
use std::collections::HashSet;
use uuid::Uuid;

/// An entry's reference as a pin keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PinRef(String);

/// An entry in one file of Lookup's index: only [`resolve`] makes one, so a [`Resolved::One`]
/// of it is an entry that one file gives now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    at: usize,
    id: Uuid,
}

impl Found {
    /// Its place in the index.
    pub fn at(self) -> usize {
        self.at
    }

    /// Its id.
    pub fn id(self) -> Uuid {
        self.id
    }

    /// The file that gives it.
    pub fn path(self, index: &ContentIndex) -> &str {
        &index.items[self.at].entry.path
    }
}

/// The one way from a reference to an entry: the files that have it, counted; for one file, the
/// files that have its id too, so a copy with the same key and id is seen.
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

/// What the entry at `at` in `index` (a result, a link's target) resolves to.
pub fn resolve_at(index: &ContentIndex, at: usize) -> Resolved<Found> {
    resolve(
        index,
        &Reference::Id(index.items[index.entry_of(at)].entry.id),
    )
}

impl PinRef {
    /// The reference of `one`: its key while one file has it (a package's entry keeps its key
    /// across a new version), else its id.
    fn of(index: &ContentIndex, one: Found) -> Self {
        let entry = &index.items[one.at].entry;
        match &entry.key {
            Some(key) if index.files_with_key(key).len() == 1 => Self(key.clone()),
            _ => Self(entry.id.to_string()),
        }
    }

    /// What it names in `index` now ([`resolve`]).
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

/// One pin: the entry's reference, and its name when it was pinned, so a tab whose entry no
/// package gives says what is missing by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub entry: PinRef,
    pub name: String,
    /// Every field this Splat does not know, written back as it was read.
    #[serde(flatten)]
    pub(super) later: Map<String, Value>,
}

impl Pin {
    /// A pin of `one`.
    pub fn of(index: &ContentIndex, one: Found) -> Self {
        Self {
            entry: PinRef::of(index, one),
            name: index.items[one.at].entry.name.clone(),
            later: Map::new(),
        }
    }
}

/// The v1 migration keeps the first pin for each saved reference.
pub(super) fn read_legacy(field: Option<&Value>) -> Result<Vec<Pin>, String> {
    let Some(field) = field else {
        return Ok(Vec::new());
    };
    let mut pins: Vec<Pin> =
        serde_json::from_value(field.clone()).map_err(|error| error.to_string())?;
    let mut seen = HashSet::new();
    pins.retain(|pin| seen.insert(pin.entry.clone()));
    Ok(pins)
}
