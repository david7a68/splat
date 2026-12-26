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

/// The level belongs beside the condition, even in a grid with a separate control for the number.
pub fn condition_label(name: &str, level: Option<impl std::fmt::Display>) -> String {
    match (name, level) {
        ("Exhaustion", Some(level)) => format!("Exhaustion {level}"),
        _ => name.to_owned(),
    }
}

/// The level after the word `Exhaustion`, as in `(2)`, `level 2` or `: 2`, and the words after its
/// number. A number of rounds or of another unit of time is one of the words, as in
/// `Exhaustion 5 minutes`.
fn exhaustion_parts(condition: &str) -> Option<(Option<u8>, &str)> {
    let (name, words) = condition.trim().split_at_checked("Exhaustion".len())?;
    if !name.eq_ignore_ascii_case("Exhaustion") {
        return None;
    }
    let marks = [' ', '\t', '(', ':'];
    let rest = words.trim_start_matches(marks);
    let named = rest.split_at_checked("level".len());
    let named = named.filter(|(word, _)| word.eq_ignore_ascii_case("level"));
    let rest = named.map_or(rest, |(_, rest)| rest.trim_start_matches(marks));
    let end = rest.find(|c: char| !c.is_ascii_digit());
    let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
    let next = after
        .trim_start()
        .split(|c: char| !c.is_alphabetic())
        .next();
    let next = next.unwrap_or("").to_ascii_lowercase();
    let units = ["round", "turn", "minute", "hour", "day", "week"];
    let time = named.is_none() && units.contains(&next.strip_suffix('s').unwrap_or(&next));
    if number.is_empty() || time {
        return Some((None, words));
    }
    let level = number.parse().ok().filter(|level| (1..=6).contains(level));
    Some((level, after))
}

/// The level of exhaustion that a condition's name says. Without a level it is 1.
pub fn exhaustion(condition: &str) -> Option<u8> {
    exhaustion_parts(condition).map(|(level, _)| level.unwrap_or(1))
}

/// Whether the name says more than its level, as `Exhaustion (2) from the march` does.
pub fn exhaustion_says_more(condition: &str) -> bool {
    let more = |words: &str| !words.trim_matches([' ', '(', ')']).is_empty();
    exhaustion_parts(condition).is_some_and(|(_, words)| more(words))
}

/// The level that the name gives, when it says nothing more.
pub fn exhaustion_alone(condition: &str) -> Option<u8> {
    let (level, _) = exhaustion_parts(condition)?;
    level.filter(|_| !exhaustion_says_more(condition))
}

/// The official condition that the name says, with or without more words in brackets after it.
pub fn official_condition(condition: &str) -> Option<&'static str> {
    let name = match exhaustion(condition) {
        Some(_) => "Exhaustion",
        None => condition.split(" (").next()?.trim(),
    };
    let mut official = CONDITIONS.iter().map(|(_, official)| *official);
    official.find(|official| official.eq_ignore_ascii_case(name))
}

/// Whether the name has a number that is no level, as `Exhaustion 7` and `Exhaustion 2 days` do.
pub fn exhaustion_misses(condition: &str) -> bool {
    let number = condition.contains(|c: char| c.is_ascii_digit());
    number && exhaustion_parts(condition).is_some_and(|(level, _)| level.is_none())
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
