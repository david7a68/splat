//! How many of its creature an encounter's roster row brings to a fight: its Count. This is the
//! one reading of it. A party row brings its one character, whatever its Count says; any other
//! row brings its Count, from 1 to `encounter_group::MAX_COUNT`.
use serde::{Deserialize, Deserializer, Serialize};
use serde_yaml_ng::Value;

/// A roster row's Count as the note holds it. Only `brings` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RowCount(u64);

impl RowCount {
    /// A row with no Count of its own.
    pub const ONE: Self = Self(1);

    /// A Count, kept from 1 to `encounter_group::MAX_COUNT`.
    pub fn new(count: u64) -> Self {
        Self(count.clamp(1, super::encounter_group::MAX_COUNT))
    }

    /// Whether the row has no Count of its own (the note writes none).
    pub fn is_one(&self) -> bool {
        self.0 == 1
    }

    /// How many of its creature a row on `side` brings: 1 on the party's side.
    pub fn brings(self, side: &str) -> u64 {
        if is_party(side) { 1 } else { self.0 }
    }
}

impl Default for RowCount {
    fn default() -> Self {
        Self::ONE
    }
}

impl<'de> Deserialize<'de> for RowCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        u64::deserialize(deserializer).map(Self::new)
    }
}

/// Whether `side` is the party's.
pub fn is_party(side: &str) -> bool {
    side.trim() == "party"
}

/// The side a roster row (`splat_encounter.roster`'s item) fights on: its change's, else its own.
pub fn side_of(slot: &Value) -> &str {
    slot.get("overrides")
        .and_then(|overrides| overrides.get("side"))
        .or_else(|| slot.get("side"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// How many creatures a roster (`splat_encounter.roster`) brings to a fight: each row's
/// `RowCount::brings`.
pub fn participants(roster: &[Value]) -> u64 {
    roster
        .iter()
        .map(|slot| {
            let count = slot
                .get("count")
                .and_then(Value::as_u64)
                .map_or(RowCount::ONE, RowCount::new);
            count.brings(side_of(slot))
        })
        .sum()
}
