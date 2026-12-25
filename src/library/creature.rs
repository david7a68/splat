//! A reading view of creature values, with the original rules prose retained.
use super::presentation;
use crate::design::{
    self,
    reader::{self as reader_style},
};
use pulldown_cmark::{Event, Options, Tag};
use splat::content::{
    Entry, Reference,
    dice_text::{self, D20, RollLink},
};

pub use splat_content::combat::ABILITIES;
pub const DETAILS: [(&str, &str); 10] = [
    ("movement_text", "Speed"),
    ("skills_text", "Skills"),
    ("resistances_text", "Resistances"),
    ("immunities_text", "Immunities"),
    ("vulnerabilities_text", "Vulnerabilities"),
    ("gear_text", "Gear"),
    ("senses_text", "Senses"),
    ("languages_text", "Languages"),
    ("cr_text", "Challenge"),
    ("habitat_text", "Habitat"),
];

pub fn field<'a>(entry: &'a Entry, key: &str) -> Option<&'a str> {
    entry.fields.get("splat_creature")?.get(key)?.as_str()
}
pub fn stat(entry: &Entry, key: &str) -> Option<i64> {
    entry.fields.stat(key)
}

/// The saves that a stat block gives a bonus of their own: `Dex +5`.
pub fn saves(entry: &Entry) -> Vec<String> {
    let save = |ability: &&str| {
        let bonus = stat(entry, &format!("save_{ability}"))?;
        let mut letters = ability[..3].chars();
        let first = letters.next()?.to_ascii_uppercase();
        Some(format!(
            "{first}{} {}",
            letters.as_str(),
            design::signed(bonus)
        ))
    };
    ABILITIES.iter().filter_map(save).collect()
}

pub fn value(entry: &Entry, key: &str) -> String {
    stat(entry, key).map_or_else(|| "—".into(), |v| v.to_string())
}

pub fn size(entry: &Entry) -> Option<&str> {
    field(entry, "size_options_text").or_else(|| field(entry, "size"))
}

pub fn supports(entry: &Entry, sections: &[presentation::ReadingSection<'_>]) -> bool {
    has_stats(entry)
        && sections
            .iter()
            .any(|section| section.title == "Source text")
}

pub fn has_stats(entry: &Entry) -> bool {
    entry.kind == "creature" && entry.fields.contains_key("splat_stats")
}

/// A number of the stat block in a line of prose: its name, its key and its value.
pub type PrintedVital = (&'static str, &'static str, i64);

fn printed_vital(line: &str) -> Option<PrintedVital> {
    let plain = line.trim().replace('*', "");
    let read = |name, short, key| {
        let rest = plain.strip_prefix(name).or(plain.strip_prefix(short))?;
        let value = rest.strip_prefix([' ', ':'])?.trim_start_matches(':');
        Some((name, key, value.split_whitespace().next()?.parse().ok()?))
    };
    read("Hit Points", "HP", "max_hp").or_else(|| read("Armor Class", "AC", "armor_class"))
}

/// The printed numbers that are not those of the stat block, each with its warning.
pub fn vital_checks(entry: &Entry) -> Vec<(PrintedVital, String)> {
    let mut checks = Vec::new();
    let body = entry.shown_body();
    let body = if has_stats(entry) { &*body } else { "" };
    let events = splat_content::markdown_events::offset_events(body, Options::ENABLE_TABLES);
    let paragraphs = events.filter(|(event, _)| matches!(event, Event::Start(Tag::Paragraph)));
    let lines = paragraphs.flat_map(|(_, range)| body[range].lines());
    for (name, key, printed) in lines.filter_map(printed_vital) {
        if let Some(used) = stat(entry, key).filter(|used| *used != printed) {
            let words = format!("{name} line says {printed}; stat block says {used}.");
            let words = format!("{words} The fight uses {used}.");
            checks.push(((name, key, printed), words));
        }
    }
    checks.dedup();
    checks
}

/// The note with this value in its stat block.
pub fn use_vital(text: &str, entry: &Entry, key: &str, value: i64) -> Result<String, String> {
    let mut stats = entry.fields["splat_stats"].clone();
    stats[key]["value"] = value.into();
    splat::content::formats::patch_model(text, &[("splat_stats", Some(stats))])
        .map_err(|why| format!("{}: {why}", entry.path))
}

pub fn section_prose<'a>(
    entry: &Entry,
    section: &presentation::ReadingSection<'a>,
) -> std::borrow::Cow<'a, str> {
    if section.title == "Source text" {
        rules_prose(entry, section.body).into()
    } else if splat::content::has_data_marker(section.body) {
        authored_prose(section.body).into()
    } else {
        section.body.into()
    }
}

/// The rules in a creature's printed text, without the lines that the stat block shows.
pub fn rules_prose(entry: &Entry, source: &str) -> String {
    presentation::without_shown(source, &shown_facts(entry))
}

/// The stat block in the words and the order of a printed one.
fn shown_facts(entry: &Entry) -> Vec<String> {
    let vitals = vital_rows(entry);
    let vital = |label: &str| {
        let row = vitals.iter().find(|(key, _)| *key == label);
        row.map_or("", |(_, words)| words.as_str())
    };
    let initiative = stat(entry, "initiative").map(|bonus| {
        let score = bonus + 10;
        format!("Initiative {} ({score})", design::signed(bonus))
    });
    let word = |key| field(entry, key).unwrap_or_default();
    let swarm = size(entry).map(|size| format!("{size} {}s {}", word("type"), word("alignment")));
    let mut facts = vec![
        stat_identity(entry),
        swarm.unwrap_or_default(),
        format!(
            "AC {} {}",
            vital("ARMOR CLASS"),
            initiative.unwrap_or_default()
        ),
        format!("HP {}", vital("HIT POINTS")),
    ];
    for half in ABILITIES.chunks(3) {
        let row = half.iter().map(|ability| {
            let score = stat(entry, ability)?;
            let bonus = (score - 10).div_euclid(2);
            let save = stat(entry, &format!("save_{ability}")).unwrap_or(bonus);
            let [bonus, save] = [bonus, save].map(design::signed);
            Some(format!("{} {score} {bonus} {save}", &ability[..3]))
        });
        let row: Option<Vec<_>> = row.collect();
        facts.extend(row.map(|row| row.join(" ")));
    }
    if facts.len() == 6 {
        facts.push("MOD SAVE ".repeat(3));
    }
    facts.extend(DETAILS.iter().filter_map(|(key, label)| {
        let label = if *key == "cr_text" { "CR" } else { label };
        Some(format!("{label} {}", detail(entry, key)?))
    }));
    facts
}

pub fn authored_prose(body: &str) -> String {
    let mut depth = 0usize;
    let mut data = false;
    let mut output = String::new();
    for (event, range) in
        splat_content::markdown_events::offset_events(body, Options::ENABLE_TABLES)
    {
        match event {
            Event::Html(text) if splat::content::has_data_marker(&text) => data = true,
            Event::Start(tag) => {
                if depth == 0 && !matches!(tag, Tag::Heading { .. } | Tag::HtmlBlock) {
                    if data && matches!(tag, Tag::Table(_) | Tag::CodeBlock(_)) {
                        data = false;
                    } else if !matches!(tag, Tag::Paragraph)
                        || !block_anchor(body[range.clone()].trim())
                    {
                        let line = body[..range.start].rfind('\n').map_or(0, |at| at + 1);
                        output.push_str(&body[line..range.end]);
                        output.push_str("\n\n");
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    output
}

fn block_anchor(text: &str) -> bool {
    text.strip_prefix("^splat-").is_some_and(|id| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

pub(super) fn feature<'a>(entry: &'a Entry, key: &str) -> Option<&'a serde_yaml_ng::Value> {
    entry.fields.get("splat_rule")?["parameters"]["features"].get(key)
}

pub fn spell_references(entry: &Entry) -> Vec<Reference> {
    let Some(casting) = feature(entry, "spellcasting") else {
        return Vec::new();
    };
    let profile = &casting["profile"]["spells"];
    spell_rows([&casting["spells"], &casting["options"], profile])
}

pub(super) fn sequence_references(entry: &Entry, title: &str) -> Vec<Reference> {
    let name = title.split(" (").next().unwrap_or(title);
    let action = feature(entry, &name.to_lowercase().replace(' ', "_"));
    match action.filter(|action| action["op"].as_str() == Some("spell_sequence")) {
        Some(action) => spell_rows([&action["base"], &action["replacement"]["choices"]]),
        None => Vec::new(),
    }
}

fn spell_rows<const N: usize>(rows: [&serde_yaml_ng::Value; N]) -> Vec<Reference> {
    let rows = rows.into_iter().filter_map(|rows| rows.as_sequence());
    let spells = rows.flatten().map(|row| &row["spell"]);
    spells
        .filter_map(|spell| match spell["id"].as_str() {
            Some(id) => id.parse().ok().map(Reference::Id),
            None => Some(Reference::Key(spell["key"].as_str()?.into())),
        })
        .collect()
}

pub const ABILITY_CELLS: [f32; 3] = [30.0, 24.0, 26.0];
pub const SAVE_CELL: f32 = 36.0;

pub fn skills_markdown(text: &str) -> Option<String> {
    let mut markdown = String::new();
    let mut at = 0;
    let skills = dice_text::skills(text);
    if skills.is_empty() {
        return None;
    }
    for (range, name, bonus) in skills {
        let between = &text[at..range.start];
        let skill = between.trim_start_matches(|c: char| c == ',' || c == ';' || c.is_whitespace());
        markdown.push_str(&between[..between.len() - skill.len()]);
        markdown.push_str(&skill.replace(char::is_whitespace, "\u{a0}"));
        markdown.push_str(&RollLink::d20(D20::Skill, bonus, name).markdown(&text[range.clone()]));
        at = range.end;
    }
    markdown.push_str(&text[at..]);
    Some(markdown)
}

/// The core numbers that the stat block does not have.
pub fn empty_vitals(entry: &Entry) -> impl Iterator<Item = &'static str> + use<> {
    let rows = vital_rows(entry);
    let core = has_stats(entry).then_some(["ARMOR CLASS", "HIT POINTS"]);
    let core = core.into_iter().flatten();
    core.filter(move |label| rows.iter().all(|(key, _)| key != label))
}

pub fn vital_rows(entry: &Entry) -> Vec<(&'static str, String)> {
    let unread = |key| splat::content::stat_blocks::invalid_vital(entry, key);
    // The printed words count only while they start with the number of the stat block.
    let printed = |text: &str, key: &'static str| {
        let number = |text: &str| text.split_whitespace().next()?.parse::<i64>().ok();
        let text = field(entry, text).filter(|text| number(text) == stat(entry, key));
        text.map(str::to_owned)
            .or_else(|| Some(stat(entry, key)?.to_string()))
            .or_else(|| unread(key))
    };
    let initiative = stat(entry, "initiative").map(design::signed);
    let rows = [
        ("ARMOR CLASS", printed("armor_class_text", "armor_class")),
        ("HIT POINTS", printed("hit_points_text", "max_hp")),
        ("INITIATIVE", initiative.or_else(|| unread("initiative"))),
    ];
    rows.into_iter()
        .filter_map(|(label, text)| Some((label, text?)))
        .collect()
}

/// Dice in brackets stay on one line.
pub fn unbroken_dice(text: &str) -> String {
    let mut inside = false;
    let kept = text.chars().map(|c| {
        inside = c == '(' || inside && c != ')';
        if inside && c == ' ' { '\u{a0}' } else { c }
    });
    kept.collect()
}

pub fn detail(entry: &Entry, key: &str) -> Option<String> {
    if key == "cr_text" {
        return presentation::challenge_text(entry).map(str::to_owned);
    }
    if let Some(text) = field(entry, key) {
        return Some(text.to_owned());
    }
    if key != "movement_text" {
        return None;
    }
    let stats = entry.fields.get("splat_stats")?.as_mapping()?.iter();
    let speeds = stats.filter_map(|(key, data)| {
        let kind = key.as_str()?.strip_suffix("speed")?.replace('_', " ");
        let unit = data["unit"].as_str().unwrap_or("");
        Some(format!("{kind}{} {unit}", data["value"].as_i64()?))
    });
    let speeds: Vec<_> = speeds.collect();
    (!speeds.is_empty()).then(|| speeds.join(", "))
}

pub fn stat_identity(entry: &Entry) -> String {
    let title = |word: &str| {
        let mut letters = word.chars();
        let first = letters
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .collect::<String>();
        first + letters.as_str()
    };
    let kind = field(entry, "type_options_text").or_else(|| field(entry, "type"));
    let kind = kind.map(|kind| match field(entry, "tags_text") {
        Some(tags) => format!("{} {tags}", title(kind)),
        None => title(kind),
    });
    let alignment = field(entry, "alignment");
    let alignment = alignment.map(|words| {
        let words: Vec<_> = words.split_whitespace().map(title).collect();
        words.join(" ")
    });
    let parts = [size(entry).map(str::to_owned), kind, alignment];
    let identity: Vec<_> = parts.into_iter().flatten().collect();
    reader_style::human_label(&identity.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creature_identity_uses_book_case_and_keeps_tags() {
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let mut entry = Entry::parse("Aboleth.md", source).unwrap();
        assert_eq!(stat_identity(&entry), "Large · Aberration · Lawful Evil");
        entry.fields.get_mut("splat_creature").unwrap()["type"] = "dragon".into();
        entry.fields.get_mut("splat_creature").unwrap()["tags_text"] = "(Chromatic)".into();
        assert_eq!(
            stat_identity(&entry),
            "Large · Dragon (Chromatic) · Lawful Evil"
        );
        let template = crate::library::note_text("New", "creature", None);
        assert!(template.contains("| Alignment | Neutral |"));
    }

    #[test]
    fn source_cr_and_speed_are_shown_once_without_markdown_breaks() {
        let text = crate::library::note_text("Cinder Wolf", "creature", None);
        let mut entry = Entry::parse("Cinder Wolf.md", &text).unwrap();
        entry.body = "## Source text\n\nMedium humanoid, Unaligned\\\nAC 10  Initiative +0 (10)\\\nHP 1\\\nSpeed 30 ft.\\\nCR 1 (XP 200; PB +2)\\  \n\n### Actions\n\nBite. Roll damage.\n".into();
        let original = entry.clone();
        let sections = presentation::reading_sections(&original.body, &original.name);
        let source = sections
            .iter()
            .find(|s| s.title == "Source text")
            .unwrap()
            .body;
        assert_eq!(
            detail(&entry, "cr_text").as_deref(),
            Some("1 (XP 200; PB +2)")
        );
        assert_eq!(detail(&entry, "movement_text").as_deref(), Some("30 ft."));
        let prose = rules_prose(&entry, source);
        assert!(!prose.contains("CR 1"));
        assert!(!prose.contains("Speed 30"));
        assert!(prose.contains("Bite."));
        entry.fields.get_mut("splat_creature").unwrap()["cr_text"] = "2 (XP 450)".into();
        assert_eq!(detail(&entry, "cr_text").as_deref(), Some("2 (XP 450)"));
        let prose = rules_prose(&entry, source);
        assert!(
            prose.contains("CR 1") && !prose.contains("Speed"),
            "{prose}"
        );
    }

    #[test]
    fn a_hand_written_creature_reads_as_a_stat_block_with_only_what_it_has() {
        let text = splat::content::formats::fixture(
            "Notes/Varra.md",
            "splat_id: 8f4a2f8e-41f0-4c4a-9d4c-0a7a1a1b2c3d\nsplat_kind: creature\nsplat_name: Varra\nsplat_creature: {size: medium}\nsplat_stats:\n  max_hp: {value: 52}\n  armor_class: {value: 16}\n",
            "\n# Varra\n\n## Actions\n\nLongsword. Melee Attack Roll: +5.\n",
        )
        .unwrap();
        let entry = Entry::parse("Notes/Varra.md", &text).unwrap();
        assert!(has_stats(&entry));
        assert_eq!(
            vital_rows(&entry),
            vec![
                ("ARMOR CLASS", "16".to_string()),
                ("HIT POINTS", "52".to_string())
            ]
        );
        assert_eq!(empty_vitals(&entry).count(), 0);
    }

    #[test]
    fn custom_prose_around_structured_data_is_preserved() {
        let body = "Before.\n\n<!-- splat:values path=splat_creature -->\n\n| Field | Value |\n| --- | --- |\n| size | medium |\n\n### Notes\n\nAfter.\n\n  - Keep this list.\n  - And this.\n";
        let result = authored_prose(body);
        assert!(result.contains("Before."));
        assert!(result.contains("After."));
        assert!(
            result.contains("  - Keep this list.\n  - And this."),
            "an indented list keeps its column: {result:?}"
        );
        assert!(!result.contains("medium"));
    }

    #[test]
    fn internal_anchors_are_hidden_without_removing_authored_text() {
        let body = "###### Detect magic\n\n^splat-68a383d1-detect_magic\n\n<!-- splat:yaml path=splat_rule/cast_level -->\n\n```yaml\nspell_minimum\n```\n\nUse this spell before entering.\n\n^splat-example is explained here.\n\n`^splat-example`\n";
        let result = authored_prose(body);
        assert!(!result.contains("^splat-68a383d1-detect_magic"));
        assert!(!result.contains("spell_minimum"));
        assert!(result.contains("Use this spell before entering."));
        assert!(result.contains("^splat-example is explained here."));
        assert!(result.contains("`^splat-example`"));
    }

    #[test]
    fn incomplete_stats_keep_unrepresented_source_details() {
        let path = "definitions/creatures/vampire_familiar.md";
        let text = splat::content::definitions::source_file(path).unwrap();
        let mut entry = Entry::parse(path, text).unwrap();
        let source = presentation::reading_sections(&entry.body, &entry.name)
            .into_iter()
            .find(|s| s.title == "Source text")
            .unwrap()
            .body
            .to_owned();
        for (field, key, line) in [
            ("splat_stats", "initiative", "AC 15  Initiative +5 (15)"),
            (
                "splat_stats",
                "wisdom",
                "Int 10 +0 +0 Wis 10 +0 +2 Cha 14 +2 +2",
            ),
            ("splat_creature", "hit_points_text", "HP 65 (10d8 + 20)"),
        ] {
            let mut entry = entry.clone();
            assert_eq!(rules_prose(&entry, line), "");
            let fields = entry.fields.get_mut(field).unwrap();
            fields.as_mapping_mut().unwrap().remove(key);
            assert_eq!(rules_prose(&entry, line), line, "without {key}");
        }
        entry
            .fields
            .get_mut("splat_creature")
            .unwrap()
            .as_mapping_mut()
            .unwrap()
            .remove("immunities_text");
        let prose = rules_prose(&entry, &source);
        assert!(prose.contains("Immunities Charmed (except from its vampire master)"));
        assert!(prose.contains("Vampiric Connection."));
        assert_eq!(prose.matches("HP 65").count(), 1);
        entry.body = "## Description\nA custom creature with structured actions.".into();
        assert!(
            !supports(
                &entry,
                &presentation::reading_sections(&entry.body, &entry.name)
            ),
            "Keep the existing complete view when no source rules prose exists"
        );
    }
}
