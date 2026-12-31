//! A plain note's properties. Splat reads them once, when the index reads the note.
use serde_yaml_ng::{Mapping, Value};
use splat::content::Fields;
use std::sync::{Arc, OnceLock};

#[derive(Debug)]
pub struct Cached {
    front: Box<str>,
    pub(crate) fields: Fields,
    pub(crate) error: Option<String>,
    rows: OnceLock<Vec<(String, Vec<String>)>>,
}

impl Cached {
    pub(crate) fn read(front: &str, previous: Option<&Arc<Self>>) -> Arc<Self> {
        if let Some(known) = previous.filter(|known| known.front.as_ref() == front) {
            return Arc::clone(known);
        }
        let properties = Properties::read(Some(front));
        let error = properties.unread_words();
        let fields = match properties {
            Properties::Read(map) => map.into(),
            _ => Fields::default(),
        };
        Arc::new(Self {
            front: front.into(),
            fields,
            error,
            rows: OnceLock::new(),
        })
    }

    pub fn rows(&self) -> &[(String, Vec<String>)] {
        self.rows.get_or_init(|| shown(&self.fields))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Properties {
    #[default]
    None,
    Read(Mapping),
    Unread {
        line: Option<usize>,
        repair: Option<String>,
    },
}

impl Properties {
    pub fn read(front: Option<&str>) -> Self {
        let Some(yaml) = front.and_then(crate::session_notes::properties_yaml) else {
            return Self::None;
        };
        match serde_yaml_ng::from_str::<Value>(yaml) {
            Ok(Value::Null) => Self::None,
            Ok(Value::Mapping(map)) if map.is_empty() => Self::None,
            Ok(Value::Mapping(map)) => Self::Read(map),
            Ok(_) => Self::Unread {
                line: None,
                repair: None,
            },
            Err(error) => {
                match crate::content_workspace::bracket_problem(yaml, "", front.unwrap_or_default())
                {
                    Some((repair, line)) => Self::Unread {
                        line: Some(line),
                        repair: Some(repair),
                    },
                    None => Self::Unread {
                        line: error.location().map(|place| place.line() + 1),
                        repair: None,
                    },
                }
            }
        }
    }

    pub fn unread_words(&self) -> Option<String> {
        match self {
            Self::Unread { line, repair } => {
                let words = crate::content_workspace::unread_properties;
                let why = match repair {
                    Some(repair) => format!("{} {repair}", words(None)),
                    None => words(*line),
                };
                Some(format!(
                    "{why} Splat shows the note and changes nothing in them. Fix them in Obsidian."
                ))
            }
            _ => None,
        }
    }

    pub fn fields(&self) -> Option<&Mapping> {
        match self {
            Self::Read(map) => Some(map),
            _ => None,
        }
    }
}

pub fn tags(fields: &Mapping) -> Vec<&str> {
    fields
        .get("tags")
        .or_else(|| fields.get("tag"))
        .map(splat::content::formats::one_or_many)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|tags| tags.split([',', ' ']))
        .map(|tag| tag.trim().trim_start_matches('#'))
        .filter(|tag| !tag.is_empty())
        .collect()
}

pub fn shown(fields: &Mapping) -> Vec<(String, Vec<String>)> {
    fn words(value: &Value) -> Option<String> {
        match value {
            Value::Null => None,
            Value::Bool(yes) => Some(if *yes { "yes" } else { "no" }.to_owned()),
            Value::Number(number) => Some(number.to_string()),
            Value::String(words) => Some(words.clone()),
            Value::Tagged(tagged) => words(&tagged.value),
            other => splat::content::yaml::words(other)
                .ok()
                .map(|yaml| yaml.split_whitespace().collect::<Vec<_>>().join(" ")),
        }
    }
    fields
        .iter()
        .filter_map(|(name, value)| {
            let name = words(name)?;
            let values: Vec<String> = match value {
                Value::Sequence(items) => items.iter().filter_map(words).collect(),
                one => words(one).into_iter().collect(),
            };
            Some((name, values))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn front(yaml: &str) -> String {
        format!("---\n{yaml}\n---\n")
    }

    #[test]
    fn aliases_and_tags_read_as_obsidian_writes_them() {
        let read = Properties::read(Some(&front(
            "aliases: Old Rook\ntags: [villain, '#harbor', 'red, gold']\ncreated: 2026-11-01",
        )));
        let fields = read.fields().unwrap();
        assert_eq!(tags(fields), ["villain", "harbor", "red", "gold"]);
        assert_eq!(
            shown(fields),
            [
                ("aliases".to_owned(), vec!["Old Rook".to_owned()]),
                (
                    "tags".to_owned(),
                    vec![
                        "villain".to_owned(),
                        "#harbor".to_owned(),
                        "red, gold".to_owned()
                    ]
                ),
                ("created".to_owned(), vec!["2026-11-01".to_owned()]),
            ]
        );
        let one = Properties::read(Some(&front("tag: '#villain #harbor'")));
        assert_eq!(tags(one.fields().unwrap()), ["villain", "harbor"]);
        assert_eq!(Properties::read(Some("---\n\n---\n")), Properties::None);
        assert_eq!(Properties::read(None), Properties::None);
    }

    #[test]
    fn a_front_matter_that_does_not_parse_names_its_line() {
        let read = Properties::read(Some(&front("aliases: [Old Rook\ntags: x")));
        assert!(matches!(read, Properties::Unread { line: Some(2), .. }));
        let words = read.unread_words().unwrap_or_default();
        assert!(
            words.contains("Line 2 opens a list with [ that never closes. Add ] at its end."),
            "{words}"
        );
        let read = Properties::read(Some(&front("name: Rook\ntags: harbor: north\nrole: x")));
        assert!(matches!(read, Properties::Unread { line: Some(3), .. }));
        let words = read.unread_words().unwrap_or_default();
        assert!(words.contains("cannot be read (line 3)."), "{words}");
        assert!(matches!(
            Properties::read(Some(&front("- a list"))),
            Properties::Unread { line: None, .. }
        ));
    }
}
