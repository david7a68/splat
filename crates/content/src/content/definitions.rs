//! Whole-SRD catalogue. Structural validity and execution readiness are separate.
use super::{Entry, builtin, resource_key};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Partial,
    Specified,
    Informational,
}

/// The parts of a conversion report that decide something. `conversion_heading` reads the others.
#[derive(Debug, Clone, Deserialize)]
pub struct Conversion {
    pub status: Status,
    pub pages: Vec<u16>,
    pub engine_gaps: Vec<String>,
    pub conversion_gaps: Vec<String>,
    pub specification_sha256: Option<String>,
}

pub fn conversion(entry: &Entry) -> Result<Option<Conversion>, String> {
    let Some(value) = entry.fields.get("splat_conversion") else {
        return Ok(None);
    };
    let meta = Conversion::deserialize(value).map_err(|e| e.to_string())?;
    match meta.status {
        Status::Partial if meta.conversion_gaps.is_empty() => {
            return Err("Partial conversion requires a conversion gap".into());
        }
        Status::Specified
            if !meta.conversion_gaps.is_empty()
                || meta.engine_gaps.is_empty()
                || meta.specification_sha256.is_none() =>
        {
            return Err(
                "Specified rules need engine gaps, a fingerprint and no conversion gaps".into(),
            );
        }
        Status::Informational
            if !meta.conversion_gaps.is_empty()
                || !meta.engine_gaps.is_empty()
                || entry.fields.get("splat_actions").is_some() =>
        {
            return Err("Informational source cannot contain rule gaps or actions".into());
        }
        _ => {}
    }
    if let Some(expected) = &meta.specification_sha256 {
        let actual = super::contracts::fingerprint(&super::contracts::specification(entry)?)?;
        if &actual != expected {
            return Err("Typed specification fingerprint mismatch".into());
        }
    }
    let required: Vec<String> = entry
        .fields
        .get("splat_requires_mechanics")
        .map(Vec::<String>::deserialize)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    if meta.engine_gaps.iter().any(|g| !resource_key(g))
        || meta.engine_gaps.iter().collect::<BTreeSet<_>>()
            != required.iter().collect::<BTreeSet<_>>()
    {
        return Err("Engine gaps must match required mechanics".into());
    }
    Ok(Some(meta))
}

fn files() -> &'static HashMap<&'static Path, &'static str> {
    static FILES: OnceLock<HashMap<&Path, &str>> = OnceLock::new();
    FILES.get_or_init(|| {
        builtin::files(&splat_assets::DEFINITIONS)
            .into_iter()
            .filter(|(path, _)| path.ends_with(".md"))
            .map(|(path, bytes)| {
                (
                    Path::new(path),
                    std::str::from_utf8(bytes).expect("embedded Markdown"),
                )
            })
            .collect()
    })
}

pub fn source_file(path: &str) -> Option<&'static str> {
    files()
        .get(Path::new(path.strip_prefix("definitions/")?))
        .copied()
}
pub fn entries() -> Result<&'static [Entry], String> {
    static ENTRIES: OnceLock<Result<Vec<Entry>, String>> = OnceLock::new();
    ENTRIES
        .get_or_init(|| {
            // Read both at once without making a Rayon worker wait on a
            // OnceLock whose initializer also needs the Rayon pool.
            std::thread::scope(|scope| {
                scope.spawn(builtin::entries);
                parse_entries()
            })
        })
        .as_deref()
        .map_err(Clone::clone)
}

fn parse_entries() -> Result<Vec<Entry>, String> {
    let coverage: serde_json::Value =
        serde_json::from_str(&splat_assets::coverage()).map_err(|e| e.to_string())?;
    let records = coverage["entries"]
        .as_array()
        .ok_or("Missing coverage entries")?;
    let mut records_by_key = BTreeMap::new();
    for record in records {
        let key = record["key"].as_str().ok_or("Missing coverage key")?;
        if records_by_key.insert(key, record).is_some() {
            return Err("Duplicate coverage key".into());
        }
    }
    let mut entries = files()
        .par_iter()
        .map(|(path, source)| {
            let path = format!("definitions/{}", path.display());
            let mut entry =
                Entry::parse_embedded(&path, source).map_err(|e| format!("{path}: {e}"))?;
            let record = entry
                .key
                .as_deref()
                .and_then(|key| records_by_key.get(key))
                .ok_or("Definition missing coverage record")?;
            let mut metadata = record.as_object().ok_or("Invalid coverage record")?.clone();
            for key in ["key", "sha256"] {
                metadata.remove(key);
            }
            // In the same order in every build, whatever order the report file and serde_json's
            // `preserve_order` feature (which GPUI turns on) give its keys.
            metadata.sort_keys();
            if entry.fields.get("splat_conversion").is_some() {
                return Err("Note duplicates generated report metadata".into());
            }
            entry.fields.insert(
                serde_yaml_ng::Value::String("splat_conversion".into()),
                serde_yaml_ng::to_value(metadata).map_err(|e| e.to_string())?,
            );
            conversion(&entry)?;
            Ok(entry)
        })
        .collect::<Result<Vec<_>, String>>()?;
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_yaml_ng::Value;

    #[test]
    fn editing_body_mechanics_requires_a_new_fingerprint() {
        let mut entry = entries()
            .unwrap()
            .iter()
            .find(|e| e.name == "Fireball")
            .unwrap()
            .clone();
        entry
            .fields
            .get_mut(Value::String("splat_spell".into()))
            .unwrap()
            .as_mapping_mut()
            .unwrap()
            .insert(Value::String("level".into()), Value::Number(9.into()));
        assert!(conversion(&entry).unwrap_err().contains("fingerprint"));
    }
}
