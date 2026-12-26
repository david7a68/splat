//! A creature, a spell and an item as a form: the name, the printed tables and the words below
//! them. A change replaces one cell of the text and keeps each other word.
use super::challenge;
use super::creature_filter::{RARITIES, SIZES, TYPES};
use super::layout::{Cell, Document, Table, replacement};
use super::stat_blocks::{self, ABILITIES, ABILITY_HEADERS, signed};
use pulldown_cmark::HeadingLevel;
use serde_yaml_ng::{Mapping, Value};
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
    /// Splat cannot tell where the value ends, so only the Markdown can change it.
    pub fixed: bool,
    /// Its row has a cell for each column. Only the Markdown can repair another one.
    pub whole: bool,
    /// A modifier or save the score cannot determine. Keep its exact text.
    pub kept: [Option<String>; 2],
}

pub const NAME: &str = "Name";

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
        ("spell", "Ritual" | "Concentration") => &["No", "Yes"],
        ("item", "Type") => &ITEM_TYPES,
        ("item", "Rarity") => &RARITIES,
        ("item", "Attunement") => &["No", "Yes"],
        _ => &[],
    }
}

/// The words of a property, on its line.
fn property<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut lines = crate::properties_yaml(text)?.lines();
    let words = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':'));
    words.map(str::trim)
}

const NAME_KEY: &str = "splat_name";

/// The name in the properties.
fn name_in(text: &str) -> Option<String> {
    let mut all: Mapping = serde_yaml_ng::from_str(crate::properties_yaml(text)?).ok()?;
    match all.remove(NAME_KEY)? {
        Value::String(name) => Some(name),
        Value::Null => Some(String::new()),
        _ => None,
    }
}

/// The title of the note: its first heading, when it is a title.
fn title(text: &str) -> Option<(Range<usize>, &str)> {
    let (front, body) = crate::split_note(text)?;
    let mut at = front.len();
    for line in body.split_inclusive('\n') {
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
        let kind = property(text, "splat_kind")?.to_owned();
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

    /// Where the row of an ability goes: after the ability before it, or else first.
    fn ability_place(&self, text: &str, label: &str) -> Option<usize> {
        let table = self.abilities.as_ref()?;
        let before = ABILITIES.iter().map(|(short, ..)| *short);
        let before = before.take_while(|short| *short != label);
        let last = before.filter_map(|short| self.row(short)).last();
        let first = || table.rows.first().and_then(|row| row.first());
        Some(match last.and_then(|row| row.first()) {
            Some(cell) => cell.line_range(text).end,
            None => first().map_or_else(|| table.end(text), |cell| cell.line_range(text).start),
        })
    }
}

/// The fields of the form, or none when the note has no table that Splat reads.
pub fn fields(text: &str) -> Vec<Field> {
    let (Some(tables), Some(written)) = (Tables::read(text), property(text, NAME_KEY)) else {
        return Vec::new();
    };
    let name = name_in(text);
    let other = name.as_ref().map(|name| format!("{name}x"));
    let name = Field {
        label: NAME,
        value: name.unwrap_or_else(|| written.to_owned()),
        choices: &[],
        line: None,
        fixed: other.is_none_or(|other| with_name(text, &other).is_none()),
        whole: true,
        kept: [None, None],
    };
    let kind = tables.kind.as_str();
    let abilities = ABILITIES.iter().map(|(short, ..)| *short);
    let abilities = abilities.filter(|_| tables.abilities.is_some());
    let labels = stat_blocks::form_rows(kind);
    let (first, details) = labels.split_at(if kind == "creature" { 8 } else { labels.len() });
    let labels = first
        .iter()
        .copied()
        .chain(abilities)
        .chain(details.iter().copied());
    let field = |label| {
        let row = tables.row(label);
        let columns = if is_ability(label) {
            ABILITY_HEADERS.len()
        } else {
            2
        };
        Field {
            label,
            value: row
                .and_then(|row| row.get(1))
                .map_or_else(String::new, |cell| cell.value.clone()),
            choices: choices(kind, label),
            line: row.and_then(|row| row.first()).map(|cell| cell.line),
            fixed: row.is_some_and(|row| row.len() < 2),
            whole: row.is_none_or(|row| row.len() == columns),
            kept: row
                .filter(|_| is_ability(label))
                .map_or([None, None], |row| {
                    let bonuses = above(&tables, row);
                    [0, 1].map(|at| {
                        let cell = row.get(at + 2)?;
                        bonuses[at].is_none().then(|| cell.value.clone())
                    })
                }),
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

fn number(words: &str) -> Option<i64> {
    words.replace('−', "-").parse().ok()
}

fn modifier(score: i64) -> i64 {
    (score - 10).div_euclid(2)
}

/// The modifier and the save of a row, with what each has above the modifier of its score. None for
/// one that the score does not give: the DM wrote it.
fn above(tables: &Tables, row: &[Cell]) -> [Option<i64>; 2] {
    let old = row.get(1).and_then(|cell| number(&cell.value));
    let above = |column: usize| match row.get(column)?.value.as_str() {
        "" => Some(0),
        value => Some(number(value)? - modifier(old?)),
    };
    let rating = tables.row("Challenge").and_then(|row| row.get(1));
    let bonus = rating.and_then(|cell| challenge::proficiency(&cell.value));
    let trained = |above: i64| match bonus {
        Some(bonus) => above == bonus,
        None => (2..=9).contains(&above),
    };
    [
        above(2).filter(|above| *above == 0),
        above(3).filter(|above| *above == 0 || trained(*above)),
    ]
}

/// The text with another value in one field. None when a table cannot hold the words, or when Splat
/// cannot tell what else the change would take away.
pub fn with(text: &str, label: &str, value: &str) -> Option<String> {
    let value = value.trim();
    if label == NAME {
        return with_name(text, value);
    }
    let tables = Tables::read(text)?;
    let words = replacement(value).ok()?;
    let score = number(value).filter(|score| is_ability(label) && (1..=30).contains(score));
    let mut text = text.to_owned();
    let Some(row) = tables.row(label) else {
        if value.is_empty() {
            return Some(text);
        }
        let (at, line) = match is_ability(label) {
            false => {
                let line = format!("| {label} | {words} |\n");
                (tables.values.end(&text), line)
            }
            true => {
                let after = score.map_or_else(String::new, |score| signed(modifier(score)));
                let line = format!("| {label} | {words} | {after} | {after} |\n");
                (tables.ability_place(&text, label)?, line)
            }
        };
        let ended = text[..at].ends_with('\n');
        text.insert_str(at, &if ended { line } else { format!("\n{line}") });
        return Some(text);
    };
    let cell = row.get(1)?;
    if cell.value == value {
        return Some(text);
    }
    let mut patches = vec![(cell_place(&text, cell), words)];
    if let Some(score) = score {
        let cells = row.iter().skip(2).zip(above(&tables, row));
        patches.extend(cells.filter_map(|(cell, above)| {
            let value = signed(modifier(score) + above?);
            Some((cell_place(&text, cell), value))
        }));
    }
    for (place, words) in patches.into_iter().rev() {
        // An empty last cell is a cell only before a mark.
        let ends = words.is_empty() && !text[place.end..].starts_with('|');
        text.replace_range(place, &format!(" {words} {}", if ends { "|" } else { "" }));
    }
    Some(text)
}

fn with_name(text: &str, name: &str) -> Option<String> {
    if name.contains(['\n', '\r']) {
        return None;
    }
    let old = name_in(text)?;
    if name == old {
        return Some(text.to_owned());
    }
    let mut new = super::patch_fields(text, &[(NAME_KEY, Some(name.into()))]).ok()?;
    let own = |(_, title): &(_, &str)| *title == old || title.is_empty();
    if let Some((heading, _)) = title(&new).filter(own) {
        new.replace_range(heading, name);
    }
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
    let gap = |above: &str, below: &str| {
        let above = above.len() - above.trim_end_matches('\n').len();
        let below = below.len() - below.trim_start_matches('\n').len();
        "\n".repeat(2_usize.saturating_sub(above + below))
    };
    let mut new = text[..place.start].to_owned();
    if !words.is_empty() {
        new.push_str(&gap(&new, words));
    }
    let start = new.len();
    new.push_str(words);
    let end = new.len();
    let rest = &text[place.end..];
    if !rest.is_empty() {
        new.push_str(&gap(&new, rest));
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

    fn keeps(text: &str, label: &str) -> bool {
        fields(text)
            .iter()
            .find(|field| field.label == label)
            .expect("an ability in the form")
            .kept
            .iter()
            .any(Option::is_some)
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
        // An ability goes to its place in the order.
        let boss = |out: &[&str]| {
            let kept = text.split_inclusive('\n');
            let kept = kept.filter(|line| !out.iter().any(|out| line.starts_with(out)));
            kept.collect::<String>()
        };
        for out in [&["| Dex |"][..], &["| Str |"], &["| Str |", "| Dex |"]] {
            let less = boss(out);
            assert_eq!(
                with(&less, "Dex", "").as_deref() == Some(&*less),
                out.contains(&"| Dex |")
            );
            let [new, whole] = [&less, &text].map(|text| {
                let new = with(text, "Dex", "18").unwrap();
                with(&new, "Str", "10").unwrap()
            });
            assert_eq!(new, whole, "{out:?}");
        }
        let all = [
            "| Str |", "| Dex |", "| Con |", "| Int |", "| Wis |", "| Cha |",
        ];
        let new = with(&boss(&all), "Dex", "18").unwrap();
        assert!(new.contains("| --- | --- | --- | --- |\n| Dex | 18 | +4 | +4 |\n\n"));
        assert_eq!(value(&new, "Dex"), "18");
        assert_eq!(with(&text, "Senses", "a\nb"), None);
        // A row without its last mark can lose its value and get one again.
        for (label, row, open) in [
            ("Armor Class", "| Armor Class | 17 |", "| Armor Class | 17"),
            ("Dex", "| Dex | 15 | +2 | +2 |", "| Dex | 15"),
        ] {
            let open = text.replace(row, open);
            assert_ne!(open, text);
            let empty = with(&open, label, "").unwrap();
            let after = fields(&empty);
            let field = after.iter().find(|field| field.label == label).unwrap();
            assert!(!field.fixed, "{empty}");
            assert_eq!(value(&with(&empty, label, "18").unwrap(), label), "18");
        }
    }

    #[test]
    fn a_spell_says_if_it_needs_concentration() {
        let read = |text: &str| {
            let entry = Entry::parse("Ball.md", text).unwrap();
            let spell = &entry.fields["splat_spell"];
            ["ritual", "concentration"].map(|key| spell[key].as_bool())
        };
        let text = builtin("spells/fireball.md");
        assert_eq!(value(&text, "Ritual"), "No");
        // The row of the note wins over the words of the duration, so the form shows both.
        let long = with(&text, "Duration", "Concentration, up to 1 minute").unwrap();
        assert_eq!(value(&long, "Concentration"), "No");
        assert_eq!(read(&long), [Some(false); 2]);
        let conflict = |text: &str| {
            Entry::parse("Ball.md", text)
                .unwrap()
                .flags
                .iter()
                .any(|flag| flag.message.contains("Duration says Concentration"))
        };
        assert!(conflict(&long));
        let manual = "Concentration ends when the bell rings";
        let other = with(&long, "Duration", manual).unwrap();
        assert!(!conflict(&other));
        assert_eq!(value(&other, "Duration"), manual);
        let long = with(&long, "Concentration", "Yes").unwrap();
        assert!(!conflict(&long));
        assert_eq!(read(&long), [Some(false), Some(true)]);
        let ritual = with(&long, "Ritual", "Yes").unwrap();
        assert_eq!(read(&ritual), [Some(true); 2]);

        let protection = builtin("spells/protection_from_evil_and_good.md");
        assert_eq!(read(&protection), [Some(false), Some(true)]);
        assert!(!conflict(&protection));
        let changed = with(&protection, "Concentration", "No").unwrap();
        assert_eq!(
            value(&changed, "Duration"),
            "Concentration up to 10 minutes"
        );
        assert_eq!(read(&changed), [Some(false); 2]);
        assert!(conflict(&changed));
        assert!(!conflict(
            &with(&changed, "Duration", "up to 10 minutes").unwrap()
        ));
    }

    #[test]
    fn a_score_takes_its_modifier_and_its_save_along() {
        let text = builtin("creatures/goblin_boss.md");
        let new = with(&text, "Dex", "18").unwrap();
        assert!(new.contains("| Dex | 18 | +4 | +4 |"), "{new}");
        assert!(!keeps(&text, "Dex"));
        // Splat changes only what the old score gives, with or without the proficiency bonus of +2.
        for (old, typed, now, kept) in [
            ("15 | +2 | +4", "9", "9 | -1 | +1", false),
            ("15 | +2 | +5", "18", "18 | +4 | +5", true),
            (
                "15 | +2 | +5 (against traps)",
                "18",
                "18 | +4 | +5 (against traps)",
                true,
            ),
            ("15 | +3 | +2", "18", "18 | +3 | +4", true),
            ("15 (+2) | +2 | +4", "18", "18 | +2 | +4", true),
            ("15 |  |  ", "18", "18 | +4 | +4", false),
        ] {
            let row = |cells: &str| format!("| Dex | {cells} |");
            let text = text.replace("| Dex | 15 | +2 | +2 |", &row(old));
            let new = with(&text, "Dex", typed).unwrap();
            assert_eq!(new, text.replace(&row(old), &row(now)), "{old}");
            assert_eq!(keeps(&text, "Dex"), kept, "{old}");
        }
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
        // The change leaves each other word of the property, or the form cannot make it.
        let named =
            |value: &str| text.replace("splat_name: Fireball", &format!("splat_name:{value}"));
        for (old, now) in [
            (
                " Fireball # captain of the guard",
                " Ball # captain of the guard",
            ),
            (" \"Fireball\"  # a \"b\"", " Ball  # a \"b\""),
            (" 'Fireball' #c", " Ball #c"),
            (" # no name", " Ball # no name"),
            (" Fire\n  ball", " Ball"),
        ] {
            let new = with(&named(old), NAME, "Ball").unwrap();
            let whole = named(now).replace("# Fireball\n", "# Ball\n");
            let title = old.contains("Fireball");
            assert_eq!(new, if title { whole } else { named(now) }, "{old}");
        }
        let text_with = named(" \"Fire # x\n  ball\" # c");
        assert_eq!(with(&text_with, NAME, "Ball"), None);
        assert!(fields(&text_with)[0].fixed);
        assert_eq!(value(&text, "School"), "Evocation");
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

    #[test]
    fn each_key_in_the_words_changes_only_the_words() {
        let text = builtin("spells/fireball.md");
        let place = prose(&text).unwrap();
        let bare = text[..place.start].trim_end().to_owned() + "\n" + &text[place.end..];
        for text in [text, bare] {
            let mut at = prose(&text).unwrap();
            let above = text[..at.start].trim_end().to_owned();
            let below = text[at.end..].to_owned();
            let mut new = text;
            let mut first = None;
            for words in ["A", "A b", "A b\n", "A b\n\nc", "", "D", "De"] {
                (new, at) = with_prose(&new, at, words);
                let blank = new[above.len()..at.start].to_owned();
                let first = first.get_or_insert_with(|| blank.clone());
                assert_eq!(blank, *first, "{words:?}");
                assert!(blank.starts_with("\n\n"));
                assert_eq!(new, format!("{above}{blank}{words}\n\n{below}"));
                assert_eq!(&new[at.clone()], words);
            }
        }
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
                    assert!(!field.fixed, "{path:?} {}", field.label);
                    let new = with(&text, field.label, &field.value);
                    assert_eq!(new.as_deref(), Some(&*text), "{path:?} {}", field.label);
                }
                assert!(prose(&text).is_some());
            }
        }
    }
}
