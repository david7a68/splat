//! The entry tile's pins: entries kept as tabs, in the tabs' order, in the tile's JSON
//! (`"pins": [ { "entry": "srd:creature/goblin", "name": "Goblin" } ]`).
//!
//! - A pin is the entry's reference ([`PinRef`]): its key when it has one, else its id. Only
//!   [`PinRef::of`] (an entry) and the file make one, so a reference always names an entry the
//!   way the index finds it ([`PinRef::find`]).
//! - [`Pins`] changes only through [`Pins::pin`] and [`Pins::close`]: an entry is pinned once.
//! - The tab shown is a pin's reference kept in the UI state (`screen::Kept::tab`), never an
//!   index, so a close cannot leave it pointing past the tabs; [`Pins::shown`] finds it, and a
//!   reference that is no longer pinned shows the first tab.
use crate::lookup::ContentIndex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use splat_content::content::{Entry, Reference};
use uuid::Uuid;

/// An entry's reference as a pin keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PinRef(String);

impl PinRef {
    /// The reference of `entry`: its key when it has one (a package's entry keeps it across a
    /// new version), else its id.
    pub fn of(entry: &Entry) -> Self {
        Self(entry.key.clone().unwrap_or_else(|| entry.id.to_string()))
    }

    /// Its entry's place in `index`, while a package or the campaign gives it.
    pub fn find(&self, index: &ContentIndex) -> Option<usize> {
        let reference = match Uuid::parse_str(&self.0) {
            Ok(id) => Reference::Id(id),
            Err(_) => Reference::Key(self.0.clone()),
        };
        index.position_of(&reference)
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
}

impl Pin {
    /// A pin of `entry`.
    pub fn of(entry: &Entry) -> Self {
        Self {
            entry: PinRef::of(entry),
            name: entry.name.clone(),
        }
    }
}

/// The pins of one entry tile, in the tabs' order. No entry is pinned twice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins(Vec<Pin>);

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
        let read: Vec<Pin> =
            serde_json::from_value(field.clone()).map_err(|error| error.to_string())?;
        let mut pins = Self::default();
        for pin in read {
            pins.pin(pin);
        }
        Ok(pins)
    }

    /// The `pins` field as the file keeps it.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the write path writes the pins (step 1b)")
    )]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(&self.0).expect("pins are plain data")
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Pin> {
        self.0.iter()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "tests count the pins"))]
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
        self.0.push(pin);
        Pinned::Added(self.0.len() - 1)
    }

    /// Close the tab for `entry`: the pin taken, at its place.
    pub fn close(&mut self, entry: &PinRef) -> Option<(usize, Pin)> {
        let at = self.position(entry)?;
        Some((at, self.0.remove(at)))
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
