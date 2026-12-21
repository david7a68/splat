//! Data-only contracts for unavailable SRD adapters. Declarations cannot execute.
use super::{Entry, resource_key};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub id: String,
    pub inputs: BTreeMap<String, Input>,
    pub outputs: Vec<String>,
    pub events: Vec<String>,
    pub capabilities: Vec<String>,
}

impl Interface {
    pub fn validate(&self) -> Result<(), String> {
        if !resource_key(&self.id) || self.capabilities.is_empty() {
            return Err("Contract requires an ID and engine capabilities".into());
        }
        const TYPES: &str = "participant participant_list item_instance item_list object object_list location location_list integer number boolean choice effect resolution event campaign duration definition definition_list text";
        for (name, input) in &self.inputs {
            if !super::local_key(name) || !TYPES.split_whitespace().any(|t| t == input.kind) {
                return Err(format!("Invalid contract input {name}: {}", input.kind));
            }
        }
        if self
            .outputs
            .iter()
            .chain(&self.events)
            .chain(&self.capabilities)
            .any(|v| v.trim().is_empty())
        {
            return Err("Empty contract interface name".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registry {
    pub format: u32,
    pub contracts: Vec<Contract>,
}

#[derive(Deserialize)]
pub(super) struct Contract {
    pub definition: String,
    pub specification_sha256: String,
    pub implemented: bool,
    pub citations: Vec<String>,
    #[serde(rename = "schema")]
    _schema: serde::de::IgnoredAny,
    #[serde(rename = "research_path")]
    _research: String,
    #[serde(rename = "source_sha256")]
    _source: String,
    #[serde(flatten)]
    pub interface: Interface,
}

pub fn declarations(entry: &Entry) -> Result<Vec<Interface>, String> {
    let Some(value) = entry.fields.get("splat_contracts") else {
        return Ok(vec![]);
    };
    let interfaces: Vec<Interface> =
        Vec::<Interface>::deserialize(value).map_err(|e| e.to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    for interface in &interfaces {
        interface.validate()?;
        if !seen.insert(&interface.id) {
            return Err("Duplicate contract declaration".into());
        }
    }
    Ok(interfaces)
}

pub fn specification(entry: &Entry) -> Result<Json, String> {
    let mut fields = serde_json::Map::new();
    for (key, value) in entry.fields.iter() {
        let key = key.as_str().ok_or("Schema field name must be a string")?;
        if key.starts_with("splat_")
            && !super::IDENTITY_FIELDS.contains(&key)
            && ![
                "splat_reading",
                "splat_conversion",
                "splat_requires_mechanics",
                "splat_contracts",
            ]
            .contains(&key)
        {
            fields.insert(
                key.into(),
                serde_json::to_value(value).map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(Json::Object(fields))
}

pub fn fingerprint(value: &Json) -> Result<String, String> {
    let mut sorted = value.clone();
    sorted.sort_all_objects();
    let bytes = serde_json::to_vec(&sorted).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn fingerprint_is_stable_across_mapping_order() {
        assert_eq!(
            fingerprint(&json!({"b": 2, "a": "é"})).unwrap(),
            fingerprint(&json!({"a": "é", "b": 2})).unwrap()
        );
    }
}
