//! A spell's printed words and casting facts. A description is one Markdown section,
//! independent of the mechanical rule, its attribution and the DM's personal notes.
use super::{Entry, layout::Document, stat_blocks};
use crate::markdown_events::offset_events;
use pulldown_cmark::{Event, HeadingLevel, Options, Tag};
use serde_yaml_ng::Value;

pub const DESCRIPTION: &str = "Description";

/// The section reader accepts headings with different case or emphasis.
pub fn is_description(title: &str) -> bool {
    super::layout::same_label(title, DESCRIPTION)
}

/// A borrowed view of one revision. Keep large, packed rules folded until needed.
pub struct Spell<'a> {
    entry: &'a Entry,
    pub casting: &'a Value,
    pub description: &'a str,
}

impl Entry {
    pub fn spell(&self) -> Option<Spell<'_>> {
        (self.kind == "spell").then(|| Spell {
            entry: self,
            casting: self.fields.get("splat_spell").unwrap_or(&Value::Null),
            description: description(&self.body).unwrap_or_default(),
        })
    }
}

impl<'a> Spell<'a> {
    pub fn level(&self) -> Option<u32> {
        self.casting.get("level")?.as_u64()?.try_into().ok()
    }

    pub fn concentration(&self) -> bool {
        self.casting.get("concentration").and_then(Value::as_bool) == Some(true)
    }

    pub fn rule(&self) -> Option<&'a Value> {
        self.entry.fields.get("splat_rule")
    }

    pub fn sources(&self) -> &'a [Value] {
        self.entry
            .fields
            .get("splat_sources")
            .and_then(Value::as_sequence)
            .map_or(&[], Vec::as_slice)
    }

    pub fn origin(&self) -> Option<&'a str> {
        let origin = self.entry.fields.get("splat_origin")?;
        origin.get("key").or_else(|| origin.get("id"))?.as_str()
    }

    pub fn facts(&self) -> Vec<(&'static str, String)> {
        casting_rows(self.casting)
    }

    pub fn scaling(&self) -> Scaling<'a> {
        Scaling::of(self.description)
    }
}

/// D&D Beyond uses a distance of zero or null for spells with a named
/// range. Show the origin while retaining the provider's fields for sync.
pub fn casting_rows(casting: &Value) -> Vec<(&'static str, String)> {
    let mut rows = stat_blocks::spell_rows(casting);
    if let Some(range) = casting.get("range")
        && range
            .get("feet")
            .and_then(Value::as_u64)
            .unwrap_or_default()
            == 0
        && let Some(origin) = range
            .get("origin")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        && let Some((_, value)) = rows.iter_mut().find(|(label, _)| *label == "Range")
        && (value.is_empty() || value == "0 feet")
    {
        *value = origin.to_owned();
    }
    rows
}

pub(super) fn description_section(body: &str) -> Option<super::layout::Section<'_>> {
    Document::new(body).section_at_level(DESCRIPTION, Some(HeadingLevel::H2))
}

/// A folded data block or an imported sheet's checksum can end the description
/// without a following heading. A marker in a code example is ordinary prose.
pub fn description(body: &str) -> Option<&str> {
    let section = description_section(body)?;
    let words = &body[section.range()];
    let end = offset_events(words, Options::empty())
        .find_map(|(event, range)| {
            let data = match event {
                Event::Start(Tag::BlockQuote(_)) => {
                    words[range.clone()].starts_with("> [!note]- Splat data")
                }
                Event::Html(html) => html.starts_with(super::generated::MARKER.trim_start()),
                _ => false,
            };
            data.then_some(range.start)
        })
        .unwrap_or(words.len());
    Some(words[..end].trim_matches(['\r', '\n']))
}

/// Printed scaling stays in the full description. A roll needs the base text
/// and the additional dice separately.
#[derive(Debug, PartialEq, Eq)]
pub struct Scaling<'a> {
    pub base: &'a str,
    pub higher_slot: Option<&'a str>,
    pub cantrip_upgrade: Option<&'a str>,
}

impl<'a> Scaling<'a> {
    pub fn of(words: &'a str) -> Self {
        let mut result = Self {
            base: words,
            higher_slot: None,
            cantrip_upgrade: None,
        };
        let mut offset = 0;
        for line in words.split_inclusive('\n') {
            let text = line.trim().trim_end_matches('\\').trim_end();
            let start = offset;
            offset += line.len();
            if let Some(upgrade) = text.strip_prefix("Cantrip Upgrade.") {
                result.cantrip_upgrade = Some(upgrade.trim());
            } else if let Some(upcast) = text.strip_prefix("Using a Higher-Level Spell Slot.") {
                result.higher_slot = Some(upcast.trim());
            } else {
                continue;
            }
            result.base = words[..start].trim_end();
            break;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn printed_spells_keep_the_rule_and_source_beside_their_words() {
        let mut count = (0, 0, 0);
        for entry in crate::content::definitions::entries().unwrap() {
            let Some(spell) = entry.spell() else {
                continue;
            };
            assert!(!spell.description.is_empty(), "{}", entry.name);
            assert!(
                !spell.description.contains("Casting Time:"),
                "{}",
                entry.name
            );
            assert!(!spell.sources().is_empty());
            assert!(
                spell
                    .origin()
                    .unwrap()
                    .starts_with("dnd2024:reference/spell/")
            );
            assert!(spell.rule().is_some());
            let scaling = spell.scaling();
            count.0 += 1;
            count.1 += usize::from(scaling.higher_slot.is_some());
            count.2 += usize::from(scaling.cantrip_upgrade.is_some());
            if entry.name == "Prestidigitation" {
                assert_eq!(spell.level(), Some(0));
                assert_eq!(
                    spell.rule().unwrap()["parameters"]["modes"]
                        .as_mapping()
                        .unwrap()
                        .len(),
                    6
                );
                assert_eq!(spell.description.matches("Minor Creation.").count(), 1);
            }
        }
        assert_eq!(count, (339, 109, 15));
    }
}
