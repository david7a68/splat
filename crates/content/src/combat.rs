//! The note fields shared by character sheets and the rules interpreter.
use serde::{Deserialize, Serialize};

/// D&D Beyond condition IDs and the names used by Lookup and fights.
pub const CONDITIONS: [(u64, &str); 15] = [
    (1, "Blinded"),
    (2, "Charmed"),
    (3, "Deafened"),
    (4, "Exhaustion"),
    (5, "Frightened"),
    (6, "Grappled"),
    (7, "Incapacitated"),
    (8, "Invisible"),
    (9, "Paralyzed"),
    (10, "Petrified"),
    (11, "Poisoned"),
    (12, "Prone"),
    (13, "Restrained"),
    (14, "Stunned"),
    (15, "Unconscious"),
];

/// The number after the word `Exhaustion`, and the words after that.
fn exhaustion_parts(condition: &str) -> Option<(&str, &str)> {
    let (word, rest) = condition.trim().split_at_checked("Exhaustion".len())?;
    let rest = rest.trim_start().trim_start_matches('(').trim_start();
    let end = rest.find(|c: char| !c.is_ascii_digit());
    word.eq_ignore_ascii_case("Exhaustion")
        .then(|| rest.split_at(end.unwrap_or(rest.len())))
}

/// The level of exhaustion that a condition's name says. The bare word is level 1.
pub fn exhaustion(condition: &str) -> Option<u8> {
    exhaustion_parts(condition).map(|(level, _)| level.parse().unwrap_or(1))
}

/// Whether the name says more than its level, as `Exhaustion (2) from the march` does.
pub fn exhaustion_says_more(condition: &str) -> bool {
    exhaustion_parts(condition).is_some_and(|(_, words)| !words.trim_matches([' ', ')']).is_empty())
}

pub const ABILITIES: [&str; 6] = [
    "strength",
    "dexterity",
    "constitution",
    "intelligence",
    "wisdom",
    "charisma",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stat {
    pub value: i64,
    pub unit: Option<String>,
    #[serde(default)]
    pub includes: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creature {
    pub size: String,
    #[serde(rename = "type")]
    pub creature_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub zero_hp: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    pub name: String,
    pub max: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<i64>,
}
