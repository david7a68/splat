//! The entry tile's pins: entries kept as tabs, in the tabs' order, in the tile's JSON
//! (`"pins": [ { "entry": "srd:creature/goblin", "name": "Goblin" } ]`).
//!
//! - A pin is the entry's reference ([`PinRef`]): its key when one file has that key, else its
//!   id. Only [`Pin::of`] makes one, from an entry that [`resolve`] found in one file ([`Found`]).
//! - [`resolve`] is the one way from a reference to an entry: it counts the FILES that have the
//!   key or the id (a sync conflict's copy is a second file with both), and only
//!   [`Resolved::One`] shows an entry or pins one; [`Resolved::Many`] names the files.
//! - A pin keeps every field this Splat does not know (a newer Splat's) through a write.
//! - [`Pins`] changes only through [`Pins::pin`] and [`Pins::close`]. A new pin is a [`Fresh`],
//!   which only [`Pins::fresh`] makes, after it found no tab whose pin resolves to the same
//!   entry: membership compares the resolved entry, never the saved spelling.
//! - The tab shown is a pin's reference kept in the UI state (`screen::Kept::tab`), never an
//!   index, so a close cannot leave it pointing past the tabs; [`Pins::shown`] finds it, and a
//!   reference that is no longer pinned shows the first tab.
use super::resolved::Resolved;
use crate::lookup::ContentIndex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use splat_content::content::Reference;
use std::collections::HashSet;
use std::sync::Arc;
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

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "tests read the reference's words")
    )]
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
    later: Map<String, Value>,
}

impl Pin {
    /// A pin of `one`.
    fn of(index: &ContentIndex, one: Found) -> Self {
        Self {
            entry: PinRef::of(index, one),
            name: index.items[one.at].entry.name.clone(),
            later: Map::new(),
        }
    }
}

/// A pin of an entry that no tab has yet: only [`Pins::fresh`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fresh(Pin);

impl Fresh {
    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn entry(&self) -> &PinRef {
        &self.0.entry
    }
}

/// The pins of one entry tile, in the tabs' order. No entry is pinned twice. A copy shares its
/// list until one of them changes, and two copies of one list are equal at once: a frame that
/// reads the pins and compares them with the ones it kept costs nothing for each pin.
#[derive(Clone, Debug, Default)]
pub struct Pins(Arc<Vec<Pin>>);

impl PartialEq for Pins {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for Pins {}

impl Pins {
    /// The tile's `pins` field: none when it is missing; why it cannot be read when it is not a
    /// list of pins. A reference that names one entry twice keeps the first.
    pub fn read(field: Option<&Value>) -> Result<Self, String> {
        let Some(field) = field else {
            return Ok(Self::default());
        };
        let mut read: Vec<Pin> =
            serde_json::from_value(field.clone()).map_err(|error| error.to_string())?;
        let mut seen = HashSet::new();
        read.retain(|pin| seen.insert(pin.entry.clone()));
        Ok(Self(Arc::new(read)))
    }

    /// The `pins` field as the file keeps it.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(&*self.0).expect("pins are plain data")
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Pin> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, at: usize) -> Option<&Pin> {
        self.0.get(at)
    }

    /// The place of the tab whose pin is `entry`, as it was saved (the tab shown, a close).
    pub fn position(&self, entry: &PinRef) -> Option<usize> {
        self.0.iter().position(|pin| pin.entry == *entry)
    }

    /// The place of the tab whose pin resolves to `one` now, whatever its saved spelling (a pin
    /// saved by id and the same entry found later by its key are one tab). A tile's pins are
    /// few, so this walks them.
    pub fn tab_of(&self, index: &ContentIndex, one: Found) -> Option<usize> {
        self.0.iter().position(
            |pin| matches!(pin.entry.resolve(index), Resolved::One(other) if other.id == one.id),
        )
    }

    /// A new pin of `one`, or the place of the tab that has it already.
    pub fn fresh(&self, index: &ContentIndex, one: Found) -> Result<Fresh, usize> {
        match self.tab_of(index, one) {
            Some(at) => Err(at),
            None => Ok(Fresh(Pin::of(index, one))),
        }
    }

    /// Pin `fresh` as the last tab: its place.
    pub fn pin(&mut self, fresh: Fresh) -> usize {
        let pins = Arc::make_mut(&mut self.0);
        pins.push(fresh.0);
        pins.len() - 1
    }

    /// Close the tab for `entry`: the pin taken, at its place.
    pub fn close(&mut self, entry: &PinRef) -> Option<(usize, Pin)> {
        let at = self.position(entry)?;
        Some((at, Arc::make_mut(&mut self.0).remove(at)))
    }

    /// The tab shown: the one `kept` names while it is pinned, else the first.
    pub fn shown(&self, kept: Option<&PinRef>) -> Option<usize> {
        kept.and_then(|entry| self.position(entry))
            .or_else(|| (!self.0.is_empty()).then_some(0))
    }

    /// The tab `step` places from `from` (Ctrl+Tab 1, Ctrl+Shift+Tab -1), going round.
    pub fn step(&self, from: usize, step: isize) -> Option<&Pin> {
        let count = self.0.len() as isize;
        (count > 0).then(|| &self.0[(from as isize + step).rem_euclid(count) as usize])
    }

    /// The tab shown after the tab at `at` closed: the one that took its place, else the one
    /// before it.
    pub fn after_close(&self, at: usize) -> Option<&Pin> {
        self.0.get(at).or_else(|| self.0.last())
    }
}
