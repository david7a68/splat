//! Whole-SRD catalogue. Structural validity and execution readiness are separate.
use super::contracts::Registry;
use super::{Entry, Yaml, builtin, resource_key};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Partial,
    Specified,
    Informational,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LineSpan {
    first: usize,
    count: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Conversion {
    pub status: Status,
    pub category: String,
    pub source_sha256: String,
    pub source_path: String,
    pub pages: Vec<u16>,
    pub engine_gaps: Vec<String>,
    pub conversion_gaps: Vec<String>,
    pub execution_profiles: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_span: Option<LineSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spans: Option<Vec<LineSpan>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specification_sha256: Option<String>,
}

pub fn conversion(entry: &Entry) -> Result<Option<Conversion>, String> {
    let Some(value) = entry.fields.get("splat_conversion") else {
        return Ok(None);
    };
    let meta = Conversion::deserialize(value).map_err(|e| e.to_string())?;
    if meta.pages.is_empty() || meta.pages.iter().any(|p| !(1..=364).contains(p)) {
        return Err("Conversion has invalid SRD pages".into());
    }
    if meta.source_sha256.len() != 64 || !meta.source_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Conversion requires SHA256 provenance".into());
    }
    if meta.source_path.is_empty() || meta.category.is_empty() {
        return Err("Conversion requires source and category".into());
    }
    if meta.line_span.is_some() && meta.line_spans.is_some() {
        return Err("Conversion must use line_span or line_spans, not both".into());
    }
    if let Some(spans) = &meta.line_spans
        && (spans.is_empty()
            || spans.iter().any(|s| s.count == 0)
            || spans.windows(2).any(|pair| {
                pair[0]
                    .first
                    .checked_add(pair[0].count)
                    .is_none_or(|end| end > pair[1].first)
            }))
    {
        return Err("Invalid disjoint source line spans".into());
    }
    match meta.status {
        Status::Partial if meta.conversion_gaps.is_empty() => {
            return Err("Partial conversion requires a conversion gap".into());
        }
        Status::Specified if !meta.conversion_gaps.is_empty() || meta.engine_gaps.is_empty() => {
            return Err(
                "Specified contract must have no conversion gaps and declare engine gaps".into(),
            );
        }
        Status::Informational
            if !meta.conversion_gaps.is_empty() || !meta.engine_gaps.is_empty() =>
        {
            return Err("Informational source cannot contain rule gaps".into());
        }
        _ => {}
    }
    let declarations = super::contracts::declarations(entry)?;
    if meta.status == Status::Specified
        && (declarations.is_empty()
            || meta.research_path.is_none()
            || meta.specification_sha256.is_none())
    {
        return Err("Researched rules require a typed contract interface".into());
    }
    if meta.status == Status::Informational
        && (!declarations.is_empty() || entry.fields.get("splat_actions").is_some())
    {
        return Err("Informational source cannot declare actions or implementations".into());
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
    if declarations
        .iter()
        .any(|contract| !required.contains(&contract.id))
    {
        return Err("Contract implementation missing from required mechanics".into());
    }
    if meta.execution_profiles.iter().any(|k| !resource_key(k)) {
        return Err("Invalid execution profile key".into());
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
    let (coverage, registry) = rayon::join(
        || serde_json::from_str::<serde_json::Value>(&splat_assets::coverage()),
        || serde_json::from_str::<Registry>(&splat_assets::contracts()),
    );
    let registry = registry.map_err(|e| e.to_string())?;
    let coverage = coverage.map_err(|e| e.to_string())?;
    if registry.format != 2 {
        return Err("Unsupported contract registry".into());
    }
    let records = coverage["entries"]
        .as_array()
        .ok_or("Missing coverage entries")?;
    let interfaces: BTreeMap<_, _> = registry
        .contracts
        .iter()
        .map(|c| (c.definition.as_str(), c))
        .collect();
    let mut records_by_key = BTreeMap::new();
    for record in records {
        let key = record["key"].as_str().ok_or("Missing coverage key")?;
        if records_by_key.insert(key, record).is_some() {
            return Err("Duplicate coverage key".into());
        }
    }
    if interfaces.len() != registry.contracts.len() {
        return Err("Duplicate contract definition".into());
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
            if record["id"] != entry.id.to_string() {
                return Err("Report identity mismatch".into());
            }
            let mut metadata = record.as_object().ok_or("Invalid coverage record")?.clone();
            for key in ["key", "id", "path", "source", "sha256"] {
                metadata.remove(key);
            }
            // In the same order in every build, whatever order the report file and serde_json's
            // `preserve_order` feature (which GPUI turns on) give its keys.
            metadata.sort_keys();
            if entry.fields.get("splat_conversion").is_some()
                || entry.fields.get("splat_contracts").is_some()
            {
                return Err("Note duplicates generated report metadata".into());
            }
            entry.fields.insert(
                serde_yaml_ng::Value::String("splat_conversion".into()),
                serde_yaml_ng::to_value(metadata).map_err(|e| e.to_string())?,
            );
            if let Some(contract) = entry.key.as_deref().and_then(|key| interfaces.get(key)) {
                if contract.implemented
                    || contract.citations.is_empty()
                    || entry.fields.rule_implementation() != Some(&contract.interface.id)
                    || entry.fields.field("splat_conversion")["specification_sha256"].as_str()
                        != Some(&contract.specification_sha256)
                {
                    return Err(format!("{path}: contract differs from its definition"));
                }
                entry.fields.insert(
                    "splat_contracts".into(),
                    serde_yaml_ng::to_value([&contract.interface]).map_err(|e| e.to_string())?,
                );
            }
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
    fn every_builtin_name_starts_with_a_word() {
        let numbered: Vec<&str> = entries()
            .unwrap()
            .iter()
            .map(|entry| entry.name.as_str())
            // A quoted title (`“The Next Dawn”`) starts with its first word.
            .filter(|name| {
                !name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .is_some_and(char::is_alphabetic)
            })
            .collect();
        assert_eq!(numbered, Vec::<&str>::new());
        // Each step keeps its printed name as an alias, on its own id, so a link by it opens it.
        for (old, id) in [
            (
                "1: Choose Abilities",
                "00f66409-316e-5ce6-805a-8f00df17b893",
            ),
            ("2: Choose a Feat", "a8237060-0ccc-59a5-8e75-f13f410956f1"),
            (
                "3: Choose Skill Proficiencies",
                "cf3565a4-1d71-5569-b07d-9bc6b80a4329",
            ),
            (
                "4: Choose a Tool Proficiency",
                "7ee7b424-c870-5191-9014-f20da4182cf3",
            ),
            (
                "5: Choose Equipment",
                "26ea07ed-dd70-53d2-909f-323829f0c8fb",
            ),
        ] {
            let named: Vec<_> = entries()
                .unwrap()
                .iter()
                .filter(|entry| super::super::formats::aliases(entry).contains(&old))
                .map(|entry| (entry.id.to_string(), entry.name.clone()))
                .collect();
            assert_eq!(named.len(), 1, "{old}: {named:?}");
            assert_eq!(named[0].0, id, "{old}");
            assert!(
                named[0].1.starts_with("Creating a Background, Step "),
                "{old}"
            );
        }
    }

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
