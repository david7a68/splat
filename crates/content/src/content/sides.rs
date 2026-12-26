//! A side's relation to the party. Other directed relations belong to the encounter note.
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    #[serde(skip)]
    Party,
    #[serde(rename = "hostile")]
    Foe,
    #[serde(rename = "neutral")]
    Neutral,
}

impl Role {
    fn builtin(name: &str) -> Option<Self> {
        if super::row_count::is_party(name) {
            Some(Self::Party)
        } else {
            (name.trim() == "enemies").then_some(Self::Foe)
        }
    }

    fn from_hostility(hostile: bool) -> Self {
        if hostile { Self::Foe } else { Self::Neutral }
    }
}

/// The menu and the roster table both accept a label, but a key always means itself.
pub fn key<'a>(names: impl Iterator<Item = &'a str>, words: &'a str) -> &'a str {
    let label = |name: &str| name.replace('_', " ").to_lowercase();
    let wanted = label(words);
    let mut fallback = None;
    for name in names {
        if name == words {
            return name;
        }
        if fallback.is_none() && label(name) == wanted {
            fallback = Some(name);
        }
    }
    fallback.unwrap_or(words)
}

pub fn custom(name: &str) -> bool {
    !name.trim().is_empty() && Role::builtin(name).is_none()
}

pub fn encounter(sides: &Mapping, name: &str) -> Role {
    Role::builtin(name).unwrap_or_else(|| {
        let hostile = sides
            .get(name.trim())
            .and_then(|s| s.get("hostile_to"))
            .and_then(Value::as_sequence)
            .is_none_or(|targets| targets.iter().any(|target| target == "party"));
        Role::from_hostility(hostile)
    })
}

fn declaration(hostile: bool) -> Value {
    let mut side = Mapping::new();
    let targets = if hostile {
        vec!["party".into()]
    } else {
        vec![]
    };
    side.insert("hostile_to".into(), Value::Sequence(targets));
    side.into()
}

pub fn include(sides: &mut Mapping, name: &str, group: &Sides) {
    let name = name.trim();
    if name.is_empty() || sides.contains_key(name) {
        return;
    }
    if custom(name) {
        set(sides, name, group.role(name) == Role::Foe);
    } else {
        sides.insert(name.into(), declaration(false));
    }
}

pub fn set(sides: &mut Mapping, name: &str, hostile: bool) {
    if !custom(name) {
        return;
    }
    if hostile {
        sides
            .entry(Value::from("party"))
            .or_insert_with(|| declaration(false));
    }
    let side = sides
        .entry(name.trim().into())
        .or_insert_with(|| declaration(hostile));
    if let Some(targets) = side.get_mut("hostile_to").and_then(Value::as_sequence_mut) {
        if !hostile {
            targets.retain(|target| target != "party");
        } else if !targets.iter().any(|target| target == "party") {
            targets.push("party".into());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sides(BTreeMap<String, Role>);

impl Sides {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        ["party", "enemies"]
            .into_iter()
            .chain(self.0.keys().map(String::as_str))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn from_encounter(sides: &Mapping) -> Self {
        Self(
            sides
                .keys()
                .filter_map(Value::as_str)
                .filter(|name| custom(name))
                .map(|name| (name.trim().to_owned(), encounter(sides, name)))
                .collect(),
        )
    }

    pub fn set(&mut self, name: &str, hostile: bool) {
        if custom(name) {
            self.0
                .insert(name.trim().to_owned(), Role::from_hostility(hostile));
        }
    }

    /// A built-in side or an explicit choice, before applying any group or default rule.
    pub fn known(&self, name: &str) -> Option<Role> {
        Role::builtin(name).or_else(|| self.0.get(name.trim()).copied())
    }

    pub fn role(&self, name: &str) -> Role {
        self.known(name).unwrap_or(Role::Foe)
    }

    pub fn joining(&self, name: &str, group: &Self) -> Role {
        self.known(name).unwrap_or_else(|| group.role(name))
    }

    pub fn admit(&mut self, name: &str, group: &Self) {
        if self.known(name).is_none() {
            self.0.insert(name.trim().to_owned(), group.role(name));
        }
    }
}
