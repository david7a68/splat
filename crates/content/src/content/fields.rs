use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fields(Arc<Mapping>);

impl From<Mapping> for Fields {
    fn from(fields: Mapping) -> Self {
        Self(Arc::new(fields))
    }
}

impl Deref for Fields {
    type Target = Mapping;
    fn deref(&self) -> &Mapping {
        &self.0
    }
}

impl DerefMut for Fields {
    fn deref_mut(&mut self) -> &mut Mapping {
        Arc::make_mut(&mut self.0)
    }
}

#[derive(Default)]
pub struct ConversionHeading<'a> {
    pub category: Option<&'a str>,
    pub parent: Option<&'a str>,
    pub first_line: Option<u64>,
}

impl Fields {
    pub fn stat(&self, name: &str) -> Option<i64> {
        self.get("splat_stats")?[name]["value"].as_i64()
    }

    pub fn rule_implementation(&self) -> Option<&str> {
        self.get("splat_rule")?["implementation"].as_str()
    }

    pub fn conversion_heading(&self) -> ConversionHeading<'_> {
        let Some(report) = self.get("splat_conversion") else {
            return ConversionHeading::default();
        };
        ConversionHeading {
            category: report["category"].as_str(),
            parent: report["parent_name"].as_str(),
            first_line: report["line_span"]["first"].as_u64(),
        }
    }
}

pub(super) trait Yaml {
    fn field(&self, key: &str) -> &Value;
    fn mapping_mut(&mut self, key: &str) -> Option<&mut Mapping>;
    fn sequence_mut(&mut self, key: &str) -> Option<&mut Vec<Value>>;
}

impl Yaml for Mapping {
    fn field(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&Value::Null)
    }
    fn mapping_mut(&mut self, key: &str) -> Option<&mut Mapping> {
        self.get_mut(key)?.as_mapping_mut()
    }
    fn sequence_mut(&mut self, key: &str) -> Option<&mut Vec<Value>> {
        self.get_mut(key)?.as_sequence_mut()
    }
}
