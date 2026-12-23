//! A common reading layout for all non-creature entries.
use super::presentation;
use crate::design::reader as style;
use serde_yaml_ng::{Mapping, Value};
use splat::content::Entry;
use splat::content::overrides::Overrides;
use splat::content::row_count::{RowCount, is_party};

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

/// The fields of an item that no line has yet. At the end each of them gets a line of its own, so a
/// fact in a form that Splat does not know stays on the page.
struct Left(Value);

impl Left {
    /// What `read` makes of this field. A field that it does not know stays.
    fn take<T>(&mut self, place: &str, read: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        let mut keys = place.split('/');
        let field = keys.try_fold(&mut self.0, |at, key| at.get_mut(key))?;
        let read = read(field)?;
        *field = Value::Null;
        Some(read)
    }

    /// The first of these fields that has words. A second one with the same words is no other fact.
    fn first(
        &mut self,
        places: &[&str],
        read: impl Fn(&Value) -> Option<String>,
    ) -> Option<String> {
        let plain = |words: &str| words.to_lowercase().replace('_', " ");
        let mut found: Option<String> = None;
        for place in places {
            let new = self.take(place, |field| {
                let words = read(field)?;
                let same = |found: &String| plain(found) == plain(&words);
                found.as_ref().is_none_or(same).then_some(words)
            });
            found = found.or(new);
        }
        found
    }

    fn number(&mut self, places: &[&str]) -> Option<i64> {
        places.iter().find_map(|place| self.take(place, number))
    }

    fn rows(self) -> Vec<(String, String)> {
        // Splat's own words for how it keeps and counts an item are no facts of the book.
        const OWN: [&str; 6] = ["id", "key", "link", "stackable", "equipment", "containment"];
        let mut rows = Vec::new();
        let mut add = |key: &Value, value: &Value| {
            let label = display_value(key);
            let label = label.trim_end_matches("_text").replace('_', " ");
            rows.extend(shown(value).map(|words| (label, words)));
        };
        for (key, value) in self.0.as_mapping().into_iter().flatten() {
            let name = key.as_str().unwrap_or_default();
            match value.as_mapping() {
                _ if OWN.contains(&name) => {}
                Some(fields) if ["armor", "weapon"].contains(&name) => {
                    fields.iter().for_each(|(key, value)| add(key, value));
                }
                _ => add(key, value),
            }
        }
        rows
    }
}

/// An item's identity line and its facts, as the book prints them.
pub fn item_summary(entry: &Entry) -> Option<ItemSummary> {
    let fields = entry.fields.get("splat_item")?;
    fields.as_mapping()?;
    let left = &mut Left(fields.clone());
    let cased = |words: Option<String>| words.map(|words| presentation::book_case(&words));
    let kind = cased(left.take("category", shown));
    let groups = ["armor/category", "weapon_category", "weapon/category"];
    let kind = match (cased(left.first(&groups, shown)), kind) {
        (Some(group), Some(kind)) if group == "Shield" => Some(format!("{kind} ({group})")),
        (Some(group), Some(kind)) if !group.ends_with(&kind) => Some(format!("{group} {kind}")),
        (group, kind) => group.or(kind),
    };
    let rarity = cased(left.take("rarity", shown));
    let identity = [kind, rarity].into_iter().flatten().collect::<Vec<_>>();
    let mut identity = identity.join(", ");
    match fields["equipment"]["attunement"].as_str() {
        None | Some("none" | "") => {}
        Some("required") => {
            let by = shown(&fields["equipment"]["attunement_requirement_text"]);
            let by = by.map(|who| format!(" by {who}")).unwrap_or_default();
            identity.push_str(&format!(" (Requires Attunement{by})"));
        }
        Some(value) => {
            let value = style::human_label(value);
            identity.push_str(&format!(" (Requires Attunement {value})"));
        }
    }
    let facts = [
        ("Damage", damage(left)),
        ("Range", range(left)),
        ("Properties", properties(left)),
        (
            "Mastery",
            cased(left.first(&["mastery", "weapon/mastery"], shown)),
        ),
        (
            "AC",
            armor_class(left).or_else(|| left.take("armor_class", shown)),
        ),
        (
            "Strength",
            left.first(
                &["armor/strength_minimum", "armor/strength_requirement"],
                shown,
            ),
        ),
        ("Stealth", stealth(left)),
        (
            "Weight",
            left.take("mass", |mass| Some(weight(mass))).flatten(),
        ),
        (
            "Cost",
            left.take("price", |price| {
                let coins = pair(price, ["value", "unit"]).map(|words| words.to_uppercase());
                coins.or(shown(price))
            }),
        ),
    ];
    let facts = facts.into_iter();
    let facts = facts.filter_map(|(label, value)| Some((label.to_owned(), value?)));
    let mut facts: Vec<_> = facts.collect();
    let left = std::mem::replace(left, Left(Value::Null));
    facts.extend(left.rows());
    Some(ItemSummary { identity, facts })
}

/// A number, also one that is written as text.
fn number(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// `2 lb`, from the two fields of a value. Nothing when the value says more than these two.
fn pair(value: &Value, keys: [&str; 2]) -> Option<String> {
    let more = |(key, value): (&Value, &Value)| {
        !blank(value) && !keys.iter().any(|known| key.as_str() == Some(known))
    };
    if value.as_mapping()?.iter().any(more) {
        return None;
    }
    let amount = shown(&value[keys[0]])?;
    Some(match shown(&value[keys[1]]) {
        Some(unit) => format!("{amount} {unit}"),
        None => amount,
    })
}

/// A weight in words. The number 0 is no weight. All other words stay.
fn weight(mass: &Value) -> Option<String> {
    let pair = pair(mass, ["value", "unit"]);
    let amount = if pair.is_some() { &mass["value"] } else { mass };
    let none = shown(amount).as_deref() == Some("0");
    pair.or_else(|| shown(mass)).filter(|_| !none)
}

fn damage(left: &mut Left) -> Option<String> {
    let typed = |value: &Value| {
        let kind = shown(&value["type"]).map(|kind| presentation::book_case(&kind));
        let words = pair(value, ["expression", "type"])?;
        let dice = shown(&value["expression"])?;
        Some(kind.map_or(words, |kind| format!("{dice} {kind}")))
    };
    let places = ["damage", "weapon/damage"];
    if let Some(damage) = left.first(&places, |value| typed(value).or_else(|| shown(value))) {
        return Some(damage);
    }
    let mut dice = left.first(&["weapon/damage_dice", "weapon/damage_fixed"], shown)?;
    let bonus = left.number(&["weapon/damage_modifier"]).unwrap_or_default();
    if bonus != 0 && !dice.contains(['+', '-', '\u{2212}']) {
        let sign = if bonus < 0 { '\u{2212}' } else { '+' };
        dice.push_str(&format!(" {sign} {}", bonus.abs()));
    }
    Some(match left.take("weapon/damage_type", shown) {
        Some(kind) => format!("{dice} {}", presentation::book_case(&kind)),
        None => dice,
    })
}

fn range(left: &mut Left) -> Option<String> {
    let places = ["weapon/range_feet", "weapon/long_range_feet"];
    let [near, far] = places.map(|place| left.number(&[place]).filter(|feet| *feet > 0));
    match (near, far) {
        (Some(near), Some(far)) if near != far => Some(format!("{near}/{far} ft.")),
        (near, far) => near.or(far).map(|feet| format!("{feet} ft.")),
    }
}

/// The names of the properties. The numbers of a throw and of two hands stand in them, as in the book.
fn properties(left: &mut Left) -> Option<String> {
    let name = |property: &Value| {
        let known = |(key, value): (&Value, &Value)| {
            blank(value) || matches!(key.as_str(), Some("name" | "description"))
        };
        let named = property
            .as_mapping()
            .is_some_and(|fields| fields.iter().all(known));
        let name = shown(&property["name"]).filter(|_| named);
        name.or_else(|| shown(property))
    };
    let names = left.first(&["properties_text", "properties"], |value| {
        let Some(all) = value.as_sequence() else {
            return shown(value);
        };
        let names = all.iter().filter_map(name).collect::<Vec<_>>().join(", ");
        (!names.is_empty()).then_some(names)
    });
    let mut names = names.filter(|names| names != "—").unwrap_or_default();
    let thrown = left.take("weapon/thrown", |thrown| {
        let [near, far] = ["normal_feet", "long_feet"].map(|key| number(&thrown[key]));
        let range = format!("Thrown (Range {}/{})", near?, far?);
        pair(thrown, ["normal_feet", "long_feet"]).map(|_| range)
    });
    let versatile = left.take("weapon/versatile", |versatile| {
        let two = blank(&versatile["hands"]) || number(&versatile["hands"]) == Some(2);
        pair(versatile, ["expression", "hands"]).filter(|_| two)?;
        Some(format!("Versatile ({})", shown(&versatile["expression"])?))
    });
    for property in [thrown, versatile].into_iter().flatten() {
        if !names.contains(&property) {
            let comma = if names.is_empty() { "" } else { ", " };
            names.push_str(&format!("{comma}{property}"));
        }
    }
    (!names.is_empty()).then_some(names)
}

/// `14 + Dex (max 2)` for armor, and `+2` for a shield.
fn armor_class(left: &mut Left) -> Option<String> {
    let bonus = left.take("armor/contribution", |value| match value.as_str()? {
        "bonus" => Some(true),
        "base" => Some(false),
        _ => None,
    });
    let bonuses = ["armor/ac_bonus", "armor/shield_bonus", "armor/value"];
    let known = if bonus == Some(true) { 3 } else { 2 };
    if let Some(bonus) = left.number(&bonuses[..known]) {
        return Some(crate::design::signed(bonus));
    }
    let base = left.number(&["armor/base_ac", "armor/value"])?;
    let most = left.number(&["armor/dexterity_modifier_max", "armor/dexterity_cap"]);
    let added = left.take("armor/add_dexterity_modifier", Value::as_bool);
    Some(match most {
        Some(0) => base.to_string(),
        Some(most) => format!("{base} + Dex (max {most})"),
        None if added == Some(true) => format!("{base} + Dex"),
        None => base.to_string(),
    })
}

fn stealth(left: &mut Left) -> Option<String> {
    let bad = left.take("armor/stealth_disadvantage", Value::as_bool);
    let said = |value: &Value| {
        value
            .as_str()
            .filter(|words| *words == "disadvantage")
            .map(drop)
    };
    let said = left.take("armor/stealth", said);
    (bad == Some(true) || said.is_some()).then(|| "Disadvantage".into())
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
        _ => match item_summary(entry) {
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

/// An encounter or a group as the DM looks at it: the enemies first, each with the count, AC and
/// HP after the changes of its line, then the party by name, then the notes. `None` when the file
/// has no roster that Splat can read.
pub fn roster_body<'a>(
    entry: &Entry,
    find: impl Fn(&splat::content::Reference) -> Option<&'a Entry>,
) -> Option<String> {
    let encounter = entry.fields.get("splat_encounter");
    let group = entry.fields.get("splat_encounter_group");
    let roster = match (encounter, group) {
        (Some(encounter), _) => &encounter["roster"],
        (None, group) => &group?["members"],
    };
    let group_side = group.and_then(|group| group["side"].as_str());
    // Each side with its lines: the creature, its AC and HP, and how many there are.
    type Line = ([String; 3], u64);
    let mut sides: Vec<(&str, Vec<Line>)> = Vec::new();
    for slot in roster.as_sequence()? {
        let side = slot["side"].as_str().or(group_side)?.trim();
        let changes = Overrides::parse(slot["overrides"].as_mapping().unwrap_or(&Mapping::new()));
        let reference = serde_yaml_ng::from_value(slot["creature"].clone()).ok();
        let line = match reference.and_then(|reference| find(&reference)) {
            Some(creature) => {
                let changed = changes.and_then(|changes| changes.resolve_for(creature, side));
                let changed = changed.ok();
                let stat = |now: Option<i64>, key| {
                    let now = now.or_else(|| creature.stat(key));
                    now.map_or_else(|| "?".to_owned(), |now| now.to_string())
                };
                let ac = stat(
                    changed.as_ref().and_then(|now| now.armor_class),
                    "armor_class",
                );
                let hp = stat(changed.as_ref().and_then(|now| now.max_hp), "max_hp");
                let name = changed.map(|now| now.name);
                let link = match name.filter(|name| *name != creature.name) {
                    Some(name) => format!("[[{}|{name}]]", creature.name),
                    None => format!("[[{}]]", creature.name),
                };
                [link, ac, hp]
            }
            None => {
                let name = changes.ok().and_then(|changes| changes.name);
                let name = name.unwrap_or_else(|| "A creature that Splat cannot find".to_owned());
                [name, "?".to_owned(), "?".to_owned()]
            }
        };
        let count = slot["count"].as_u64().map_or(RowCount::ONE, RowCount::new);
        let at = sides.iter().position(|(other, _)| *other == side);
        let at = at.unwrap_or_else(|| {
            sides.push((side, Vec::new()));
            sides.len() - 1
        });
        let lines = &mut sides[at].1;
        match lines.iter_mut().find(|(other, _)| *other == line) {
            Some((_, more)) => *more += count.get(),
            None => lines.push((line, count.get())),
        }
    }
    let (party, others): (Vec<_>, Vec<_>) = sides.into_iter().partition(|(side, _)| is_party(side));
    let of = |link: &str, count: u64| match count {
        1 => link.to_owned(),
        _ => format!("{count} × {link}"),
    };
    let mut body = String::new();
    for (side, lines) in others {
        let side = style::human_label(side);
        body.push_str(&format!("| {side} | AC | HP |\n| --- | --- | --- |\n"));
        for ([link, ac, hp], count) in lines {
            let link = of(&link, count).replace('|', "\\|");
            body.push_str(&format!("| {link} | {ac} | {hp} |\n"));
        }
        body.push('\n');
    }
    for (side, lines) in party {
        let names = lines.iter().map(|([link, ..], count)| of(link, *count));
        let names = names.collect::<Vec<_>>().join(", ");
        body.push_str(&format!("**{}:** {names}\n\n", style::human_label(side)));
    }
    body.push_str(&splat::content::list_formats::prose(entry));
    Some(body)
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
    fn an_encounter_shows_the_enemies_first_with_the_changes_of_their_lines() {
        let yaml = |text: &str| serde_yaml_ng::from_str::<Mapping>(text).unwrap();
        let creature = |name: &str, id: u32, stats: &str| {
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-{id:012}\n\
                 splat_kind: creature\nsplat_name: {name}\n---\n"
            );
            let mut entry = Entry::parse(&format!("Creatures/{name}.md"), &text).unwrap();
            entry.fields.extend(yaml(stats));
            entry
        };
        let stats = "splat_stats: {armor_class: {value: 13}, max_hp: {value: 11}}";
        let wolf = creature("Wolf", 2, stats);
        let guard = creature("Guard", 3, "{}");
        let id = |entry: &Entry| format!("{{id: {}}}", entry.id);
        let fields = format!(
            "splat_encounter:\n  roster:\n\
             \x20 - {{key: a, creature: {guard}, side: party, count: 2}}\n\
             \x20 - {{key: b, creature: {wolf}, side: enemies, count: 3}}\n\
             \x20 - {{key: c, creature: {wolf}, side: enemies}}\n\
             \x20 - {{key: d, creature: {wolf}, side: enemies, overrides: {{name: Fang, max_hp: {{add: 10}}}}}}\n\
             \x20 completion: {{mode: manual}}\n\x20 limits: {{rounds: 20}}\n",
            guard = id(&guard),
            wolf = id(&wolf),
        );
        let mut entry = Entry::parse(
            "Encounters/Bridge.md",
            "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\n\
             splat_kind: encounter\nsplat_name: Bridge\n---\n\nThe ice is thin.\n",
        )
        .unwrap();
        entry.fields.extend(yaml(&fields));
        let all = [&wolf, &guard];
        let body = roster_body(&entry, |reference| {
            let mut all = all.into_iter();
            all.find(|entry| *reference == splat::content::Reference::Id(entry.id))
        });
        assert_eq!(
            body.unwrap(),
            "| Enemies | AC | HP |\n| --- | --- | --- |\n\
             | 4 × [[Wolf]] | 13 | 11 |\n\
             | [[Wolf\\|Fang]] | 13 | 21 |\n\n\
             **Party:** 2 × [[Guard]]\n\n\
             The ice is thin."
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
            // No weight is no fact. Words that start with a 0 are one.
            ("{mass: {value: 0, unit: lb}}", ""),
            ("{mass: 0}", ""),
            (
                "{mass: '0 lb while worn, 40 lb otherwise'}",
                "; Weight 0 lb while worn, 40 lb otherwise",
            ),
            // The item that a container is.
            (
                "{id: 00000000-0000-0000-0000-000000000001, link: '[[Backpack]]'}",
                "",
            ),
            // A fact in another form keeps its words.
            (
                "{key: gear, properties: Finesse, armor: {base_ac: '14', magic: wards fire}, price: {value: 5, unit: gp, per: dozen}, charges_text: 3 at dawn}",
                "; Properties Finesse; AC 14; Cost value: 5 · unit: gp · per: dozen; magic wards fire; charges 3 at dawn",
            ),
            (
                "{properties: [Light, {name: Reach, feet: 10}], armor: {base_ac: 13 or more, stealth: advantage}, weapon: {damage: {expression: 1d6, type: fire, when: lit}, range_feet: 30}}",
                "; Damage expression: 1d6 · type: fire · when: lit; Range 30 ft.; Properties Light, name: Reach · feet: 10; base ac 13 or more; stealth advantage",
            ),
            // The weapon of an example package: its throw and its two hands are properties.
            (
                "{weapon: {category: simple_melee, damage: {expression: 1d6, type: piercing}, versatile: {expression: 1d8, hands: 2}, thrown: {normal_feet: 20, long_feet: 60}, mastery: sap}, mass: {value: 3, unit: lb}, stackable: false}",
                "Simple Melee; Damage 1d6 Piercing; Properties Thrown (Range 20/60), Versatile (1d8); Mastery Sap; Weight 3 lb",
            ),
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
