//! A common reading layout for all non-creature entries.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::presentation::{self};
use crate::design::reader as style;
use splat::content::Entry;

const LABELS: &[&str] = &[
    "Casting Time",
    "Range",
    "Components",
    "Duration",
    "Creature Type",
    "Size",
    "Speed",
    "Prerequisite",
    "Prerequisites",
    "Category",
    "Ability Scores",
    "Skill Proficiencies",
    "Tool Proficiency",
    "Equipment",
    "Feat",
];

/// Promote only explicit source labels. Everything else remains in the prose.
pub fn source_facts(source: &str) -> (Vec<(String, String)>, String) {
    let mut facts: Vec<(String, String)> = Vec::new();
    let mut prose = Vec::new();
    let mut preamble = true;
    for raw in source.lines() {
        let line = raw.trim().trim_end_matches('\\').trim();
        if line.is_empty() || line.starts_with("<!-- SRD page ") {
            prose.push(raw);
            continue;
        }
        if preamble
            && let Some((_, value)) = facts.last_mut()
            && value.matches('(').count() > value.matches(')').count()
        {
            value.push(' ');
            value.push_str(line);
            continue;
        }
        if preamble
            && let Some((label, value)) = line.split_once(':')
            && LABELS.contains(&label)
            && !value.trim().is_empty()
        {
            facts.push((label.to_owned(), value.trim().to_owned()));
            continue;
        }
        if preamble
            && (line.starts_with("Level ")
                || line.contains("Cantrip (")
                || line.ends_with(" Feat")
                || line.starts_with("Wondrous Item,"))
        {
            facts.push(("Identity".into(), line.to_owned()));
            continue;
        }
        preamble = false;
        prose.push(raw);
    }
    (facts, prose.join("\n"))
}

pub fn display_value(value: &serde_yaml_ng::Value) -> String {
    use serde_yaml_ng::Value;
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(v) => if *v { "Yes" } else { "No" }.into(),
        Value::Null => "—".into(),
        Value::Sequence(values) => values
            .iter()
            .map(display_value)
            .collect::<Vec<_>>()
            .join(", "),
        Value::Mapping(values) => values
            .iter()
            .filter(|(_, value)| !blank(value))
            .map(|(key, value)| {
                format!(
                    "{}: {}",
                    display_value(key).replace('_', " "),
                    display_value(value)
                )
            })
            .collect::<Vec<_>>()
            .join(" · "),
        _ => serde_yaml_ng::to_string(value)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    }
}

/// An item's summary, as the reader shows it under its title: its identity line, its facts, and
/// its other plain details (each a label and its value).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemSummary {
    pub identity: String,
    pub facts: Vec<(String, String)>,
    pub details: Vec<(String, String)>,
}

/// The summary of an item entry; `printed` is the identity line its source prints.
pub fn item_summary_parts(entry: &Entry, printed: Option<&str>) -> Option<ItemSummary> {
    let item = entry
        .fields
        .get("splat_item")
        .and_then(|v| v.as_mapping())?;
    let identity = ["weapon_category", "category", "rarity"]
        .into_iter()
        .filter_map(|key| item.get(key).map(display_value))
        .map(|value| presentation::book_case(&value))
        .collect::<Vec<_>>()
        .join(", ");
    let attunement = item
        .get("equipment")
        .and_then(|v| v.get("attunement"))
        .and_then(|v| v.as_str());
    let identity = match attunement {
        Some("required") => format!("{identity} (Requires Attunement)"),
        Some(value) if !["none", ""].contains(&value) => format!(
            "{identity} (Requires Attunement {})",
            style::human_label(value)
        ),
        _ => identity,
    };
    let identity = printed.map_or(identity, str::to_owned);
    let mut facts = Vec::new();
    for key in ["damage", "armor_class", "price", "mass"] {
        if let Some(value) = item.get(key) {
            let label = match key {
                "armor_class" => "Armor class",
                "mass" => "Weight",
                "price" => "Cost",
                _ => "Damage",
            };
            let simple = value.as_mapping().is_some_and(|m| m.len() <= 2);
            let text = if simple && let Some(value) = value.get("value") {
                format!(
                    "{} {}",
                    display_value(value),
                    item[key].get("unit").map(display_value).unwrap_or_default()
                )
            } else if simple && let Some(expression) = value.get("expression") {
                format!(
                    "{} {}",
                    display_value(expression),
                    value.get("type").map(display_value).unwrap_or_default()
                )
            } else {
                display_value(value)
            };
            facts.push((label.into(), text));
        }
    }
    if let Some(ac) = item.get("armor").and_then(|armor| armor.get("base_ac")) {
        facts.insert(0, ("Base AC".into(), display_value(ac)));
    }
    let mut details = Vec::new();
    for (key, value) in item {
        let Some(key) = key.as_str() else { continue };
        if ![
            "damage",
            "armor_class",
            "price",
            "mass",
            "category",
            "rarity",
            "weapon_category",
        ]
        .contains(&key)
        {
            if value.is_mapping() || value.is_sequence() {
                continue;
            }
            details.push((
                key.trim_end_matches("_text").replace('_', " "),
                display_value(value),
            ));
        }
    }
    Some(ItemSummary {
        identity,
        facts,
        details,
    })
}

/// A value with nothing to read. Sheet copies often have these, and they must not show
/// as a label with no text after it.
pub fn blank(value: &serde_yaml_ng::Value) -> bool {
    match value {
        serde_yaml_ng::Value::Null => true,
        serde_yaml_ng::Value::String(text) => text.trim().is_empty(),
        serde_yaml_ng::Value::Sequence(values) => values.iter().all(blank),
        serde_yaml_ng::Value::Mapping(values) => values.values().all(blank),
        _ => false,
    }
}

/// Search keeps concentration with duration so a search for it finds only spells
/// that require it. The full display gives it an explicit Yes or No.
pub fn spell_facts(spell: &serde_yaml_ng::Value) -> Vec<(String, String)> {
    casting_rows(splat::content::spell::casting_rows(spell), false)
}

/// The words and casting facts shared by a spell's reader, hover card and combat panel.
/// Prepare once per revision, leaving the original spelling intact for roll parsing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpellDisplay {
    /// The description gives the base rules when the creature casts at a different level.
    pub printed_level: Option<u32>,
    pub facts: Vec<(String, String)>,
    pub description: std::sync::Arc<str>,
}

impl SpellDisplay {
    pub fn new(spell: &splat::content::spell::Spell<'_>, builtin: bool) -> Self {
        let description = crate::note_editor::comments::without_comments(spell.description);
        Self::from_casting(
            spell.casting,
            presentation::spell_markdown(&description, builtin).into(),
        )
    }

    /// A linked sheet supplies its own description, even when the spell is also in the Library.
    pub fn from_casting(casting: &serde_yaml_ng::Value, description: std::sync::Arc<str>) -> Self {
        Self {
            printed_level: None,
            facts: casting_rows(splat::content::spell::casting_rows(casting), true),
            description,
        }
    }
}

fn casting_rows(rows: Vec<(&str, String)>, card: bool) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    let mut classes = None;
    for (label, value) in rows {
        if value.trim().is_empty() {
            continue;
        }
        let (label, value) = match label {
            "Classes" => {
                classes = Some(value);
                continue;
            }
            "Casting Time" => {
                let value = value.replace("bonus_action", "bonus action");
                let value = match value.strip_suffix(" (Ritual)") {
                    Some("") => "Ritual".into(),
                    Some(time) => format!("{time} or Ritual"),
                    None => value,
                };
                (if card { "Casting time" } else { label }, value)
            }
            "Duration" if card => {
                let duration = value
                    .strip_prefix("Concentration, ")
                    .map(str::to_owned)
                    .unwrap_or(value);
                (label, duration)
            }
            "Duration" | "Range" | "Components" => (label, value),
            "Level" | "School" | "Concentration" if card => (label, value),
            _ => continue,
        };
        if !value.trim().is_empty() {
            facts.push((label.to_owned(), value));
        }
    }
    if let Some(classes) = classes {
        facts.push(("Classes".into(), classes));
    }
    facts
}

/// Library and Lookup index and quote the facts the reader shows. The
/// description no longer needs to repeat them for a material search to work.
pub(crate) fn spell_search(entry: &Entry) -> String {
    let Some(casting) = entry
        .fields
        .get("splat_spell")
        .filter(|_| entry.kind == "spell")
    else {
        return String::new();
    };
    let mut words = match super::spell_kind(casting) {
        Some((_, kind)) => kind,
        None => {
            // A mistyped level must not hide a readable school, or vice versa.
            casting_rows(splat::content::spell::casting_rows(casting), true)
                .into_iter()
                .filter(|(label, _)| matches!(label.as_str(), "Level" | "School"))
                .map(|(label, value)| format!("{label}: {value}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };
    for (label, value) in spell_facts(casting) {
        words.push_str(&format!("\n{label}: {value}"));
    }
    words.push('\n');
    crate::note_editor::comments::without_comments(&words).into_owned()
}

/// Encounter facts and completion mode.
pub fn preparation_parts(entry: &Entry) -> (Vec<Vec<(String, String)>>, Option<String>) {
    let mut groups = Vec::new();
    let mut completion = None;
    if let Some(encounter) = entry.fields.get("splat_encounter") {
        let mut facts = Vec::new();
        if let Some(roster) = encounter.get("roster").and_then(|v| v.as_sequence()) {
            let participants = splat::content::row_count::participants(roster);
            facts.push(("Participants".into(), participants.to_string()));
        }
        if let Some(sides) = encounter.get("sides").and_then(|v| v.as_mapping()) {
            facts.push(("Sides".into(), sides.len().to_string()));
        }
        if let Some(rounds) = encounter.get("limits").and_then(|v| v.get("rounds")) {
            facts.push(("Round limit".into(), display_value(rounds)));
        }
        groups.push(facts);
        completion = encounter
            .get("completion")
            .and_then(|v| v.get("mode"))
            .map(display_value);
    }
    (groups, completion)
}

/// Generated item source tables contain JSON. Hide it only if it exactly
/// matches the item fields displayed above; unmatched source always stays.
pub fn represented_item_source(entry: &Entry, source: &str) -> bool {
    let Some((caption, json)) = source.trim().split_once("\n\n") else {
        return false;
    };
    caption.starts_with("Source table, SRD 5.2.1 page ")
        && serde_yaml_ng::from_str::<serde_yaml_ng::Value>(json)
            .ok()
            .as_ref()
            .is_some_and(|value| Some(value) == entry.fields.get("splat_item"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campaign_spell_uses_the_book_fact_order_and_true_flags_only() {
        let mut spell: serde_yaml_ng::Value = serde_yaml_ng::from_str("level: 3\nschool: evocation\ncasting_time: Action\nrange: 150 feet\ncomponents: [V, S, M]\nduration: up to 1 minute\nconcentration: false\nritual: false\n").unwrap();
        let facts = spell_facts(&spell);
        assert_eq!(
            facts
                .iter()
                .map(|(label, value)| (label.as_str(), value.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Casting Time", "Action"),
                ("Range", "150 feet"),
                ("Components", "V, S, M"),
                ("Duration", "up to 1 minute"),
            ]
        );
        for feet in ["0", "null"] {
            spell["range"] =
                serde_yaml_ng::from_str(&format!("{{feet: {feet}, origin: Touch}}")).unwrap();
            assert_eq!(spell_facts(&spell)[1].1, "Touch");
        }
        spell["concentration"] = true.into();
        spell["ritual"] = true.into();
        let facts = spell_facts(&spell);
        assert_eq!(facts[0].1, "Action or Ritual");
        assert_eq!(facts[3].1, "Concentration, up to 1 minute");
        // A spell with a class list shows it, after the facts a DM casts by.
        spell["classes"] = serde_yaml_ng::from_str("[wizard, sorcerer]").unwrap();
        let facts = spell_facts(&spell);
        assert_eq!(
            facts
                .last()
                .map(|(label, value)| (label.as_str(), value.as_str())),
            Some(("Classes", "Wizard, Sorcerer"))
        );
    }

    #[test]
    fn source_facts_keep_wrapped_materials_and_unrecognised_prose() {
        let source = "Level 1 Abjuration (Wizard)\\\nCasting Time: Action\\\nComponents: V, M (a long\\\nstrand of copper wire)\\\nDuration: 1 hour\\\nKeep this custom rule.\\\nRange: This is part of the rule.";
        let (facts, prose) = source_facts(source);
        assert_eq!(facts[2].1, "V, M (a long strand of copper wire)");
        assert_eq!(facts[0].1, "Level 1 Abjuration (Wizard)");
        assert!(prose.contains("Keep this custom rule."));
        assert!(prose.contains("Range: This is part of the rule."));
        assert!(!prose.contains("Casting Time:"));
    }

    /// An encounter's Participants figure counts what each Roster row brings
    /// (`row_count::brings`): a row's Count, and one for a party row whatever its Count says.
    #[test]
    fn an_encounter_counts_the_creatures_its_rows_bring() {
        let text = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\n\
                    splat_kind: encounter\n\
                    splat_name: Bridge\n---\n\n## Roster\n\n\
                    | Side | Count | Creature | Name | Changes | Note |\n\
                    | --- | --- | --- | --- | --- | --- |\n\
                    | party | 2 | [[Hero]] | | | |\n\
                    | enemies | 3 | [[Wolf]] | | | |\n\
                    | enemies | | [[Bat]] | | | |\n";
        let entry = Entry::parse("Encounters/Bridge.md", text).unwrap();
        let (groups, _) = preparation_parts(&entry);
        assert_eq!(
            groups[0][0],
            ("Participants".to_owned(), "5".to_owned()),
            "one hero, three wolves and a bat"
        );
    }

    #[test]
    fn item_source_is_hidden_only_when_fully_represented() {
        let path = "definitions/equipment/longsword.md";
        let text = splat::content::definitions::source_file(path).unwrap();
        let entry = Entry::parse(path, text).unwrap();
        let sections = presentation::reading_sections(&entry.body, &entry.name);
        let source = sections
            .iter()
            .find(|s| s.title == "Source text")
            .unwrap()
            .body;
        assert!(represented_item_source(&entry, source));
        assert!(!represented_item_source(
            &entry,
            &source.replace("1d8", "2d8")
        ));
        assert!(!represented_item_source(
            &entry,
            &format!("{source}\nCustom rule.")
        ));
    }
}
