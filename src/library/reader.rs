//! A common reading layout for all non-creature entries.
use super::presentation;
use crate::design::reader as style;
use serde_yaml_ng::Value;
use splat::content::Entry;

/// The `Label: value` lines at the start of a built-in entry, then the rest of its text.
pub fn source_facts(source: &str) -> (Vec<(String, String)>, String) {
    let text = presentation::overview_markdown(source);
    let (first, rest) = text.split_once("\n\n").unwrap_or((&text, ""));
    let facts = first.lines().map(|line| {
        let (label, value) = line.trim_end_matches('\\').split_once(": ")?;
        let name = label.split(' ').count() <= 2 && !value.trim().is_empty();
        name.then(|| (label.to_owned(), value.trim().to_owned()))
    });
    match facts.collect::<Option<Vec<_>>>() {
        Some(facts) => (facts, rest.to_owned()),
        None => (Vec::new(), text),
    }
}

/// The facts that the page has for an item or a spell.
pub fn shown_facts(entry: &Entry) -> Vec<String> {
    let item = item_summary_parts(entry).unwrap_or_default();
    let casting = entry.fields.get("splat_spell");
    let casts = casting.map(spell_facts).unwrap_or_default();
    let kind = casting.and_then(super::spell_kind).map(|(_, kind)| {
        let classes = casts.iter().find(|(label, _)| label == "Classes");
        format!("{kind} {}", classes.map_or("", |(_, names)| names))
    });
    let rows = item.facts.iter().chain(&item.details).chain(&casts);
    let rows = rows.map(|(label, value)| format!("{label} {value}"));
    rows.chain(kind).chain([item.identity]).collect()
}

pub fn display_value(value: &Value) -> String {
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemSummary {
    pub identity: String,
    pub facts: Vec<(String, String)>,
    pub details: Vec<(String, String)>,
}

pub fn item_summary_parts(entry: &Entry) -> Option<ItemSummary> {
    let fields = entry.fields.get("splat_item")?;
    let item = fields.as_mapping()?;
    let kinds = ["weapon_category", "category", "rarity"];
    let kinds = kinds.into_iter().filter_map(|key| item.get(key));
    let kinds: Vec<_> = kinds
        .map(|value| presentation::book_case(&display_value(value)))
        .collect();
    let mut identity = kinds.join(", ");
    match fields["equipment"]["attunement"].as_str() {
        None | Some("none" | "") => {}
        Some("required") => identity.push_str(" (Requires Attunement)"),
        Some(value) => {
            let value = style::human_label(value);
            identity.push_str(&format!(" (Requires Attunement {value})"));
        }
    }
    let mut facts = Vec::new();
    if let Some(ac) = fields["armor"].get("base_ac") {
        facts.push(("Base AC".into(), display_value(ac)));
    }
    for (key, label) in [
        ("damage", "Damage"),
        ("armor_class", "Armor class"),
        ("price", "Cost"),
        ("mass", "Weight"),
    ] {
        let Some(value) = item.get(key) else { continue };
        let pair = |amount: &str, unit: &str| {
            let amount = display_value(value.get(amount)?);
            let unit = value.get(unit).map(display_value).unwrap_or_default();
            Some(format!("{amount} {unit}"))
        };
        let simple = value.as_mapping().is_some_and(|map| map.len() <= 2);
        let words = simple.then(|| pair("value", "unit").or_else(|| pair("expression", "type")));
        let words = words.flatten().unwrap_or_else(|| display_value(value));
        facts.push((label.into(), words));
    }
    let shown = [
        "damage",
        "armor_class",
        "price",
        "mass",
        "category",
        "rarity",
        "weapon_category",
    ];
    let details = item.iter().filter_map(|(key, value)| {
        let key = key.as_str().filter(|key| !shown.contains(key))?;
        let label = key.trim_end_matches("_text").replace('_', " ");
        (!value.is_mapping() && !value.is_sequence()).then(|| (label, display_value(value)))
    });
    Some(ItemSummary {
        identity,
        facts,
        details: details.collect(),
    })
}

pub fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Sequence(values) => values.iter().all(blank),
        Value::Mapping(values) => values.values().all(blank),
        _ => false,
    }
}

pub fn spell_facts(spell: &Value) -> Vec<(String, String)> {
    casting_rows(splat::content::spell::casting_rows(spell), false)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpellDisplay {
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

    pub fn from_casting(casting: &Value, description: std::sync::Arc<str>) -> Self {
        Self {
            printed_level: None,
            facts: casting_rows(splat::content::spell::casting_rows(casting), true),
            description,
        }
    }
}

/// The facts of a spell in the words of the reader. A card also has its level and school.
fn casting_rows(rows: Vec<(&str, String)>, card: bool) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    let mut classes = None;
    for (label, value) in rows {
        let (label, value) = match label {
            "Classes" => {
                classes = Some((label.to_owned(), value));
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
                let words = value.strip_prefix("Concentration, ").unwrap_or(&value);
                (label, words.to_owned())
            }
            "Duration" | "Range" | "Components" => (label, value),
            "Level" | "School" | "Concentration" if card => (label, value),
            _ => continue,
        };
        facts.push((label.to_owned(), value));
    }
    facts.extend(classes);
    facts.retain(|(_, value)| !value.trim().is_empty());
    facts
}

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
        None => casting_rows(splat::content::spell::casting_rows(casting), true)
            .into_iter()
            .filter(|(label, _)| matches!(label.as_str(), "Level" | "School"))
            .map(|(label, value)| format!("{label}: {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    for (label, value) in spell_facts(casting) {
        words.push_str(&format!("\n{label}: {value}"));
    }
    words.push('\n');
    crate::note_editor::comments::without_comments(&words).into_owned()
}

/// The counts of an encounter's setup, and how the fight ends.
pub fn preparation_parts(entry: &Entry) -> (Vec<(String, String)>, Option<String>) {
    let Some(encounter) = entry.fields.get("splat_encounter") else {
        return Default::default();
    };
    let roster = encounter["roster"].as_sequence();
    let count = |roster| splat::content::row_count::participants(roster).to_string();
    let sides = encounter["sides"].as_mapping();
    let rounds = encounter["limits"].get("rounds");
    let facts = [
        ("Participants", roster.map(|roster| count(roster))),
        ("Sides", sides.map(|sides| sides.len().to_string())),
        ("Round limit", rounds.map(display_value)),
    ];
    let facts = facts
        .into_iter()
        .filter_map(|(label, value)| Some((label.to_owned(), value?)));
    let completion = encounter["completion"].get("mode").map(display_value);
    (facts.collect(), completion)
}

pub fn represented_item_source(entry: &Entry, source: &str) -> bool {
    let Some((caption, json)) = source.trim().split_once("\n\n") else {
        return false;
    };
    caption.starts_with("Source table, SRD 5.2.1 page ")
        && serde_yaml_ng::from_str::<Value>(json)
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
    fn source_facts_are_the_labelled_lines_of_the_first_paragraph() {
        let (facts, prose) = source_facts("Type: Trap\\\nCost: 5 GP\n\nRange: This is a rule.");
        assert_eq!(facts[1], ("Cost".to_owned(), "5 GP".to_owned()));
        assert_eq!(prose, "Range: This is a rule.");
        let custom = "Type: Trap\\\nKeep this rule.";
        assert_eq!(source_facts(custom), (Vec::new(), custom.to_owned()));

        let text = crate::library::note_text("Veil", "item", None);
        let item = Entry::parse("Veil.md", &text).unwrap();
        let source = "Wondrous Item, Common\\\nCurse: fades at noon";
        let kept = presentation::without_shown(source, &shown_facts(&item));
        assert_eq!(kept, "Curse: fades at noon");
    }

    #[test]
    fn an_encounter_counts_the_creatures_its_rows_bring() {
        let text = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\n\
                    splat_kind: encounter\n\
                    splat_name: Bridge\n---\n\n## Roster\n\n\
                    | Side | Count | Creature | Name | Changes | Note |\n\
                    | --- | --- | --- | --- | --- | --- |\n\
                    | party | 2 | [[Guard]] | | | |\n\
                    | enemies | 3 | [[Wolf]] | | | |\n\
                    | enemies | | [[Bat]] | | | |\n";
        let entry = Entry::parse("Encounters/Bridge.md", text).unwrap();
        let (facts, _) = preparation_parts(&entry);
        assert_eq!(
            facts[0],
            ("Participants".to_owned(), "6".to_owned()),
            "two allied guards, three wolves and a bat"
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
