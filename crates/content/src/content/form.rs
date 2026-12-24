//! A creature, a spell and an item as a form: the name, the printed tables and the words below
//! them. A change replaces one cell of the text and keeps each other word.
use super::creature_filter::{RARITIES, SIZES, TYPES};
use super::layout::{Cell, Document, Table, replacement};
use super::stat_blocks::{self, ABILITIES, ABILITY_HEADERS};
use pulldown_cmark::HeadingLevel;
use std::ops::Range;

/// One value of the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub label: &'static str,
    pub value: String,
    /// The words that Splat knows for it. The DM can write others.
    pub choices: &'static [&'static str],
    /// The line of the text, if the table has a row for it.
    pub line: Option<usize>,
}

pub const NAME: &str = "Name";
/// The first field of the six abilities.
pub const ABILITY: &str = ABILITIES[0].0;

const SCHOOLS: [&str; 8] = [
    "Abjuration",
    "Conjuration",
    "Divination",
    "Enchantment",
    "Evocation",
    "Illusion",
    "Necromancy",
    "Transmutation",
];
const LEVELS: [&str; 10] = ["Cantrip", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const ITEM_TYPES: [&str; 9] = [
    "Armor",
    "Potion",
    "Ring",
    "Rod",
    "Scroll",
    "Staff",
    "Wand",
    "Weapon",
    "Wondrous Item",
];

fn choices(kind: &str, label: &str) -> &'static [&'static str] {
    match (kind, label) {
        ("creature", "Size") => &SIZES,
        ("creature", "Type") => &TYPES,
        ("spell", "Level") => &LEVELS,
        ("spell", "School") => &SCHOOLS,
        ("item", "Type") => &ITEM_TYPES,
        ("item", "Rarity") => &RARITIES,
        ("item", "Attunement") => &["No", "Yes"],
        _ => &[],
    }
}

/// The value of a property between the first two rules, and where it stands.
fn property<'a>(text: &'a str, key: &str) -> Option<(Range<usize>, &'a str)> {
    let mut at = 0;
    let mut open = false;
    for line in text.split_inclusive('\n') {
        let words = line.trim_end_matches(['\r', '\n']);
        if words.trim_start_matches('\u{feff}') == "---" {
            if open {
                return None;
            }
            open = true;
        } else if !open {
            return None;
        } else if let Some(value) = words
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix(':'))
        {
            return Some((at + key.len() + 1..at + words.len(), value.trim()));
        }
        at += line.len();
    }
    None
}

fn scalar(value: &str) -> Option<String> {
    serde_yaml_ng::from_str(value).ok()
}

/// The title of the note: its first heading, when it is a title.
fn title(text: &str) -> Option<(Range<usize>, &str)> {
    let start = property(text, "splat_kind")?.0.end;
    let mut at = start;
    for line in text[start..].split_inclusive('\n') {
        let words = line.trim_end_matches(['\r', '\n']);
        if words.starts_with('#') && !words.starts_with("# ") {
            return None;
        }
        if let Some(name) = words.strip_prefix("# ") {
            return Some((at + 2..at + words.len(), name.trim()));
        }
        at += line.len();
    }
    None
}

/// The tables of the note: the printed values, and the abilities of a creature.
struct Tables {
    kind: String,
    values: Table,
    abilities: Option<Table>,
    /// The end of the last one.
    end: usize,
}

impl Tables {
    fn read(text: &str) -> Option<Self> {
        let kind = property(text, "splat_kind")?.1.to_owned();
        let character = property(text, "splat_character").is_some();
        if !stat_blocks::owns(&kind, character) {
            return None;
        }
        let block = Document::new(text)
            .section_at_level(stat_blocks::section(&kind), Some(HeadingLevel::H2))?;
        let values = block.table(stat_blocks::headers(&kind))?;
        let abilities = block.table(ABILITY_HEADERS).filter(|_| kind == "creature");
        let end = abilities.as_ref().map_or(0, |table| table.end(text));
        let end = end.max(values.end(text));
        Some(Self {
            kind,
            values,
            abilities,
            end,
        })
    }

    fn row(&self, label: &str) -> Option<&[Cell]> {
        let ability = ABILITIES.iter().find(|(short, ..)| *short == label);
        match (ability, &self.abilities) {
            (Some((short, long, _)), Some(table)) => table.row_any(&[short, long]),
            (Some(_), None) => None,
            (None, _) => stat_blocks::printed_row(&self.values, label),
        }
    }
}

/// The fields of the form, or none when the note has no table that Splat reads.
pub fn fields(text: &str) -> Vec<Field> {
    let (Some(tables), Some((_, name))) = (Tables::read(text), property(text, "splat_name")) else {
        return Vec::new();
    };
    let name = Field {
        label: NAME,
        value: scalar(name).unwrap_or_default(),
        choices: &[],
        line: None,
    };
    let kind = tables.kind.as_str();
    let abilities = ABILITIES.iter().map(|(short, ..)| *short);
    let abilities = abilities.filter(|_| tables.abilities.is_some());
    let labels = stat_blocks::row_names(kind);
    let (first, details) = labels.split_at(if kind == "creature" { 8 } else { labels.len() });
    let labels = first
        .iter()
        .copied()
        .chain(abilities)
        .chain(details.iter().copied());
    let field = |label| {
        let row = tables.row(label);
        Field {
            label,
            value: row
                .and_then(|row| row.get(1))
                .map_or_else(String::new, |cell| cell.value.clone()),
            choices: choices(kind, label),
            line: row.and_then(|row| row.first()).map(|cell| cell.line),
        }
    };
    [name].into_iter().chain(labels.map(field)).collect()
}

pub fn is_ability(label: &str) -> bool {
    ABILITIES.iter().any(|(short, ..)| *short == label)
}

/// The place of a cell with the spaces around its words.
fn cell_place(text: &str, cell: &Cell) -> Range<usize> {
    let blank = |c: char| c == ' ' || c == '\t';
    let start = text[..cell.range.start].trim_end_matches(blank).len();
    let end = &text[cell.range.end..];
    start..cell.range.end + end.len() - end.trim_start_matches(blank).len()
}

fn signed(number: i64) -> String {
    format!("{number:+}")
}

/// The modifier and the save after a new score. A save keeps what it had above the modifier.
fn follow_score(row: &[Cell], score: i64) -> Option<[String; 2]> {
    let modifier = |score: i64| (score - 10).div_euclid(2);
    let number = |cell: &Cell| cell.value.replace('−', "-").parse::<i64>().ok();
    let new = modifier(score);
    let old = number(&row[1]).map(modifier);
    let save = number(&row[3]).zip(old).map_or(0, |(save, old)| save - old);
    (1..=30)
        .contains(&score)
        .then(|| [signed(new), signed(new + save)])
}

/// The text with another value in one field. None when a table cannot hold the words.
pub fn with(text: &str, label: &str, value: &str) -> Option<String> {
    let value = value.trim();
    if label == NAME {
        return with_name(text, value);
    }
    let tables = Tables::read(text)?;
    let words = replacement(value).ok()?;
    let mut text = text.to_owned();
    let Some(row) = tables.row(label) else {
        if is_ability(label) || value.is_empty() {
            return Some(text);
        }
        let at = tables.values.end(&text);
        let line = format!("| {label} | {words} |\n");
        let ended = text[..at].ends_with('\n');
        text.insert_str(at, &if ended { line } else { format!("\n{line}") });
        return Some(text);
    };
    let mut patches = vec![(cell_place(&text, row.get(1)?), words)];
    if is_ability(label)
        && row.len() == ABILITY_HEADERS.len()
        && let Some(after) = value
            .parse()
            .ok()
            .and_then(|score| follow_score(row, score))
    {
        let cells = row[2..].iter().map(|cell| cell_place(&text, cell));
        patches.extend(cells.zip(after));
    }
    for (place, words) in patches.into_iter().rev() {
        text.replace_range(place, &format!(" {words} "));
    }
    Some(text)
}

fn with_name(text: &str, name: &str) -> Option<String> {
    if name.contains(['\n', '\r']) {
        return None;
    }
    let (place, old) = property(text, "splat_name")?;
    let old = scalar(old).unwrap_or_default();
    let yaml = serde_yaml_ng::to_string(name).ok()?;
    let mut new = text.to_owned();
    if let Some((heading, _)) = title(text).filter(|(_, title)| *title == old || title.is_empty()) {
        new.replace_range(heading, name);
    }
    new.replace_range(place, &format!(" {}", yaml.trim_end()));
    Some(new)
}

const PRINTED: &str = "> [!quote]- Printed stat block";

/// The words below the tables: what the DM writes about the entry. The printed stat block that no
/// one reads and the rules for the program are not in them.
pub fn prose(text: &str) -> Option<Range<usize>> {
    let tables = Tables::read(text)?;
    let mut start = tables.end;
    let mut at = start;
    let mut quote = false;
    let mut heading = None;
    let mut end = text.len();
    for line in text[start..].split_inclusive('\n') {
        let words = line.trim();
        quote = words.starts_with(PRINTED) || quote && words.starts_with('>');
        if quote || words.starts_with("%% splat ") && heading.is_none() {
            start = at + line.len();
        }
        if line.starts_with('#') {
            heading = Some(at);
        } else if words.starts_with("<!-- splat:") {
            end = heading.unwrap_or(at);
            break;
        } else if !words.is_empty() && heading.is_some_and(|heading| heading < at) {
            // Only the marks right after a heading are for its section.
            heading = None;
        }
        at += line.len();
    }
    let start = start.min(end);
    let blank = text[start..end].len() - text[start..end].trim_start_matches(['\r', '\n']).len();
    Some(start + blank..end)
}

/// The text with other words in the place of the prose, and the place of these words.
pub fn with_prose(text: &str, place: Range<usize>, words: &str) -> (String, Range<usize>) {
    // A line right under a table is a row of it, and one right over a heading hides it.
    let blank_line = |text: &mut String| {
        while !text.is_empty() && !text.ends_with("\n\n") {
            text.push('\n');
        }
    };
    let mut new = text[..place.start].to_owned();
    if !words.is_empty() {
        blank_line(&mut new);
    }
    let start = new.len();
    new.push_str(words);
    let end = new.len();
    let rest = &text[place.end..];
    if !rest.is_empty() {
        blank_line(&mut new);
    }
    new.push_str(rest);
    (new, start..end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Entry;

    fn builtin(path: &str) -> String {
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../builtin/dnd2024-definitions/"
        );
        std::fs::read_to_string(format!("{root}{path}")).unwrap()
    }

    fn value(text: &str, label: &str) -> String {
        let fields = fields(text);
        let field = fields.iter().find(|field| field.label == label);
        field.expect(label).value.clone()
    }

    #[test]
    fn a_field_changes_one_cell_and_the_reader_reads_it() {
        let text = builtin("creatures/goblin_boss.md");
        let old = Entry::parse("Boss.md", &text).unwrap();
        for (label, words) in [
            ("Armor Class", "18"),
            ("Hit Points", "33 (6d6 + 12)"),
            ("Type", "Fey (Goblinoid)"),
            ("Speed", "40 ft., climb 20 ft."),
            ("Senses", "Darkvision 60 ft. | Tremorsense 10 ft."),
        ] {
            let new = with(&text, label, words).unwrap();
            assert_eq!(value(&new, label), words);
            let lines = text.lines().zip(new.lines());
            let changed = lines.filter(|(old, new)| old != new).count();
            assert_eq!(
                changed,
                usize::from(value(&text, label) != words),
                "{label}"
            );
            assert_eq!(new.lines().count(), text.lines().count());
        }
        let new = with(&text, "Armor Class", "18").unwrap();
        let read = |entry: &Entry| stat_blocks::numeric(&entry.fields, "armor_class");
        assert_eq!(read(&old), Some(17));
        assert_eq!(read(&Entry::parse("Boss.md", &new).unwrap()), Some(18));
        // A row that is not there comes at the end of its table.
        assert_eq!(value(&text, "Immunities"), "");
        let new = with(&text, "Immunities", "Fire").unwrap();
        assert!(
            new.contains("Feywild) |\n| Immunities | Fire |\n\n| Ability"),
            "{new}"
        );
        assert_eq!(with(&text, "Immunities", " ").unwrap(), text);
        assert_eq!(with(&text, "Senses", "a\nb"), None);
    }

    #[test]
    fn a_score_takes_its_modifier_and_its_save_along() {
        let text = builtin("creatures/goblin_boss.md");
        let new = with(&text, "Dex", "18").unwrap();
        assert!(new.contains("| Dex | 18 | +4 | +4 |"), "{new}");
        let trained = text.replace("| Dex | 15 | +2 | +2 |", "| Dex | 15 | +2 | +5 |");
        let new = with(&trained, "Dex", "9").unwrap();
        assert!(new.contains("| Dex | 9 | -1 | +2 |"), "{new}");
        // While the DM types, a number that is no score changes only itself.
        for typed in ["", "x", "0"] {
            let new = with(&text, "Dex", typed).unwrap();
            let row = format!("| Dex | {typed} | +2 | +2 |");
            assert!(new.contains(&row), "{typed}");
        }
    }

    #[test]
    fn a_name_changes_the_property_and_the_title() {
        let text = builtin("spells/fireball.md");
        for name in ["Ash: the ball", "Fireball", "’Tis", ""] {
            let new = with(&text, NAME, name).unwrap();
            assert_eq!(value(&new, NAME), name);
            assert!(new.contains(&format!("\n# {name}\n")), "{new}");
            assert_eq!(with(&new, NAME, "Fireball").unwrap(), text);
        }
        let other = text.replace("# Fireball", "# The great ball");
        let new = with(&other, NAME, "Ball").unwrap();
        assert!(new.contains("# The great ball"), "a title of its own stays");
        assert_eq!(value(&text, "School"), "Evocation");
        assert_eq!(
            value(&with(&text, "School", "Illusion").unwrap(), "School"),
            "Illusion"
        );
    }

    #[test]
    fn the_words_leave_out_what_only_the_program_reads() {
        let words = |path: &str| {
            let text = builtin(path);
            text[prose(&text).unwrap()].to_owned()
        };
        let boss = words("creatures/goblin_boss.md");
        assert!(boss.starts_with("### Actions\n\nMultiattack."), "{boss}");
        assert!(boss.trim_end().ends_with("page 290]]."), "{boss}");
        let ball = words("spells/fireball.md");
        assert!(
            ball.starts_with("## Description\n\nA bright streak"),
            "{ball}"
        );
        assert!(!ball.contains("splat:"));
        assert_eq!(prose("# A note\n"), None);
        assert_eq!(fields("---\nsplat_kind: rule\nsplat_name: A\n---\n"), []);
    }

    /// Each value of each built-in entry comes back byte for byte.
    #[test]
    fn a_form_that_says_the_same_changes_nothing() {
        for folder in ["creatures", "spells", "items"] {
            let root = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../builtin/dnd2024-definitions/"
            );
            for file in std::fs::read_dir(format!("{root}{folder}")).unwrap() {
                let path = file.unwrap().path();
                let text = std::fs::read_to_string(&path).unwrap();
                let fields = fields(&text);
                assert!(!fields.is_empty(), "{path:?}");
                for field in fields {
                    // The score rows follow the score, and a printed row can differ from it.
                    if !is_ability(field.label) {
                        let new = with(&text, field.label, &field.value);
                        assert_eq!(new.as_deref(), Some(&*text), "{path:?} {}", field.label);
                    }
                }
                assert!(prose(&text).is_some());
            }
        }
    }
}
