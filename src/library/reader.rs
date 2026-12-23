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
    let item = item_summary(entry).unwrap_or_default();
    let casting = entry.fields.get("splat_spell");
    let casts = casting.map(spell_facts).unwrap_or_default();
    let kind = casting.map(|casting| {
        let classes = casts.iter().find(|(label, _)| label == "Classes");
        let names = classes.map_or("", |(_, names)| names);
        format!("{} {names}", spell_identity(casting))
    });
    let rows = item.facts.iter().chain(&casts);
    let rows = rows.map(|(label, value)| format!("{label} {value}"));
    rows.chain(kind).chain([item.identity]).collect()
}

/// The words of a value that the note has.
pub fn shown(value: &Value) -> Option<String> {
    (!blank(value)).then(|| display_value(value))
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
        _ => {
            let words = serde_yaml_ng::to_string(value).unwrap_or_default();
            let words = words.trim();
            words.strip_suffix(".0").unwrap_or(words).to_owned()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemSummary {
    pub identity: String,
    pub facts: Vec<(String, String)>,
}

/// An item's identity line and its facts, as the book prints them.
pub fn item_summary(entry: &Entry) -> Option<ItemSummary> {
    let fields = entry.fields.get("splat_item")?;
    let item = fields.as_mapping()?;
    let (armor, weapon) = (&fields["armor"], &fields["weapon"]);
    let first = |values: &[&Value]| values.iter().find_map(|value| shown(value));
    let cased = |words: Option<String>| words.map(|words| presentation::book_case(&words));
    let kind = cased(shown(&fields["category"]));
    let group = cased(first(&[
        &armor["category"],
        &fields["weapon_category"],
        &weapon["category"],
    ]));
    let kind = match (group, kind) {
        (Some(group), Some(kind)) if group == "Shield" => Some(format!("{kind} ({group})")),
        (Some(group), Some(kind)) if !group.ends_with(&kind) => Some(format!("{group} {kind}")),
        (group, kind) => group.or(kind),
    };
    let rarity = cased(shown(&fields["rarity"]));
    let mut identity = [kind, rarity]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    match fields["equipment"]["attunement"].as_str() {
        None | Some("none" | "") => {}
        Some("required") => identity.push_str(" (Requires Attunement)"),
        Some(value) => {
            let value = style::human_label(value);
            identity.push_str(&format!(" (Requires Attunement {value})"));
        }
    }
    let stealth = armor["stealth_disadvantage"] == true || armor["stealth"] == "disadvantage";
    let feet = |key: &str| weapon[key].as_u64().filter(|feet| *feet > 0);
    let range = feet("range_feet").zip(feet("long_range_feet"));
    let names = fields["properties"].as_sequence().map(|properties| {
        let names = properties
            .iter()
            .filter_map(|property| shown(&property["name"]));
        names.collect::<Vec<_>>().join(", ")
    });
    let properties = first(&[&fields["properties_text"]]).or(names);
    let price = measured(&fields["price"]).map(|price| match shown(&fields["price"]["unit"]) {
        Some(_) => price.to_uppercase(),
        None => price,
    });
    let facts = [
        ("Damage", damage(fields)),
        (
            "Range",
            range.map(|(near, far)| format!("{near}/{far} ft.")),
        ),
        (
            "Properties",
            properties.filter(|words| !matches!(words.as_str(), "" | "—")),
        ),
        (
            "Mastery",
            cased(first(&[&fields["mastery"], &weapon["mastery"]])),
        ),
        ("AC", armor_class(armor).or(shown(&fields["armor_class"]))),
        (
            "Strength",
            first(&[&armor["strength_minimum"], &armor["strength_requirement"]]),
        ),
        ("Stealth", stealth.then(|| "Disadvantage".into())),
        (
            "Weight",
            measured(&fields["mass"]).filter(|mass| !mass.starts_with("0 ")),
        ),
        ("Cost", price),
    ];
    // Splat's own words for how it keeps and counts an item are no facts of the book.
    const KNOWN: [&str; 11] = [
        "damage",
        "armor_class",
        "price",
        "mass",
        "category",
        "rarity",
        "weapon_category",
        "properties_text",
        "mastery",
        "stackable",
        "properties",
    ];
    let more = item.iter().filter_map(|(key, value)| {
        let key = key.as_str().filter(|key| !KNOWN.contains(key))?;
        let scalar = !value.is_mapping() && !value.is_sequence();
        scalar.then(|| Some((key.replace('_', " "), shown(value)?)))?
    });
    let facts = facts.into_iter();
    let facts = facts.filter_map(|(label, value)| Some((label.to_owned(), value?)));
    Some(ItemSummary {
        identity,
        facts: facts.chain(more).collect(),
    })
}

/// `2 lb`, `10 gp`. A value in another form keeps its own words.
fn measured(value: &Value) -> Option<String> {
    let amount = value.get("value").and_then(shown);
    let unit = value.get("unit").and_then(shown);
    match amount.zip(unit) {
        Some((amount, unit)) => Some(format!("{amount} {unit}")),
        None => shown(value),
    }
}

fn damage(item: &Value) -> Option<String> {
    let weapon = &item["weapon"];
    let typed = |dice: String, kind: &Value| match shown(kind) {
        Some(kind) => format!("{dice} {}", presentation::book_case(&kind)),
        None => dice,
    };
    for value in [&item["damage"], &weapon["damage"]] {
        match shown(&value["expression"]) {
            Some(dice) => return Some(typed(dice, &value["type"])),
            None if !blank(value) => return shown(value),
            None => {}
        }
    }
    let mut dice = shown(&weapon["damage_dice"]).or(shown(&weapon["damage_fixed"]))?;
    let bonus = weapon["damage_modifier"].as_i64().unwrap_or_default();
    if bonus != 0 && !dice.contains(['+', '-', '\u{2212}']) {
        let sign = if bonus < 0 { '\u{2212}' } else { '+' };
        dice.push_str(&format!(" {sign} {}", bonus.abs()));
    }
    Some(typed(dice, &weapon["damage_type"]))
}

/// `14 + Dex (max 2)` for armor, and `+2` for a shield.
fn armor_class(armor: &Value) -> Option<String> {
    let number = |keys: &[&str]| keys.iter().find_map(|key| armor[*key].as_i64());
    let bonus = armor["contribution"] == "bonus";
    let imported = number(&["value"]);
    if let Some(bonus) = number(&["ac_bonus", "shield_bonus"]).or(imported.filter(|_| bonus)) {
        return Some(crate::design::signed(bonus));
    }
    let base = number(&["base_ac"]).or(imported)?;
    let most = number(&["dexterity_modifier_max", "dexterity_cap"]);
    Some(match most {
        Some(0) => base.to_string(),
        Some(most) => format!("{base} + Dex (max {most})"),
        None if armor["add_dexterity_modifier"] == true => format!("{base} + Dex"),
        None => base.to_string(),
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

/// `Level 2 Evocation`, or the part of it that the note has.
pub fn spell_identity(casting: &Value) -> String {
    if let Some((_, kind)) = super::spell_kind(casting) {
        return kind;
    }
    let rows = splat::content::spell::casting_rows(casting).into_iter();
    let words = rows.filter_map(|(label, value)| match label {
        "Level" if value.parse::<u32>().is_ok() => Some(format!("Level {value}")),
        "Level" | "School" => Some(value).filter(|value| !value.is_empty()),
        _ => None,
    });
    words.collect::<Vec<_>>().join(" ")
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
            "Level" | "School" if card => (label, value),
            "Concentration" if card && value == "Yes" => (label, value),
            _ => continue,
        };
        facts.push((label.to_owned(), value));
    }
    facts.extend(classes);
    facts.retain(|(_, value)| !value.trim().is_empty());
    facts
}

/// The facts of a spell or an item in the words of its reader, for the search.
pub(crate) fn facts_search(entry: &Entry) -> String {
    let (identity, facts) = match entry.fields.get("splat_spell") {
        Some(casting) if entry.kind == "spell" => (spell_identity(casting), spell_facts(casting)),
        _ => match item_summary(entry).filter(|_| entry.kind == "item") {
            Some(item) => (item.identity, item.facts),
            None => return String::new(),
        },
    };
    let mut words = identity;
    for (label, value) in facts {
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
    fn an_item_has_the_facts_of_the_book() {
        let facts = |entry: &Entry| {
            let item = item_summary(entry).unwrap();
            let facts = item.facts.iter();
            let facts = facts.map(|(label, value)| format!("; {label} {value}"));
            item.identity + &facts.collect::<String>()
        };
        for (name, expected) in [
            (
                "plate_armor",
                "Heavy Armor; AC 18; Strength 15; Stealth Disadvantage; Weight 65 lb; Cost 1500 GP",
            ),
            (
                "breastplate",
                "Medium Armor; AC 14 + Dex (max 2); Weight 20 lb; Cost 400 GP",
            ),
            ("shield", "Armor (Shield); AC +2; Weight 6 lb; Cost 10 GP"),
        ] {
            let path = format!("definitions/equipment/{name}.md");
            let text = splat::content::definitions::source_file(&path).unwrap();
            assert_eq!(facts(&Entry::parse(&path, text).unwrap()), expected);
        }
        // Gear that a sheet brought, and a price in the DM's own words.
        let text = crate::library::note_text("Gear", "item", None);
        let mut gear = Entry::parse("Gear.md", &text).unwrap();
        for (fields, expected) in [
            (
                "{stackable: false, armor: {value: 2, contribution: bonus}}",
                "; AC +2",
            ),
            (
                "{category: weapon, weapon: {damage_dice: 1d6, damage_modifier: 1, damage_type: piercing, range_feet: 80, long_range_feet: 320}, properties: [{name: Ammunition}, {name: Two-Handed}]}",
                "Weapon; Damage 1d6 + 1 Piercing; Range 80/320 ft.; Properties Ammunition, Two-Handed",
            ),
            ("{price: two gold rings}", "; Cost two gold rings"),
        ] {
            let fields: Value = serde_yaml_ng::from_str(fields).unwrap();
            gear.fields.insert("splat_item".into(), fields);
            assert_eq!(facts(&gear), expected);
        }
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
