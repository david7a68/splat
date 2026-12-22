use serde::{Deserialize, Deserializer, Serialize};
use serde_yaml_ng::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RowCount(u64);

impl RowCount {
    pub const ONE: Self = Self(1);

    pub fn new(count: u64) -> Self {
        Self(count.clamp(1, super::encounter_group::MAX_COUNT))
    }

    pub fn is_one(&self) -> bool {
        self.0 == 1
    }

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

pub fn is_party(side: &str) -> bool {
    side.trim() == "party"
}

pub fn side_of(slot: &Value) -> &str {
    slot.get("overrides")
        .and_then(|overrides| overrides.get("side"))
        .or_else(|| slot.get("side"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

pub fn participants(roster: &[Value]) -> u64 {
    roster
        .iter()
        .map(|slot| {
            let count = slot["count"].as_u64().map_or(RowCount::ONE, RowCount::new);
            count.brings(side_of(slot))
        })
        .sum()
}
