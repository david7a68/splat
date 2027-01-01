use super::{Entry, layout::Document, stat_blocks};
use crate::markdown_events::offset_events;
use pulldown_cmark::{HeadingLevel, Options};
use serde_yaml_ng::Value;

pub const DESCRIPTION: &str = "Description";

pub fn is_description(title: &str) -> bool {
    super::layout::same_label(title, DESCRIPTION)
}

pub struct Spell<'a> {
    pub casting: &'a Value,
    pub description: &'a str,
}

impl Entry {
    pub fn spell(&self) -> Option<Spell<'_>> {
        (self.kind == "spell").then(|| Spell {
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
        self.casting["concentration"].as_bool() == Some(true)
    }
}

/// The standard concentration prefix in a duration. Leave free text alone.
pub fn plain_duration(duration: &str) -> Option<&str> {
    let (prefix, rest) = duration.split_once(',').unwrap_or((duration, ""));
    if prefix.trim().eq_ignore_ascii_case("Concentration") {
        return Some(rest.trim_start());
    }

    // Protection from Evil and Good omits the comma before “up to”.
    let (prefix, rest) = duration.trim_start().split_once(char::is_whitespace)?;
    let mut words = rest.split_whitespace();
    (prefix.eq_ignore_ascii_case("Concentration")
        && words.next()?.eq_ignore_ascii_case("up")
        && words.next()?.eq_ignore_ascii_case("to")
        && words.next().is_some())
    .then(|| rest.trim_start())
}

pub fn casting_rows(casting: &Value) -> Vec<(&'static str, String)> {
    let mut rows = stat_blocks::spell_rows(casting);
    // The explicit flag wins. Only the reader changes, never the written table.
    if casting["concentration"].as_bool() == Some(false)
        && let Some((_, value)) = rows.iter_mut().find(|(label, _)| *label == "Duration")
        && let Some(plain) = plain_duration(value)
    {
        *value = plain.to_owned();
    }
    if let Some(range) = casting.get("range")
        && range["feet"].as_u64().unwrap_or_default() == 0
        && let Some(origin) = range["origin"].as_str().filter(|s| !s.is_empty())
        && let Some((_, value)) = rows.iter_mut().find(|(label, _)| *label == "Range")
        && (value.is_empty() || value == "0 feet")
    {
        *value = origin.to_owned();
    }
    rows
}

/// A heading in the DM's personal notes is not the spell's.
pub(super) fn description_section(body: &str) -> Option<super::layout::Section<'_>> {
    let own = super::generated::above_notes(body);
    Document::new(own).section_at_level(DESCRIPTION, Some(HeadingLevel::H2))
}

pub fn description(body: &str) -> Option<&str> {
    let section = description_section(body)?;
    let words = &body[section.range()];
    let end = offset_events(words, Options::empty())
        .find_map(|(event, range)| {
            super::generated::starts_data(&event, &words[range.clone()]).then_some(range.start)
        })
        .unwrap_or(words.len());
    Some(words[..end].trim_matches(['\r', '\n']))
}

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
            let fields = &entry.fields;
            assert!(!fields["splat_sources"].as_sequence().unwrap().is_empty());
            let origin = fields["splat_origin"]["key"].as_str().unwrap();
            assert!(origin.starts_with("dnd2024:reference/spell/"));
            let rule = fields.get("splat_rule").unwrap();
            let scaling = super::Scaling::of(spell.description);
            count.0 += 1;
            count.1 += usize::from(scaling.higher_slot.is_some());
            count.2 += usize::from(scaling.cantrip_upgrade.is_some());
            if entry.name == "Prestidigitation" {
                assert_eq!(spell.level(), Some(0));
                assert_eq!(rule["parameters"]["modes"].as_mapping().unwrap().len(), 6);
                assert_eq!(spell.description.matches("Minor Creation.").count(), 1);
            }
        }
        assert_eq!(count, (339, 109, 15));
    }
}
