use super::{Reference, field_references};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_yaml_ng::{Mapping, Value, mapping::Index};
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

/// Parsed note fields, shared until a caller edits its copy.
#[derive(Clone, Debug)]
pub struct Fields(Backing);

#[derive(Clone, Debug)]
enum Backing {
    Parsed(Arc<Mapping>),
    Packed(Arc<Packed>),
}

/// Rule mechanics, declared interfaces and coverage reports take more space as YAML nodes.
/// The catalogue can still look up ordinary fields and dependencies without expanding them.
#[derive(Debug)]
struct Packed {
    properties: Mapping,
    encoded: Mapping,
    positions: Vec<usize>,
    rule_implementation: Option<Box<str>>,
    conversion_category: Option<Box<str>>,
    conversion_parent: Option<Box<str>>,
    conversion_first_line: Option<u64>,
    references: Result<Vec<Reference>, String>,
    expanded: OnceLock<Mapping>,
}

/// The parts of a definition's coverage report that list headings use.
#[derive(Default)]
pub struct ConversionHeading<'a> {
    pub category: Option<&'a str>,
    pub parent: Option<&'a str>,
    pub first_line: Option<u64>,
}

impl Packed {
    fn mapping(&self) -> &Mapping {
        self.expanded.get_or_init(|| self.expand())
    }

    fn expand(&self) -> Mapping {
        let mut mapping = Mapping::with_capacity(self.properties.len() + self.encoded.len());
        for (key, value, encoded) in ordered_fields(&self.properties, Some(self)) {
            let value = if encoded {
                serde_yaml_ng::from_str(value.as_str().unwrap())
                    .expect("a value encoded from the bundled rules")
            } else {
                value.clone()
            };
            mapping.insert(key.clone(), value);
        }
        mapping
    }
}

fn ordered_fields<'a>(
    properties: &'a Mapping,
    packed: Option<&'a Packed>,
) -> impl Iterator<Item = (&'a Value, &'a Value, bool)> {
    let count = properties.len() + packed.map_or(0, |packed| packed.encoded.len());
    let mut properties = properties.iter();
    let mut encoded = packed
        .into_iter()
        .flat_map(|packed| packed.positions.iter().zip(packed.encoded.iter()))
        .peekable();
    (0..count).map(move |at| {
        if encoded.peek().is_some_and(|(position, _)| **position == at) {
            let (_, (key, value)) = encoded.next().unwrap();
            (key, value, true)
        } else {
            let (key, value) = properties.next().unwrap();
            (key, value, false)
        }
    })
}

impl Default for Fields {
    fn default() -> Self {
        Self(Backing::Parsed(Arc::default()))
    }
}

impl From<Mapping> for Fields {
    fn from(mut fields: Mapping) -> Self {
        compact_mapping(&mut fields);
        Self(Backing::Parsed(Arc::new(fields)))
    }
}

impl Fields {
    /// A keyed read expands the bundled fields only when it requests a packed field.
    pub fn get<I: Index>(&self, key: I) -> Option<&Value> {
        match &self.0 {
            Backing::Parsed(mapping) => mapping.get(key),
            Backing::Packed(packed) if key.is_key_into(&packed.encoded) => {
                packed.mapping().get(key)
            }
            Backing::Packed(packed) => packed.properties.get(key),
        }
    }

    pub fn contains_key<I: Index>(&self, key: I) -> bool {
        match &self.0 {
            Backing::Parsed(mapping) => mapping.contains_key(key),
            Backing::Packed(packed) => {
                key.is_key_into(&packed.properties) || key.is_key_into(&packed.encoded)
            }
        }
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &Value> {
        let (properties, packed) = match &self.0 {
            Backing::Parsed(mapping) => (mapping.as_ref(), None),
            Backing::Packed(packed) => (&packed.properties, Some(packed.as_ref())),
        };
        ordered_fields(properties, packed).map(|(key, _, _)| key)
    }

    /// Identify a rule before unpacking its mechanics.
    pub fn rule_implementation(&self) -> Option<&str> {
        match &self.0 {
            Backing::Parsed(mapping) => rule_implementation(mapping),
            Backing::Packed(packed) => packed.rule_implementation.as_deref(),
        }
    }

    pub fn conversion_heading(&self) -> ConversionHeading<'_> {
        match &self.0 {
            Backing::Parsed(mapping) => conversion_heading(mapping),
            Backing::Packed(packed) => ConversionHeading {
                category: packed.conversion_category.as_deref(),
                parent: packed.conversion_parent.as_deref(),
                first_line: packed.conversion_first_line,
            },
        }
    }

    /// A whole-map read for a pass over many entries. Temporary mappings end with the call.
    pub(super) fn inspect<R>(&self, read: impl FnOnce(&Mapping) -> R) -> R {
        match &self.0 {
            Backing::Parsed(mapping) => read(mapping),
            Backing::Packed(packed) => match packed.expanded.get() {
                Some(mapping) => read(mapping),
                None => read(&packed.expand()),
            },
        }
    }

    pub(super) fn references(&self) -> Result<Vec<Reference>, String> {
        match &self.0 {
            Backing::Parsed(mapping) => field_references(mapping),
            Backing::Packed(packed) => packed.references.clone(),
        }
    }

    /// Called once, after the bundled definition and its generated reports have been checked.
    pub(super) fn pack(&mut self) {
        let Backing::Parsed(mapping) = &mut self.0 else {
            return;
        };
        let mut encoded = Mapping::new();
        let mut positions = Vec::new();
        for (at, (key, value)) in mapping.iter().enumerate() {
            if matches!(
                key.as_str(),
                Some("splat_rule" | "splat_contracts" | "splat_conversion")
            ) && let Ok(text) = serde_yaml_ng::to_string(value)
            {
                encoded.insert(key.clone(), text.into());
                positions.push(at);
            }
        }
        if encoded.is_empty() {
            return;
        }
        let references = field_references(mapping);
        let rule_implementation = rule_implementation(mapping).map(Into::into);
        let heading = conversion_heading(mapping);
        let conversion_category = heading.category.map(Into::into);
        let conversion_parent = heading.parent.map(Into::into);
        let conversion_first_line = heading.first_line;
        let mut properties = Arc::unwrap_or_clone(std::mem::take(mapping));
        for key in encoded.keys() {
            properties.shift_remove(key);
        }
        properties.shrink_to_fit();
        self.0 = Backing::Packed(Arc::new(Packed {
            properties,
            encoded,
            positions,
            rule_implementation,
            conversion_category,
            conversion_parent,
            conversion_first_line,
            references,
            expanded: OnceLock::new(),
        }));
    }
}

fn rule_implementation(mapping: &Mapping) -> Option<&str> {
    mapping.get("splat_rule")?.get("implementation")?.as_str()
}

fn conversion_heading(mapping: &Mapping) -> ConversionHeading<'_> {
    let Some(report) = mapping.get("splat_conversion") else {
        return ConversionHeading::default();
    };
    ConversionHeading {
        category: report.get("category").and_then(Value::as_str),
        parent: report.get("parent_name").and_then(Value::as_str),
        first_line: report
            .get("line_span")
            .and_then(|span| span.get("first"))
            .and_then(Value::as_u64),
    }
}

fn compact_mapping(fields: &mut Mapping) {
    for value in fields.values_mut() {
        compact_value(value);
    }
    fields.shrink_to_fit();
}

fn compact_value(value: &mut Value) {
    match value {
        Value::Mapping(fields) => compact_mapping(fields),
        Value::Sequence(values) => {
            for value in values.iter_mut() {
                compact_value(value);
            }
            values.shrink_to_fit();
        }
        Value::Tagged(value) => compact_value(&mut value.value),
        _ => {}
    }
}

impl Deref for Fields {
    type Target = Mapping;

    fn deref(&self) -> &Mapping {
        match &self.0 {
            Backing::Parsed(mapping) => mapping,
            Backing::Packed(packed) => packed.mapping(),
        }
    }
}

impl DerefMut for Fields {
    fn deref_mut(&mut self) -> &mut Mapping {
        if let Backing::Packed(packed) = &self.0 {
            let mapping = packed
                .expanded
                .get()
                .cloned()
                .unwrap_or_else(|| packed.expand());
            self.0 = Backing::Parsed(Arc::new(mapping));
        }
        let Backing::Parsed(mapping) = &mut self.0 else {
            unreachable!();
        };
        Arc::make_mut(mapping)
    }
}

impl Serialize for Fields {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.inspect(|mapping| mapping.serialize(serializer))
    }
}

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Mapping::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rules_keep_their_fields_cold_until_read() {
        let mut fields: Fields = serde_yaml_ng::from_str(
            "splat_name: Ward\nsplat_rule: {implementation: splat:ward, parameters: {target: {key: splat:test}}}\nsplat_contracts: [{id: splat:ward}]\nsplat_conversion: {category: rule, parent_name: Wards, line_span: {first: 7}}\nsplat_kind: rule\n",
        )
        .unwrap();
        let before = serde_json::to_string(&fields).unwrap();
        let required = fields.references().unwrap();
        let names = fields.keys().cloned().collect::<Vec<_>>();
        fields.pack();
        let Backing::Packed(packed) = &fields.0 else {
            panic!("the rule's fields are packed");
        };
        assert_eq!(fields.rule_implementation(), Some("splat:ward"));
        let heading = fields.conversion_heading();
        assert_eq!(
            (heading.category, heading.parent, heading.first_line),
            (Some("rule"), Some("Wards"), Some(7))
        );
        assert_eq!(fields.references().unwrap(), required);
        assert_eq!(fields.keys().cloned().collect::<Vec<_>>(), names);
        assert_eq!(serde_json::to_string(&fields).unwrap(), before);
        assert!(
            packed.expanded.get().is_none(),
            "metadata reads keep rules packed"
        );
        assert_eq!(
            fields.get("splat_rule").unwrap()["parameters"]["target"]["key"],
            "splat:test"
        );
        assert!(packed.expanded.get().is_some());
    }
}
