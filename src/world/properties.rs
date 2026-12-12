//! A plain note's properties: the front matter of a note Splat did not write. Splat reads them
//! once, when the index reads the note, and writes none of them. Its `aliases` (or `alias`)
//! resolve links and feed the search; its `tags` (or `tag`) feed the search; Read shows them all
//! in a closed `Properties` section. Front matter that does not parse is an ordinary state: the
//! note opens, and the reader names the fault (`Properties::Unread`).
use serde_yaml_ng::{Mapping, Value};
use splat::content::Fields;
use std::sync::{Arc, OnceLock};

/// One plain note's front matter, shared with the next reading only when
/// its words match. A failed parse belongs to the same revision.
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

    /// Only the open section needs the formatted values.
    pub fn rows(&self) -> &[(String, Vec<String>)] {
        self.rows.get_or_init(|| shown(&self.fields))
    }
}

/// What a plain note's front matter holds, as the index read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Properties {
    /// The note has no front matter, or an empty one.
    #[default]
    None,
    /// The names and values, in the file's order.
    Read(Mapping),
    /// The front matter does not parse. `line` is the bad line, counted from the file's top, when
    /// the parser names one. The DM's words come from [`Properties::unread_words`], so no other
    /// text (the parser's own message) can stand in for them:
    ///
    /// ```compile_fail
    /// splat_content_ui::world::properties::Properties::Unread("did not find".into());
    /// ```
    ///
    /// Its twin, the line alone, compiles:
    ///
    /// ```
    /// splat_content_ui::world::properties::Properties::Unread { line: Some(2) };
    /// ```
    Unread { line: Option<usize> },
}

/// The words Read gives a front matter that does not parse. `line` counts from the file's top.
fn unread_words(line: Option<usize>) -> String {
    let place = line.map_or_else(String::new, |line| format!(" (line {line})"));
    format!(
        "The properties at the top of this note cannot be read{place}. Splat shows the note and changes nothing in them. Fix them in Obsidian."
    )
}

#[cfg(test)]
thread_local! {
    pub(crate) static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Properties {
    /// The properties of a note whose front matter (its fences included, as `split_note`
    /// gives it) is `front`.
    pub fn read(front: Option<&str>) -> Self {
        let Some(front) = front else {
            return Self::None;
        };
        // Between the fences: the opening fence's line, and the closing fence's line.
        let inner = front
            .split_once('\n')
            .map_or("", |(_, rest)| rest)
            .trim_end_matches(['\r', '\n']);
        let inner = inner.strip_suffix("---").unwrap_or(inner);
        #[cfg(test)]
        PARSED.set(PARSED.get() + 1);
        match serde_yaml_ng::from_str::<Value>(inner) {
            Ok(Value::Null) => Self::None,
            Ok(Value::Mapping(map)) if map.is_empty() => Self::None,
            Ok(Value::Mapping(map)) => Self::Read(map),
            Ok(_) => Self::Unread { line: None },
            // The YAML's line, after the opening fence's.
            Err(error) => Self::Unread {
                line: error.location().map(|place| place.line() + 1),
            },
        }
    }

    /// Why the properties cannot be read, in the DM's words; `None` when they can.
    pub fn unread_words(&self) -> Option<String> {
        match self {
            Self::Unread { line } => Some(unread_words(*line)),
            _ => None,
        }
    }

    /// The names and values, when they were read.
    pub fn fields(&self) -> Option<&Mapping> {
        match self {
            Self::Read(map) => Some(map),
            _ => None,
        }
    }
}

/// A note's tags, as its `tags` (or Obsidian's older `tag`) gives them: one value or a list, a
/// value of several tags split at commas and spaces, each without its `#`.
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

/// Each property as Read shows it: its name, and its values as words. A list gives each item; a
/// nested value gives its YAML on one line. An empty value gives none.
pub fn shown(fields: &Mapping) -> Vec<(String, Vec<String>)> {
    fn words(value: &Value) -> Option<String> {
        match value {
            Value::Null => None,
            Value::Bool(yes) => Some(if *yes { "yes" } else { "no" }.to_owned()),
            Value::Number(number) => Some(number.to_string()),
            Value::String(words) => Some(words.clone()),
            Value::Tagged(tagged) => words(&tagged.value),
            other => serde_yaml_ng::to_string(other)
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
        // An empty front matter, and none, are no properties.
        assert_eq!(Properties::read(Some("---\n\n---\n")), Properties::None);
        assert_eq!(Properties::read(None), Properties::None);
    }

    #[test]
    fn a_front_matter_that_does_not_parse_names_its_line() {
        // The line in the file: the fence is line 1, so the bad line here is line 3.
        let read = Properties::read(Some(&front("aliases: [Old Rook\ntags: x")));
        assert_eq!(read, Properties::Unread { line: Some(3) });
        let words = read.unread_words().unwrap_or_default();
        assert!(words.contains("cannot be read (line 3)."), "{words}");
        assert_eq!(
            Properties::read(Some(&front("name: Rook\ntags: harbor: north\nrole: x"))),
            Properties::Unread { line: Some(3) }
        );
        assert_eq!(
            Properties::read(Some(&front("- a list"))),
            Properties::Unread { line: None }
        );
    }
}
