use serde::{Deserialize, Deserializer, Serialize};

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

    pub fn get(self) -> u64 {
        self.0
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
