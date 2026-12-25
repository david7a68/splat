//! Fingerprints of typed rule data.
use super::Entry;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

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
