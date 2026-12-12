use super::{Reference, creature_filter::Facets, field_references};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_yaml_ng::{Mapping, Value, mapping::Index};
use std::{
    collections::{HashMap, HashSet},
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex, OnceLock},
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
    layout: Arc<Mapping>,
    values: Box<[Cell]>,
    rule_implementation: Option<Box<str>>,
    conversion_category: Option<Box<str>>,
    conversion_parent: Option<Box<str>>,
    conversion_first_line: Option<u64>,
    references: Result<Vec<Reference>, String>,
    validation: OnceLock<Box<super::FieldChecks>>,
    #[cfg(any(test, feature = "test-support"))]
    creature_facets: OnceLock<Box<Facets>>,
    expanded: OnceLock<Box<Mapping>>,
}

/// The parts of a definition's coverage report that list headings use.
#[derive(Default)]
pub struct ConversionHeading<'a> {
    pub category: Option<&'a str>,
    pub parent: Option<&'a str>,
    pub first_line: Option<u64>,
}

/// A layout maps each field name to its position. Rows with the same keys in the
/// same order share that map for the lifetime of this folder or built-in catalogue.
#[derive(Default)]
pub(super) struct FieldPool {
    layouts: Mutex<HashMap<Vec<Value>, Arc<Mapping>>>,
    scalars: Mutex<HashSet<Arc<Value>>>,
    encoded: Mutex<HashMap<Arc<str>, Arc<Encoded>>>,
}

impl FieldPool {
    fn of(&self, fields: &Mapping) -> Arc<Mapping> {
        let keys = fields.keys().cloned().collect::<Vec<_>>();
        Arc::clone(
            self.layouts
                .lock()
                .expect("field layouts")
                .entry(keys)
                .or_insert_with_key(|keys| {
                    Arc::new(
                        keys.iter()
                            .enumerate()
                            .map(|(i, key)| (key.clone(), i.into()))
                            .collect(),
                    )
                }),
        )
    }

    fn plain(&self, value: Value) -> Cell {
        if matches!(value, Value::Null | Value::Bool(_) | Value::String(_))
            || matches!(&value, Value::Number(number) if number.is_i64() || number.is_u64())
        {
            let mut scalars = self.scalars.lock().expect("field values");
            if let Some(shared) = scalars.get(&value) {
                return Cell::Plain(Arc::clone(shared));
            }
            let shared = Arc::new(value);
            scalars.insert(Arc::clone(&shared));
            Cell::Plain(shared)
        } else {
            Cell::Plain(Arc::new(value))
        }
    }

    fn encoded(&self, text: String, value: &Value) -> Cell {
        let mut fields = self.encoded.lock().expect("encoded fields");
        if let Some(field) = fields.get(text.as_str()) {
            return Cell::Encoded(Arc::clone(field));
        }
        let text: Arc<str> = text.into();
        let field = Arc::new(Encoded {
            text: Arc::clone(&text),
            decoded: OnceLock::new(),
            max_hp: stat(value, "max_hp"),
            armor_class: stat(value, "armor_class"),
        });
        fields.insert(text, Arc::clone(&field));
        Cell::Encoded(field)
    }
}

#[derive(Debug)]
enum Cell {
    Plain(Arc<Value>),
    Encoded(Arc<Encoded>),
}

#[derive(Debug)]
struct Encoded {
    text: Arc<str>,
    decoded: OnceLock<Value>,
    max_hp: Option<i64>,
    armor_class: Option<i64>,
}

impl Cell {
    fn decode(text: &str) -> Value {
        serde_yaml_ng::from_str(text).expect("a YAML value encoded from the bundled fields")
    }

    fn value(&self) -> &Value {
        match self {
            Self::Plain(value) => value,
            Self::Encoded(field) => field.decoded.get_or_init(|| Self::decode(&field.text)),
        }
    }

    fn copy(&self) -> Value {
        match self {
            Self::Encoded(field) if field.decoded.get().is_none() => Self::decode(&field.text),
            _ => self.value().clone(),
        }
    }
}

impl Packed {
    fn cell<I: Index>(&self, key: I) -> Option<&Cell> {
        let index = self.layout.get(key)?.as_u64()? as usize;
        self.values.get(index)
    }

    fn mapping(&self) -> &Mapping {
        self.expanded.get_or_init(|| Box::new(self.expand()))
    }

    fn expand(&self) -> Mapping {
        self.layout
            .keys()
            .cloned()
            .zip(self.values.iter().map(Cell::copy))
            .collect()
    }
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
            Backing::Packed(packed) => match packed.expanded.get() {
                Some(mapping) => mapping.get(key),
                None => packed.cell(key).map(Cell::value),
            },
        }
    }

    pub fn contains_key<I: Index>(&self, key: I) -> bool {
        match &self.0 {
            Backing::Parsed(mapping) => mapping.contains_key(key),
            Backing::Packed(packed) => packed.layout.contains_key(key),
        }
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &Value> {
        match &self.0 {
            Backing::Parsed(mapping) => mapping.keys(),
            Backing::Packed(packed) => packed.layout.keys(),
        }
    }

    /// Packing follows validation of the bundled report. A write switches back to Parsed,
    /// so edited fields always take the full validation path.
    pub(super) fn validated_conversion(
        &self,
    ) -> Option<Result<super::definitions::Conversion, String>> {
        let Backing::Packed(packed) = &self.0 else {
            return None;
        };
        let Cell::Encoded(field) = packed.cell("splat_conversion")? else {
            return None;
        };
        Some(serde_yaml_ng::from_str(&field.text).map_err(|error| error.to_string()))
    }

    /// Encounter rows need hit points and armor class before anyone opens the stat block.
    pub fn stat(&self, name: &str) -> Option<i64> {
        if let Backing::Packed(packed) = &self.0
            && let Some(Cell::Encoded(field)) = packed.cell("splat_stats")
        {
            match name {
                "max_hp" => return field.max_hp,
                "armor_class" => return field.armor_class,
                _ => {}
            }
        }
        stat(self.get("splat_stats")?, name)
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

    /// Reopening Library checks the same bundled definitions. Keep just the
    /// references and faults, leaving the YAML packed. Editing a field switches
    /// to Parsed, so an edit cannot keep an old check.
    pub(super) fn validation(&self) -> std::borrow::Cow<'_, super::FieldChecks> {
        use std::borrow::Cow;
        match &self.0 {
            Backing::Parsed(mapping) => Cow::Owned(super::check_fields(mapping)),
            Backing::Packed(packed) => Cow::Borrowed(
                packed
                    .validation
                    .get_or_init(|| Box::new(self.inspect(super::check_fields))),
            ),
        }
    }

    /// Test windows read the same packed stat blocks. Keep one set of facts per
    /// immutable record. Editing any field switches that copy to Parsed.
    pub(super) fn creature_facets(&self) -> Facets {
        let read = || Facets::of_creature(self.get("splat_creature"));
        #[cfg(any(test, feature = "test-support"))]
        if let Backing::Packed(packed) = &self.0 {
            return packed
                .creature_facets
                .get_or_init(|| Box::new(read()))
                .as_ref()
                .clone();
        }
        read()
    }

    pub(super) fn references(&self) -> Result<Vec<Reference>, String> {
        match &self.0 {
            Backing::Parsed(mapping) => field_references(mapping),
            Backing::Packed(packed) => packed.references.clone(),
        }
    }

    pub(super) fn is_packed(&self) -> bool {
        matches!(self.0, Backing::Packed(_))
    }

    /// Share the ordered field names after parsing. Only validated bundled reports can
    /// use the cached conversion path.
    pub(super) fn pack(&mut self, pool: &FieldPool, bundled_report: bool) {
        let Backing::Parsed(mapping) = &mut self.0 else {
            return;
        };
        // YAML also permits structured keys. Two such keys can compare equal with different
        // field order, so keep those notes in their original mapping.
        if !mapping.keys().all(|key| matches!(key, Value::String(_))) {
            return;
        }
        let layout = pool.of(mapping);
        let references = field_references(mapping);
        let rule_implementation = rule_implementation(mapping).map(Into::into);
        let heading = conversion_heading(mapping);
        let conversion_category = heading.category.map(Into::into);
        let conversion_parent = heading.parent.map(Into::into);
        let conversion_first_line = heading.first_line;
        let values = Arc::unwrap_or_clone(std::mem::take(mapping))
            .into_iter()
            .map(|(key, value)| {
                let generated = bundled_report
                    && matches!(
                        key.as_str(),
                        Some("splat_rule" | "splat_contracts" | "splat_conversion")
                    );
                let details = matches!(
                    key.as_str(),
                    Some(
                        "splat_stats"
                            | "splat_optional"
                            | "splat_character"
                            | "splat_import"
                            | "splat_requires"
                    )
                );
                if (generated || details)
                    && let Ok(text) = serde_yaml_ng::to_string(&value)
                    && (generated
                        || serde_yaml_ng::from_str::<Value>(&text)
                            .is_ok_and(|decoded| decoded == value))
                {
                    pool.encoded(text, &value)
                } else {
                    pool.plain(value)
                }
            })
            .collect();
        self.0 = Backing::Packed(Arc::new(Packed {
            layout,
            values,
            rule_implementation,
            conversion_category,
            conversion_parent,
            conversion_first_line,
            references,
            validation: OnceLock::new(),
            #[cfg(any(test, feature = "test-support"))]
            creature_facets: OnceLock::new(),
            expanded: OnceLock::new(),
        }));
    }
}

pub(super) fn stat(stats: &Value, name: &str) -> Option<i64> {
    stats.get(name)?.get("value")?.as_i64()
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
                .map(|mapping| (**mapping).clone())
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
    fn packed_creature_facts_stay_with_the_fields_that_made_them() {
        let mut fields: Fields = serde_yaml_ng::from_str("splat_creature: {size: Small}").unwrap();
        let small = fields.creature_facets();
        assert_ne!(small, Facets::default());
        fields.pack(&FieldPool::default(), false);
        let sibling = fields.clone();
        let Backing::Packed(packed) = &sibling.0 else {
            panic!("the creature's fields are packed");
        };
        assert!(packed.creature_facets.get().is_none());
        assert_eq!(fields.creature_facets(), small);
        assert_eq!(packed.creature_facets.get().map(Box::as_ref), Some(&small));
        fields.remove("splat_creature");
        assert_eq!(fields.creature_facets(), Facets::default());
        assert_eq!(sibling.creature_facets(), small);
    }

    #[test]
    fn packed_rules_keep_their_fields_cold_until_read() {
        let mut fields: Fields = serde_yaml_ng::from_str(
            "splat_name: Ward\nsplat_rule: {implementation: splat:ward, parameters: {target: {key: splat:test}}}\nsplat_contracts: [{id: splat:ward}]\nsplat_conversion: {category: rule, parent_name: Wards, line_span: {first: 7}}\nsplat_kind: rule\nsplat_stats: {max_hp: {value: 21}, armor_class: {value: unknown}, speed: {value: 30}}\n",
        )
        .unwrap();
        let before = serde_json::to_string(&fields).unwrap();
        let required = fields.references().unwrap();
        let validation = fields.validation().into_owned();
        assert!(!validation.targets.is_empty());
        let names = fields.keys().cloned().collect::<Vec<_>>();
        fields.pack(&FieldPool::default(), true);
        let Backing::Packed(packed) = &fields.0 else {
            panic!("the rule's fields are packed");
        };
        assert_eq!(*fields.validation(), validation);
        assert_eq!(packed.validation.get().map(Box::as_ref), Some(&validation));
        assert_eq!(fields.rule_implementation(), Some("splat:ward"));
        assert_eq!(fields.stat("max_hp"), Some(21));
        assert_eq!(fields.stat("armor_class"), None);
        let Some(Cell::Encoded(stats)) = packed.cell("splat_stats") else {
            panic!("the stats are packed");
        };
        assert!(
            stats.decoded.get().is_none(),
            "the encounter row leaves detailed stats packed"
        );
        assert_eq!(fields.stat("speed"), Some(30));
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
        assert!(
            packed.expanded.get().is_none(),
            "reading one field leaves the others packed"
        );
        assert_eq!(serde_json::to_string(&fields).unwrap(), before);
        let sibling = fields.clone();
        fields.insert("splat_name".into(), "New name".into());
        assert_eq!(serde_json::to_string(&sibling).unwrap(), before);
        fields.remove("splat_rule");
        assert_ne!(*fields.validation(), validation);
        assert_eq!(*sibling.validation(), validation);
        assert_eq!(fields.get("splat_name").unwrap(), "New name");

        let pool = FieldPool::default();
        for source in ["? {a: 1, b: 2}\n: note\n", "? {b: 2, a: 1}\n: note\n"] {
            let mut fields: Fields = serde_yaml_ng::from_str(source).unwrap();
            let original = serde_yaml_ng::to_string(&fields).unwrap();
            fields.pack(&pool, false);
            assert_eq!(
                serde_yaml_ng::to_string(&fields).unwrap(),
                original,
                "structured keys keep their own order"
            );
        }
    }
}
