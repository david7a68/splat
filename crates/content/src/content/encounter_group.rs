use super::Yaml;
use super::{Entry, Reference, overrides::Overrides, resource_key};
use serde_yaml_ng::{Mapping, Value};
use uuid::Uuid;

pub fn roster(encounter: &Entry) -> impl Iterator<Item = &Value> {
    let (field, members) = match encounter.kind.as_str() {
        "encounter_group" => ("splat_encounter_group", "members"),
        _ => ("splat_encounter", "roster"),
    };
    encounter
        .fields
        .get(field)
        .and_then(|setup| setup[members].as_sequence())
        .into_iter()
        .flatten()
}

pub fn roster_npcs(encounter: &Entry) -> impl Iterator<Item = Uuid> + '_ {
    roster(encounter).filter_map(|slot| npc_id(slot.as_mapping()?))
}

pub fn roster_creatures(encounter: &Entry) -> impl Iterator<Item = Uuid> + '_ {
    roster(encounter).filter_map(|slot| Uuid::parse_str(slot["creature"]["id"].as_str()?).ok())
}

/// A link without an ID can make the whole list of requirements unknown.
/// Keep the IDs on other rows for repair advice without declaring the list complete.
pub fn roster_links(
    encounter: &Entry,
    requirements_known: bool,
) -> impl Iterator<Item = Uuid> + '_ {
    let missing = (!requirements_known).then(|| roster_creatures(encounter));
    roster_npcs(encounter).chain(missing.into_iter().flatten())
}

/// The IDs of required entries and NPCs named by the roster.
pub fn encounter_targets(encounter: &Entry) -> impl Iterator<Item = Uuid> + '_ {
    let required = super::required_references(encounter).or_stop().ok();
    let links = roster_links(encounter, required.is_some());
    let ids = required
        .into_iter()
        .flatten()
        .filter_map(|reference| match reference {
            Reference::Id(id) => Some(id),
            _ => None,
        });
    ids.chain(links)
}

pub const MAX_COUNT: u64 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct EncounterGroup {
    pub encounter: Option<Uuid>,
    pub members: Vec<Reference>,
}

fn only_fields(map: &Mapping, allowed: &[&str], what: &str) -> Result<(), String> {
    for key in map.keys() {
        let name = key.as_str().unwrap_or("");
        if !allowed.contains(&name) {
            return Err(format!(
                "{what}: unknown field {name}. Use: {}.",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn creature(what: &str, value: &Value) -> Result<Reference, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| format!("{what} needs one creature reference."))?;
    only_fields(map, &["id", "key", "link"], what)?;
    if map.get("link").is_some_and(|link| !link.is_string()) {
        return Err(format!("{what}: a link must be text."));
    }
    let invalid = || format!("{what} needs exactly one valid id or key.");
    match (map.get("id"), map.get("key")) {
        (Some(id), None) => id
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
            .filter(|id| !id.is_nil())
            .map(Reference::Id)
            .ok_or_else(invalid),
        (None, Some(key)) => key
            .as_str()
            .filter(|key| resource_key(key))
            .map(|key| Reference::Key(key.to_owned()))
            .ok_or_else(invalid),
        (None, None) if map.field("link").as_str().is_some() => Ok(Reference::Id(Uuid::nil())),
        _ => Err(invalid()),
    }
}

fn encounter(value: &Value) -> Result<Uuid, String> {
    const INVALID: &str = "This group’s encounter needs one valid id.";
    let map = value.as_mapping().ok_or(INVALID)?;
    only_fields(map, &["id", "link"], "This group’s encounter")?;
    if map.get("link").is_some_and(|link| !link.is_string()) {
        return Err("This group’s encounter: a link must be text.".into());
    }
    map.field("id")
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .filter(|id| !id.is_nil())
        .ok_or_else(|| INVALID.to_owned())
}

/// The person in a group member or encounter slot. Its creature ID names
/// the stat block and is independent of this link.
pub fn npc_id(fields: &Mapping) -> Option<Uuid> {
    Uuid::parse_str(fields.get("npc_id")?.as_str()?)
        .ok()
        .filter(|id| !id.is_nil())
}

fn member(number: usize, value: &Value) -> Result<Reference, String> {
    let what = format!("Member {number}");
    let map = value
        .as_mapping()
        .ok_or_else(|| format!("{what} must be a mapping."))?;
    only_fields(map, &["creature", "count", "overrides", "npc_id"], &what)?;
    if map.contains_key("npc_id") && npc_id(map).is_none() {
        return Err(format!("{what}: invalid NPC id."));
    }
    let reference = map
        .get("creature")
        .ok_or_else(|| format!("{what} needs a creature."))?;
    let creature = creature(&what, reference)?;
    if let Some(count) = map.get("count")
        && !count
            .as_u64()
            .is_some_and(|count| (1..=MAX_COUNT).contains(&count))
    {
        return Err(format!("{what}: count must be from 1 to {MAX_COUNT}."));
    }
    if let Some(overrides) = map.get("overrides") {
        let overrides = overrides
            .as_mapping()
            .ok_or_else(|| format!("{what}: overrides must be a mapping."))?;
        Overrides::parse(overrides).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(creature)
}

impl EncounterGroup {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let map = value
            .as_mapping()
            .ok_or("splat_encounter_group must be a mapping")?;
        only_fields(
            map,
            &["side", "sides", "encounter", "members"],
            "This group",
        )?;
        map.field("side")
            .as_str()
            .filter(|side| !side.trim().is_empty())
            .ok_or("This group needs a default side.")?;
        let members = map
            .field("members")
            .as_sequence()
            .filter(|members| !members.is_empty())
            .ok_or("This group is empty. Add at least one creature.")?;
        if let Some(sides) = map.get("sides") {
            serde_yaml_ng::from_value::<super::sides::Sides>(sides.clone())
                .map_err(|e| format!("Invalid group sides: {e}"))?;
        }
        Ok(Self {
            encounter: map.get("encounter").map(encounter).transpose()?,
            members: members
                .iter()
                .enumerate()
                .map(|(index, value)| member(index + 1, value))
                .collect::<Result<_, _>>()?,
        })
    }

    pub fn of(entry: &Entry) -> Result<Self, String> {
        let value = entry
            .fields
            .get("splat_encounter_group")
            .ok_or("Missing splat_encounter_group")?;
        Self::parse(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn note(group: &str) -> Result<Entry, String> {
        Entry::parse(
            "group.md",
            &crate::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Rival team\nsplat_encounter_group: {group}\n",
                    Uuid::new_v4()
                ),
                "\nThey arrive through the east gate.\n",
            )?,
        )
    }

    #[test]
    fn a_group_note_keeps_its_order_and_notes() {
        let id = Uuid::new_v4();
        let entry = note(&format!(
            "{{side: rivals, members: [{{creature: {{key: 'dnd2024:creatures/goblin_warrior'}}, count: 3}}, {{creature: {{id: {id}}}, overrides: {{max_hp: {{add: 10}}}}}}]}}"
        ))
        .unwrap();
        let group = EncounterGroup::of(&entry).unwrap();
        assert_eq!(group.members[1], Reference::Id(id));
        assert!(entry.body.contains("east gate"));
        assert_eq!(group.encounter, None, "for any encounter, unless it says");
    }

    #[test]
    fn a_group_that_names_the_wrong_kind_of_note_is_reported() {
        let mut group = note(
            "{side: enemies, members: [{creature: {key: 'dnd2024:creatures/goblin_warrior'}}]}",
        )
        .unwrap();
        let mut other = group.clone();
        other.id = Uuid::new_v4();
        let id = other.id.to_string();
        let model = group.fields.get_mut("splat_encounter_group").unwrap();
        model["encounter"]["id"] = id.clone().into();
        model["members"][0]["creature"] =
            serde_yaml_ng::from_str(&format!("{{id: {id}}}")).unwrap();
        let errors = crate::content::validate(&[group, other]).errors;
        for words in [
            "must reference an encounter entry",
            "must reference a creature entry",
        ] {
            assert!(
                errors.iter().any(|e| e.message.contains(words)),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn an_invalid_group_is_refused_in_words() {
        let id = Uuid::new_v4();
        for (group, words) in [
            ("{}".to_owned(), "default side"),
            ("{side: enemies}".to_owned(), "empty"),
            ("{side: enemies, members: []}".to_owned(), "empty"),
            ("{side: ' ', members: []}".to_owned(), "default side"),
            ("{side: enemies, members: [3]}".to_owned(), "Member 1"),
            (
                "{side: enemies, members: [{count: 2}]}".to_owned(),
                "needs a creature",
            ),
            (
                format!("{{side: enemies, members: [{{creature: {{id: {id}}}, count: 0}}]}}"),
                "count must be",
            ),
            (
                format!("{{side: enemies, members: [{{creature: {{id: {id}}}, count: 101}}]}}"),
                "count must be",
            ),
            (
                format!("{{side: enemies, members: [{{creature: {{id: {id}}}, level: 3}}]}}"),
                "unknown field",
            ),
            (
                format!(
                    "{{side: enemies, members: [{{creature: {{id: {id}}}}}, {{creature: {{id: {id}}}, overrides: {{max_hp: {{set: 0}}}}}}]}}"
                ),
                "Member 2: max_hp",
            ),
            (
                format!("{{side: enemies, extra: 1, members: [{{creature: {{id: {id}}}}}]}}"),
                "unknown field",
            ),
            (
                format!("{{side: enemies, members: [{{creature: [{{id: {id}}}]}}]}}"),
                "one creature reference",
            ),
            (
                format!("{{side: enemies, members: [{{creature: {{wrap: {{id: {id}}}}}}}]}}"),
                "unknown field",
            ),
            (
                format!("{{side: enemies, members: [{{creature: {{key: {id}}}}}]}}"),
                "valid id or key",
            ),
        ] {
            let error = note(&group).unwrap_err();
            assert!(error.contains(words), "{group}: {error}");
        }
    }
}
