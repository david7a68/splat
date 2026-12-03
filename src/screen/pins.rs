//! The entry tile's pins: entries kept as tabs, in the tabs' order, in the tile's JSON
//! (`"pins": [ { "entry": "srd:creature/goblin", "name": "Goblin" } ]`).
//!
//! - A pin is the entry's reference ([`PinRef`]): its key when that key names this one entry,
//!   else its id. Only [`PinRef::of`] (a place in Lookup's index) and the file make one, so a
//!   new reference never names a key that two files share; [`PinRef::find`] says when a kept one
//!   does ([`Found::Shared`]), and never guesses between them.
//! - A pin keeps every field this Splat does not know (a newer Splat's) through a write.
//! - [`Pins`] changes only through [`Pins::pin`] and [`Pins::close`]: an entry is pinned once.
//! - The tab shown is a pin's reference kept in the UI state (`screen::Kept::tab`), never an
//!   index, so a close cannot leave it pointing past the tabs; [`Pins::shown`] finds it, and a
//!   reference that is no longer pinned shows the first tab.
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

/// What a pin's reference names in Lookup's index now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The entry at this place.
    At(usize),
    /// A key that more than one file has: none of them is shown.
    Shared,
    /// No package and no note of the campaign gives it.
    Missing,
}

impl PinRef {
    /// The reference of the entry at `at` in `index`: its key while no other entry has it (a
    /// package's entry keeps its key across a new version), else its id.
    pub fn of(index: &ContentIndex, at: usize) -> Self {
        let entry = &index.items[index.entry_of(at)].entry;
        match &entry.key {
            Some(key) if !index.key_is_shared(key) => Self(key.clone()),
            _ => Self(entry.id.to_string()),
        }
    }

    /// What it names in `index` now.
    pub fn find(&self, index: &ContentIndex) -> Found {
        let reference = match Uuid::parse_str(&self.0) {
            Ok(id) => Reference::Id(id),
            Err(_) if index.key_is_shared(&self.0) => return Found::Shared,
            Err(_) => Reference::Key(self.0.clone()),
        };
        index
            .position_of(&reference)
            .map_or(Found::Missing, Found::At)
    }

    /// The place `find` gives, when it names one entry.
    pub fn at(&self, index: &ContentIndex) -> Option<usize> {
        match self.find(index) {
            Found::At(at) => Some(at),
            Found::Shared | Found::Missing => None,
        }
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
    /// A pin of the entry at `at` in `index`.
    pub fn of(index: &ContentIndex, at: usize) -> Self {
        Self {
            entry: PinRef::of(index, at),
            name: index.items[index.entry_of(at)].entry.name.clone(),
            later: Map::new(),
        }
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

/// What [`Pins::pin`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pinned {
    /// A new last tab, at this place.
    Added(usize),
    /// The entry was pinned already, at this place: it is shown, not pinned twice.
    Already(usize),
}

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

    /// The place of the tab for `entry`.
    pub fn position(&self, entry: &PinRef) -> Option<usize> {
        self.0.iter().position(|pin| pin.entry == *entry)
    }

    /// Pin `pin` as the last tab, unless its entry is pinned already.
    pub fn pin(&mut self, pin: Pin) -> Pinned {
        if let Some(at) = self.position(&pin.entry) {
            return Pinned::Already(at);
        }
        let pins = Arc::make_mut(&mut self.0);
        pins.push(pin);
        Pinned::Added(pins.len() - 1)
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
