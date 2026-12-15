//! A party member is a campaign creature note with a character sheet. It has one of two sources
//! ([`Source`]): a copy of a D&D Beyond sheet (linked), or a note the DM made on the Party page
//! (by hand). [`source`] is the one test of "is this note a party member, and where is it from".
//! Readers of the party (the party bar, encounter difficulty, Begin combat, the DM screen's party
//! tile) take the member's [`Facts`]; only what needs D&D Beyond (sync, Refresh) matches on the
//! source.
//!
//! **The by-hand form.** A note in the campaign's `Characters` folder, beside the linked copies'
//! `Characters/D&D Beyond` folder, with the same fields a linked copy has where they apply:
//! `splat_character` (`level`, and the class as one `classes` row), `splat_stats` (`armor_class`,
//! `max_hp`, `initiative`, `passive_perception`, `passive_insight`, `passive_investigation`,
//! each `{value: N}`), an empty `splat_creature`, and `splat_party` (`guest`). It has no `splat_external`. Its id follows the
//! rules of any note's id, so a second copy of it (a sync conflict) is two notes with one id.
use crate::content::{Entry, formats};
use crate::design::memo::Revised;
use serde_yaml_ng::{Mapping, Value};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The folder of the by-hand notes, in the campaign's folder.
pub const FOLDER: &str = "Characters";

/// Where a party member comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A copy of a sheet on D&D Beyond, in the campaign that this campaign is linked to.
    Linked { character_id: String },
    /// Made on the Party page. A guest plays today but is not a member of the campaign.
    ByHand { guest: bool },
}

/// Whether this campaign note is a party member of a campaign linked to `linked_campaign` (its
/// D&D Beyond campaign, if it has one), and where the member comes from.
pub fn source(entry: &Entry, linked_campaign: Option<&str>) -> Option<Source> {
    if entry.kind != "creature" {
        return None;
    }
    if let Some(external) = entry.fields.get("splat_external") {
        let text = |key: &str| external.get(key).and_then(Value::as_str);
        return (text("provider") == Some("dndbeyond") && text("campaign_id") == linked_campaign)
            .then(|| Source::Linked {
                character_id: text("character_id").unwrap_or_default().to_owned(),
            });
    }
    if !entry.fields.contains_key("splat_party") || !in_folder(Path::new(&entry.path)) {
        return None;
    }
    // Only a note whose values pass the form's own check: a value the form refuses is never
    // read from a note either.
    let values = Values::of(entry).ok()?;
    Some(Source::ByHand {
        guest: values.guest,
    })
}

/// A note at `path` (its path in the campaign) is directly in the by-hand folder: not in a
/// folder under it (the linked copies' `Characters/D&D Beyond`), nor in a `Characters` folder
/// elsewhere in the campaign (`Retired/Characters`).
fn in_folder(path: &Path) -> bool {
    path.parent() == Some(Path::new(FOLDER))
}

/// Whether a note that Splat cannot read, at `path` in the campaign, was meant as a party
/// member: a linked copy, wherever the DM keeps it, or a by-hand note directly in the
/// `Characters` folder (the party mark elsewhere is not a member). Its level is then not known,
/// and the reason can name its file.
pub fn looks_like_member(path: &Path, text: &str) -> bool {
    text.contains("splat_character")
        && (text.contains("dndbeyond") || (in_folder(path) && text.contains("splat_party")))
}

/// What every reader of the party takes from a member, whatever its source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub level: Option<u64>,
    /// The classes' names, `/` between them.
    pub class: String,
    pub armor_class: Option<i64>,
    pub max_hp: Option<i64>,
    pub initiative: Option<i64>,
    pub perception: Option<i64>,
    pub insight: Option<i64>,
    pub investigation: Option<i64>,
}

impl From<&Values> for Facts {
    fn from(values: &Values) -> Self {
        Self {
            name: values.name.clone(),
            level: Some(values.level),
            class: values.class.clone(),
            armor_class: Some(values.armor_class),
            max_hp: Some(values.max_hp),
            initiative: values.initiative,
            perception: values.perception,
            insight: values.insight,
            investigation: values.investigation,
        }
    }
}

/// A by-hand member's values, checked: only [`Form::check`] makes one, so the form and the
/// reader of a note ([`Values::of`]) keep to one rule, and each number is in its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Values {
    name: String,
    level: u64,
    /// The class's name; empty for none.
    class: String,
    armor_class: i64,
    max_hp: i64,
    initiative: Option<i64>,
    perception: Option<i64>,
    insight: Option<i64>,
    investigation: Option<i64>,
    guest: bool,
}

impl Values {
    /// The values of a member's note, by the form's own check, or the first that is wrong.
    pub fn of(entry: &Entry) -> Result<Self, String> {
        match entry.fields.get("splat_party") {
            Some(Value::Mapping(party)) => match party.get("guest") {
                None | Some(Value::Bool(_)) => {}
                Some(_) => return Err("Guest must be true or false.".into()),
            },
            _ => return Err("The party mark must hold guest: true or guest: false.".into()),
        }
        Form::of(entry).check()
    }
}

/// The facts of a member's note, when its values pass the check.
pub fn facts(entry: &Entry) -> Option<Facts> {
    Values::of(entry).ok().map(|values| Facts::from(&values))
}

/// A by-hand member as the DM types it on the Party page: each value as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Form {
    pub name: String,
    pub level: String,
    pub class: String,
    pub armor_class: String,
    pub max_hp: String,
    pub initiative: String,
    pub perception: String,
    pub insight: String,
    pub investigation: String,
    pub guest: bool,
}

/// One value of the form, for a change the DM types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Level,
    Class,
    ArmorClass,
    MaxHp,
    Initiative,
    Perception,
    Insight,
    Investigation,
}

/// The stats the form writes, each with its key in `splat_stats`.
const STATS: [(&str, Field); 6] = [
    ("armor_class", Field::ArmorClass),
    ("max_hp", Field::MaxHp),
    ("initiative", Field::Initiative),
    ("passive_perception", Field::Perception),
    ("passive_insight", Field::Insight),
    ("passive_investigation", Field::Investigation),
];

impl Form {
    /// The form of a member's note, as it is saved: each value as the note writes it, so the
    /// check names a wrong one (a level `three`, hit points `1e9`).
    pub fn of(entry: &Entry) -> Self {
        let raw = |value: Option<&Value>| match value {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(words)) => words.clone(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        let stat = |key: &str| {
            raw(splat_content::content::stat_blocks::stat_value(
                &entry.fields,
                key,
            ))
        };
        let sheet = entry.fields.get("splat_character");
        let initiative = stat("initiative");
        Self {
            name: entry.name.clone(),
            level: raw(sheet.and_then(|sheet| sheet.get("level"))),
            class: sheet
                .and_then(|sheet| sheet.get("classes")?.as_sequence())
                .map(|classes| {
                    classes
                        .iter()
                        .filter_map(|class| class.get("name")?.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default(),
            armor_class: stat("armor_class"),
            max_hp: stat("max_hp"),
            // The form shows a sign, as the party bar does.
            initiative: crate::design::parse_signed(&initiative)
                .map_or(initiative, |n| format!("{n:+}")),
            perception: stat("passive_perception"),
            insight: stat("passive_insight"),
            investigation: stat("passive_investigation"),
            guest: entry
                .fields
                .get("splat_party")
                .and_then(|party| party.get("guest"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }

    pub fn value(&self, field: Field) -> &str {
        match field {
            Field::Name => &self.name,
            Field::Level => &self.level,
            Field::Class => &self.class,
            Field::ArmorClass => &self.armor_class,
            Field::MaxHp => &self.max_hp,
            Field::Initiative => &self.initiative,
            Field::Perception => &self.perception,
            Field::Insight => &self.insight,
            Field::Investigation => &self.investigation,
        }
    }

    pub fn set(&mut self, field: Field, words: &str) {
        let value = match field {
            Field::Name => &mut self.name,
            Field::Level => &mut self.level,
            Field::Class => &mut self.class,
            Field::ArmorClass => &mut self.armor_class,
            Field::MaxHp => &mut self.max_hp,
            Field::Initiative => &mut self.initiative,
            Field::Perception => &mut self.perception,
            Field::Insight => &mut self.insight,
            Field::Investigation => &mut self.investigation,
        };
        words.clone_into(value);
    }

    /// The form's values, checked, or the first that is wrong, in the form's order. The one
    /// check of a member's values: the form's Save and the reader of a note both use it.
    pub fn check(&self) -> Result<Values, String> {
        self.check_fields().map_err(|(_, words)| words)
    }

    /// Keep the field with its reason so the form can show the DM where to correct it.
    pub fn check_fields(&self) -> Result<Values, (Field, String)> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err((Field::Name, "Enter a name.".into()));
        }
        let level = number(Field::Level, &self.level)
            .map_err(|reason| (Field::Level, reason))?
            .ok_or_else(|| {
                (
                    Field::Level,
                    "Level must be a whole number from 1 to 20.".into(),
                )
            })?;
        let mut stats = [None; 6];
        for (at, (_, field)) in STATS.into_iter().enumerate() {
            stats[at] = number(field, self.value(field)).map_err(|reason| (field, reason))?;
            // Armor class and hit points are what a fight needs; the rest may wait.
            if stats[at].is_none() && matches!(field, Field::ArmorClass | Field::MaxHp) {
                return Err((field, format!("Enter {}.", field_words(field))));
            }
        }
        let [
            armor_class,
            max_hp,
            initiative,
            perception,
            insight,
            investigation,
        ] = stats;
        Ok(Values {
            name: name.to_owned(),
            level: level.unsigned_abs(),
            class: self.class.trim().to_owned(),
            armor_class: armor_class.unwrap_or_default(),
            max_hp: max_hp.unwrap_or_default(),
            initiative,
            perception,
            insight,
            investigation,
            guest: self.guest,
        })
    }

    /// The fields this form writes, or why it cannot.
    fn fields(&self) -> Result<Vec<(&'static str, Value)>, String> {
        let values = self.check()?;
        let mut stats = Mapping::new();
        for (key, value) in [
            ("armor_class", Some(values.armor_class)),
            ("max_hp", Some(values.max_hp)),
            ("initiative", values.initiative),
            ("passive_perception", values.perception),
            ("passive_insight", values.insight),
            ("passive_investigation", values.investigation),
        ] {
            if let Some(value) = value {
                let mut stat = Mapping::new();
                stat.insert("value".into(), value.into());
                stats.insert(key.into(), stat.into());
            }
        }
        let mut classes = Vec::new();
        if !values.class.is_empty() {
            let mut row = Mapping::new();
            row.insert("name".into(), values.class.as_str().into());
            row.insert("level".into(), values.level.into());
            classes.push(Value::Mapping(row));
        }
        let mut party = Mapping::new();
        party.insert("guest".into(), values.guest.into());
        Ok(vec![
            ("splat_name", values.name.as_str().into()),
            ("splat_character", sheet(values.level, classes)),
            ("splat_stats", stats.into()),
            ("splat_party", party.into()),
        ])
    }

    /// Why Save waits, or `None` when the form can save.
    pub fn problem(&self) -> Option<String> {
        self.check().err()
    }
}

/// The limits of a member's number: a value outside them is a slip, in the form and in a note
/// alike, and every reader of the party can count with it (no sum or double overflows).
fn limits(field: Field) -> std::ops::RangeInclusive<i64> {
    match field {
        Field::Level => 1..=20,
        Field::ArmorClass | Field::Perception | Field::Insight | Field::Investigation => 1..=50,
        Field::MaxHp => 1..=9_999,
        Field::Initiative => -20..=20,
        Field::Name | Field::Class => 0..=0,
    }
}

/// The number typed for `field`, `None` when it is empty, or why it is wrong.
fn number(field: Field, typed: &str) -> Result<Option<i64>, String> {
    if typed.trim().is_empty() {
        return Ok(None);
    }
    let range = limits(field);
    crate::design::parse_signed(typed)
        .filter(|n| range.contains(n))
        .map(Some)
        .ok_or_else(|| match field {
            Field::Level => "Level must be a whole number from 1 to 20.".to_owned(),
            Field::Initiative => {
                "Initiative modifier must be a whole number from −20 to +20, such as +2.".to_owned()
            }
            _ => format!(
                "{} must be a whole number from {} to {}.",
                capitalized(field_words(field)),
                range.start(),
                crate::design::grouped_number(range.end().unsigned_abs() as usize),
            ),
        })
}

/// The form's words for a value, in a sentence.
fn field_words(field: Field) -> &'static str {
    match field {
        Field::Name => "a name",
        Field::Level => "a level",
        Field::Class => "a class",
        Field::ArmorClass => "armor class",
        Field::MaxHp => "maximum HP",
        Field::Initiative => "initiative modifier",
        Field::Perception => "passive perception",
        Field::Insight => "passive insight",
        Field::Investigation => "passive investigation",
    }
}

fn capitalized(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The sheet of a by-hand member: the level and class, and the sheet's other parts empty, as a
/// linked copy has them when its sheet holds none.
fn sheet(level: u64, classes: Vec<Value>) -> Value {
    let mut sheet = Mapping::new();
    sheet.insert("level".into(), level.into());
    sheet.insert("species".into(), "".into());
    sheet.insert("classes".into(), Value::Sequence(classes));
    for list in ["checks", "senses"] {
        sheet.insert(list.into(), Value::Sequence(Vec::new()));
    }
    for map in ["defenses", "casting", "attacks", "features", "spells"] {
        sheet.insert(map.into(), Mapping::new().into());
    }
    sheet.into()
}

/// A new member's note: its path in the campaign and its text.
pub fn new_note(form: &Form) -> Result<(String, String), String> {
    let fields = form.fields()?;
    let path = character_path(form.name.trim());
    let mut mapping = Mapping::new();
    mapping.insert("splat_id".into(), Uuid::new_v4().to_string().into());
    mapping.insert("splat_kind".into(), "creature".into());
    // A linked copy with no creature details has this empty too.
    mapping.insert("splat_creature".into(), Mapping::new().into());
    for (key, value) in fields {
        mapping.insert(key.into(), value);
    }
    let text = formats::write(&path, &mapping, "")?;
    Ok((path, text))
}

/// Why the form shows a member's class and level but cannot change them: the note holds more
/// than the form can show (two classes). `None` when the form can change them.
pub fn locked(entry: &Entry) -> Option<String> {
    let rows = class_rows(entry);
    (rows > 1).then(|| {
        let count = match rows {
            2 => "two".to_owned(),
            3 => "three".to_owned(),
            4 => "four".to_owned(),
            n => n.to_string(),
        };
        format!("{} has {count} classes. Edit them in the note.", entry.name)
    })
}

fn class_rows(entry: &Entry) -> usize {
    entry
        .fields
        .get("splat_character")
        .and_then(|sheet| sheet.get("classes")?.as_sequence())
        .map_or(0, Vec::len)
}

/// The member's note with the form's changes: only the values the DM changed (`saved` to
/// `form`) change, each in its place, and every other byte of the note stays (the DM's words,
/// comments, a stat's `unit`, a class's subclass). A change that Splat cannot make in place
/// is refused with the reason, and nothing is written.
pub fn edited_note(baseline: &str, saved: &Form, form: &Form) -> Result<String, String> {
    // The note as Splat reads it, so a save writes `\n` lines and no byte-order mark.
    let text = plain(baseline);
    let (original, changes) = edit_plan(&text, saved, form)?;
    if changes.is_empty() {
        return Ok(baseline.to_owned());
    }
    in_place::patch(&text, &original, &changes)
}

/// Save and Undo use the same paths, including the second level in a class row
/// and the whole mapping when a stat is cleared.
fn edit_plan(
    text: &str,
    saved: &Form,
    form: &Form,
) -> Result<(Entry, Vec<in_place::Change>), String> {
    use in_place::Step::{First, Key};
    let values = form.check()?;
    let original = Entry::parse("note.md", text)?;
    let mut changes = Vec::new();
    if saved.name.trim() != form.name.trim() {
        changes.push((vec![Key("splat_name")], Some(values.name.as_str().into())));
    }
    let rows = class_rows(&original);
    let class_changed = saved.class.trim() != form.class.trim();
    let level_changed = saved.level.trim() != form.level.trim();
    if (class_changed || level_changed)
        && let Some(reason) = locked(&original)
    {
        return Err(reason);
    }
    if level_changed {
        changes.push((
            vec![Key("splat_character"), Key("level")],
            Some(values.level.into()),
        ));
        if rows == 1 {
            changes.push((
                vec![Key("splat_character"), Key("classes"), First, Key("level")],
                Some(values.level.into()),
            ));
        }
    }
    if class_changed {
        let path = vec![Key("splat_character"), Key("classes")];
        changes.push(match (rows, values.class.is_empty()) {
            (1, false) => (
                vec![Key("splat_character"), Key("classes"), First, Key("name")],
                Some(values.class.as_str().into()),
            ),
            (_, true) => (path, Some(Value::Sequence(Vec::new()))),
            (_, false) => {
                let mut row = Mapping::new();
                row.insert("name".into(), values.class.as_str().into());
                row.insert("level".into(), values.level.into());
                (path, Some(Value::Sequence(vec![row.into()])))
            }
        });
    }
    for (key, field) in STATS {
        if saved.value(field).trim() == form.value(field).trim() {
            continue;
        }
        let path = vec![Key("splat_stats"), Key(key)];
        changes.push(match number(field, form.value(field))? {
            Some(n) => ([path, vec![Key("value")]].concat(), Some(n.into())),
            None => (path, None),
        });
    }
    if saved.guest != form.guest {
        changes.push((
            vec![Key("splat_party"), Key("guest")],
            Some(values.guest.into()),
        ));
    }
    Ok((original, changes))
}

/// Changes to values of a note's data, each made on its own line(s), so every other byte stays.
/// The data may be in the properties, in its own marked fence, or in the `splat_payload`
/// fence of a character (in a callout, each line after `> `). The result is read back: it must
/// hold exactly the original values with the changes, or nothing is returned.
mod in_place {
    use super::{Entry, Mapping, Value};
    use std::ops::Range;

    /// A step of a path into a field: a key of a mapping, or the first row of a list.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Step {
        Key(&'static str),
        First,
    }

    /// A value's path from its top-level field, and its new value (`None`: it goes).
    pub type Change = (Vec<Step>, Option<Value>);

    const CANNOT: &str =
        "Splat cannot change this note without changing other words in it. Edit it in the note.";

    /// One line of the data: where it starts in the note, the length of its callout prefix,
    /// and its words after the prefix (no line end).
    struct Line<'a> {
        start: usize,
        /// Its bytes, with its line end.
        len: usize,
        prefix: usize,
        words: &'a str,
    }

    /// Lines `from..to` of the data, and the column where the first line's words start (for a
    /// list row's first line, after its `- `).
    #[derive(Clone, Copy)]
    struct Block {
        from: usize,
        to: usize,
        first: Option<usize>,
        /// The column of the key that owns the block; `None` at the top of the data.
        owner: Option<usize>,
    }

    type Target = (Vec<Step>, String);

    /// What the edit would replace, including comments and unshown properties.
    /// Byte offsets may move when an unrelated part of the note changes.
    pub fn targets(
        text: &str,
        saved: &super::Form,
        form: &super::Form,
    ) -> Result<Vec<Target>, String> {
        let text = super::plain(text);
        let (_, changes) = super::edit_plan(&text, saved, form)?;
        changes
            .into_iter()
            .map(|(path, value)| {
                let (range, _) = change(&text, &path, value.as_ref())?;
                Ok((path, text[range].to_owned()))
            })
            .collect()
    }

    pub fn patch(text: &str, original: &Entry, changes: &[Change]) -> Result<String, String> {
        let mut after = text.to_owned();
        let mut expected = (*original.fields).clone();
        for (path, value) in changes {
            let (range, replacement) = change(&after, path, value.as_ref())?;
            after.replace_range(range, &replacement);
            set(&mut expected, path, value.clone())?;
        }
        let read = Entry::parse(&original.path, &after).map_err(|_| CANNOT.to_owned())?;
        if *read.fields != expected {
            return Err(CANNOT.into());
        }
        Ok(after)
    }

    /// The expected values: `path` set in `fields`.
    fn set(fields: &mut Mapping, path: &[Step], value: Option<Value>) -> Result<(), String> {
        let (Step::Key(root), rest) = path.split_first().ok_or(CANNOT)? else {
            return Err(CANNOT.into());
        };
        if rest.is_empty() {
            match value {
                Some(value) => fields.insert((*root).into(), value),
                None => fields.remove(*root),
            };
            return Ok(());
        }
        let mut at = fields.get_mut(*root).ok_or(CANNOT)?;
        for (n, step) in rest.iter().enumerate() {
            let last = n + 1 == rest.len();
            match step {
                Step::First => {
                    at = at
                        .as_sequence_mut()
                        .and_then(|rows| rows.first_mut())
                        .ok_or(CANNOT)?;
                }
                Step::Key(key) => {
                    let map = at.as_mapping_mut().ok_or(CANNOT)?;
                    if last {
                        match value {
                            Some(value) => map.insert((*key).into(), value),
                            None => map.remove(*key),
                        };
                        return Ok(());
                    }
                    if !map.contains_key(*key) {
                        map.insert((*key).into(), Mapping::new().into());
                    }
                    at = map.get_mut(*key).ok_or(CANNOT)?;
                }
            }
        }
        Err(CANNOT.into())
    }

    fn lines(text: &str, range: std::ops::Range<usize>) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        let mut start = range.start;
        for words in text[range.clone()].split_inclusive('\n') {
            let bare = words.strip_suffix('\n').unwrap_or(words);
            let prefix = if bare.starts_with("> ") {
                2
            } else if bare.starts_with('>') {
                1
            } else {
                0
            };
            lines.push(Line {
                start,
                len: words.len(),
                prefix,
                words: &bare[prefix..],
            });
            start += words.len();
        }
        lines
    }

    fn indent(words: &str) -> usize {
        words.len() - words.trim_start_matches(' ').len()
    }

    fn content(words: &str) -> bool {
        let words = words.trim();
        !words.is_empty() && !words.starts_with('#')
    }

    fn col(lines: &[Line], block: Block, at: usize) -> usize {
        match block.first {
            Some(col) if at == block.from => col,
            _ => indent(lines[at].words),
        }
    }

    fn child_col(lines: &[Line], block: Block) -> Option<usize> {
        (block.from..block.to)
            .find(|at| content(lines[*at].words))
            .map(|at| col(lines, block, at))
    }

    /// The line and column of `key` in a mapping block.
    fn key(lines: &[Line], block: Block, key: &str) -> Result<Option<(usize, usize)>, String> {
        let Some(child) = child_col(lines, block) else {
            return Ok(None);
        };
        for at in block.from..block.to {
            let words = lines[at].words;
            if !content(words) || col(lines, block, at) != child {
                continue;
            }
            let rest = &words[child..];
            if rest.starts_with('-') {
                return Err(CANNOT.into());
            }
            if let Some(after) = rest.strip_prefix(key).and_then(|r| r.strip_prefix(':'))
                && (after.is_empty() || after.starts_with(' '))
            {
                return Ok(Some((at, child)));
            }
        }
        Ok(None)
    }

    /// Where the value on a key's own line is: its byte range in the line's words (the comment
    /// left out), empty when the value is a block below.
    fn inline(words: &str, col: usize) -> std::ops::Range<usize> {
        let colon = col + words[col..].find(':').unwrap_or(0) + 1;
        let raw = &words[colon..];
        let mut quote = None;
        let mut comment = raw.len();
        let mut previous = ' ';
        for (at, ch) in raw.char_indices() {
            match (quote, ch) {
                (None, '#') if previous.is_whitespace() => {
                    comment = at;
                    break;
                }
                (None, '\'' | '"') => quote = Some(ch),
                (Some(open), _) if ch == open => quote = None,
                _ => {}
            }
            previous = ch;
        }
        let value = &raw[..comment];
        let start = colon + value.len() - value.trim_start().len();
        start..(colon + value.trim_end().len()).max(start)
    }

    /// The lines under a key at `col`: deeper ones, and a list at its own column.
    fn below(lines: &[Line], block: Block, at: usize, col: usize) -> Block {
        let mut end = at + 1;
        for (next, line) in lines.iter().enumerate().take(block.to).skip(at + 1) {
            let words = line.words;
            if !content(words) {
                continue;
            }
            let indent = indent(words);
            if indent < col || (indent == col && !words[indent..].starts_with('-')) {
                break;
            }
            end = next + 1;
        }
        Block {
            from: at + 1,
            to: end,
            first: None,
            owner: Some(col),
        }
    }

    /// The first row of a list block.
    fn first_row(lines: &[Line], block: Block) -> Result<Block, String> {
        let at = (block.from..block.to)
            .find(|at| content(lines[*at].words))
            .ok_or(CANNOT)?;
        let words = lines[at].words;
        let dash = indent(words);
        let rest = words[dash..].strip_prefix("- ").ok_or(CANNOT)?;
        if !content(rest) {
            return Err(CANNOT.into());
        }
        let first = dash + 2 + indent(rest);
        let mut end = at + 1;
        for (next, line) in lines.iter().enumerate().take(block.to).skip(at + 1) {
            let words = line.words;
            if content(words) {
                if indent(words) <= dash {
                    break;
                }
                end = next + 1;
            }
        }
        Ok(Block {
            from: at,
            to: end,
            first: Some(first),
            owner: Some(dash),
        })
    }

    /// `key: value` as lines at `col`, each with the callout `prefix`.
    fn written(key: &str, value: &Value, col: usize, prefix: &str) -> Result<String, String> {
        let mut field = Mapping::new();
        field.insert(key.into(), value.clone());
        let yaml = serde_yaml_ng::to_string(&field).map_err(|e| e.to_string())?;
        Ok(yaml
            .lines()
            .map(|line| format!("{prefix}{}{line}\n", " ".repeat(col)))
            .collect())
    }

    /// The data that holds `root`: its lines, and the path from them.
    fn data<'t, 'p>(
        text: &'t str,
        path: &'p [Step],
    ) -> Result<(Vec<Line<'t>>, &'p [Step]), String> {
        let Some(Step::Key(root)) = path.first() else {
            return Err(CANNOT.into());
        };
        let fence = |marker: &str| -> Option<std::ops::Range<usize>> {
            let at = text.find(marker)? + marker.len();
            let open = text[at..].find("```yaml")? + at;
            let start = text[open..].find('\n')? + open + 1;
            let stop = text[start..]
                .find("\n```")
                .or_else(|| text[start..].find("\n> ```"))?
                + start
                + 1;
            Some(start..stop)
        };
        if let Some(range) = fence(&format!("<!-- splat:yaml path={root} -->")) {
            return Ok((lines(text, range), &path[1..]));
        }
        let top = |range: std::ops::Range<usize>| {
            let lines = lines(text, range);
            let holds = lines.iter().any(|line| {
                line.words
                    .strip_prefix(*root)
                    .is_some_and(|rest| rest.starts_with(':'))
            });
            holds.then_some(lines)
        };
        if let Some(front) = text.strip_prefix("---\n").and_then(|rest| {
            let end = rest.find("\n---")?;
            Some(4..4 + end + 1)
        }) && let Some(lines) = top(front)
        {
            return Ok((lines, path));
        }
        fence("<!-- splat:yaml path=splat_payload -->")
            .and_then(top)
            .map(|lines| (lines, path))
            .ok_or_else(|| CANNOT.to_owned())
    }

    /// One replacement in the note, from the first byte it will change to the last.
    fn change(
        text: &str,
        path: &[Step],
        value: Option<&Value>,
    ) -> Result<(Range<usize>, String), String> {
        let (lines, path) = data(text, path)?;
        if path.is_empty() {
            return Err(CANNOT.into());
        }
        let mut block = Block {
            from: 0,
            to: lines.len(),
            first: None,
            owner: None,
        };
        let prefix = |at: usize| &text[lines[at].start..lines[at].start + lines[at].prefix];
        // The data's end: where a line after its last one would start.
        let end = lines.last().map_or(0, |line| line.start + line.len);
        let at_line = |at: usize| lines.get(at).map_or(end, |line| line.start);
        for (n, step) in path.iter().enumerate() {
            let last = n + 1 == path.len();
            let Step::Key(name) = step else {
                if last {
                    return Err(CANNOT.into());
                }
                block = first_row(&lines, block)?;
                continue;
            };
            match key(&lines, block, name)? {
                Some((at, col)) => {
                    let words = lines[at].words;
                    let range = inline(words, col);
                    let own_line = col == indent(words);
                    if !last {
                        if !range.is_empty() {
                            return Err(CANNOT.into());
                        }
                        block = below(&lines, block, at, col);
                        continue;
                    }
                    let under = below(&lines, block, at, col);
                    let Some(value) = value else {
                        if !own_line {
                            return Err(CANNOT.into());
                        }
                        return Ok((at_line(at)..at_line(under.to), String::new()));
                    };
                    let scalar = serde_yaml_ng::to_string(value).map_err(|e| e.to_string())?;
                    let scalar = scalar.trim_end();
                    let block_scalar = words[range.clone()].starts_with(['|', '>']);
                    if !range.is_empty() && !scalar.contains('\n') && !block_scalar {
                        let line = &lines[at];
                        let from = line.start + line.prefix + range.start;
                        let to = line.start + line.prefix + range.end;
                        return Ok((from..to, scalar.to_owned()));
                    }
                    if !own_line {
                        return Err(CANNOT.into());
                    }
                    let lines_of = written(name, value, col, prefix(at))?;
                    return Ok((at_line(at)..at_line(under.to), lines_of));
                }
                None => {
                    let Some(value) = value else {
                        return Ok((0..0, String::new()));
                    };
                    // The rest of the path is new: one nested value under this block.
                    let mut nested = value.clone();
                    for step in path[n + 1..].iter().rev() {
                        let Step::Key(inner) = step else {
                            return Err(CANNOT.into());
                        };
                        let mut map = Mapping::new();
                        map.insert((*inner).into(), nested);
                        nested = map.into();
                    }
                    let col = child_col(&lines, block)
                        .unwrap_or_else(|| block.owner.map_or(0, |owner| owner + 2));
                    let last_line = (block.from..block.to)
                        .rev()
                        .find(|at| content(lines[*at].words))
                        .unwrap_or(block.from.saturating_sub(1));
                    let lines_of = written(name, &nested, col, prefix(last_line))?;
                    let at = at_line(last_line + 1);
                    return Ok((at..at, lines_of));
                }
            }
        }
        Err(CANNOT.into())
    }
}

/// The new member's path. Drop characters a file name cannot hold.
fn character_path(name: &str) -> String {
    let safe: String = name
        .chars()
        .filter(|c| !c.is_control() && !"/\\:*?\"<>|#^[]".contains(*c))
        .collect();
    let safe = safe.trim().trim_matches('.');
    format!(
        "{FOLDER}/{}.md",
        if safe.is_empty() { "Character" } else { safe }
    )
}

/// A note's text as Splat reads it: `\n` line ends and no byte-order mark.
fn plain(text: &str) -> String {
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// A by-hand member as its note holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    /// Field values in the current note, also used to compare an older draft.
    pub form: Form,
    /// Its path in the campaign.
    pub path: String,
    /// The bytes Splat read, as the file holds them (its line ends, a byte-order mark): a save
    /// replaces the file only while it still holds them.
    pub text: String,
    pub facts: Facts,
    pub guest: bool,
    /// The file of its portrait: the first image its note embeds, found as Obsidian finds it
    /// (`ByHand::find_portraits`). `None` while none is found: the initials show.
    pub portrait: Option<PathBuf>,
}

/// A note in the by-hand folder that is not a member Splat can read. It stops only itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub path: String,
    pub reason: String,
    /// The member a second copy holds (a sync conflict): Save of that member waits for the DM
    /// to keep one copy.
    pub copy_of: Option<Uuid>,
}

/// The by-hand members of the campaign, read from its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub members: Vec<Member>,
    pub faults: Vec<Fault>,
}

impl Read {
    /// The files that hold member `id` in this read: its note, or each copy of it.
    pub fn files_of(&self, id: Uuid) -> Vec<&str> {
        self.members
            .iter()
            .filter(|member| member.id == id)
            .map(|member| member.path.as_str())
            .chain(
                self.faults
                    .iter()
                    .filter(|fault| fault.copy_of == Some(id))
                    .map(|fault| fault.path.as_str()),
            )
            .collect()
    }
}

/// Read the by-hand folder of the campaign at `root`. It reads only that folder's notes, so it
/// costs O(party), not O(campaign).
pub fn read(root: &Path) -> Read {
    let folder = root.join(FOLDER);
    let mut read = Read::default();
    let Ok(listing) = std::fs::read_dir(&folder) else {
        return read;
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(|item| item.ok().map(|item| item.path()))
        .filter(|path| splat::content::is_note_file(path) && path.is_file())
        .collect();
    paths.sort();
    for path in paths {
        let relative = format!(
            "{FOLDER}/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        // The file's own bytes stay for the guard of a save; Splat reads them as `\n` lines.
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                let reason = splat_content::file_fault::FileFault::read(&relative, &error)
                    .headline_naming("this file");
                read.faults.push(Fault {
                    path: relative,
                    reason,
                    copy_of: None,
                });
                continue;
            }
        };
        if !text.contains("splat_party") {
            continue;
        }
        match Entry::read(&relative, &plain(&text)) {
            Ok(entry) => match (source(&entry, None), Values::of(&entry)) {
                (Some(Source::ByHand { guest }), Ok(values)) => read.members.push(Member {
                    id: entry.id,
                    form: Form::of(&entry),
                    path: relative,
                    facts: Facts::from(&values),
                    text,
                    guest,
                    portrait: None,
                }),
                // A value the form would refuse: named, as the form names it.
                (_, Err(reason)) if entry.fields.contains_key("splat_character") => {
                    read.faults.push(Fault {
                        path: relative,
                        reason,
                        copy_of: None,
                    });
                }
                _ => read.faults.push(Fault {
                    path: relative,
                    reason: "This note has a party mark but no character sheet.".into(),
                    copy_of: None,
                }),
            },
            Err(error) => read.faults.push(Fault {
                path: relative,
                // Even a character that fails schema validation can have all its fields.
                // Name the value with the same words the form would use.
                reason: error
                    .known
                    .as_deref()
                    .filter(|entry| entry.fields.contains_key("splat_character"))
                    .and_then(|entry| Values::of(entry).err())
                    .unwrap_or_else(|| {
                        format!("Splat cannot read this character: {}", error.message)
                    }),
                copy_of: None,
            }),
        }
    }
    // Two notes with one id (a sync conflict): neither is the member until the DM keeps one.
    let mut ids = std::collections::BTreeMap::<Uuid, usize>::new();
    for member in &read.members {
        *ids.entry(member.id).or_default() += 1;
    }
    let (kept, copies): (Vec<_>, Vec<_>) = read
        .members
        .into_iter()
        .partition(|member| ids[&member.id] == 1);
    read.members = kept;
    for copy in copies {
        read.faults.push(Fault {
            reason: format!(
                "Two notes hold {}. Keep one and delete the other.",
                copy.facts.name
            ),
            path: copy.path,
            copy_of: Some(copy.id),
        });
    }
    read.members
        .sort_by_key(|member| (member.facts.name.to_lowercase(), member.id));
    read
}

/// Why another member or a new form waits for the open one.
pub const SAVE_OR_DISCARD: &str = "Save or discard this character first.";

/// The by-hand members of the active campaign, and the open form. The campaign's own: a new
/// campaign reads its folder again and drops the form.
#[derive(Default)]
pub struct ByHand {
    draft_editor: splat_content::recovery::Editor,
    root: Option<(Uuid, PathBuf)>,
    read: Revised<Read>,
    /// The member open on the Party page, if a by-hand one is.
    pub selected: Option<Uuid>,
    /// The form open on the Party page: a new member's, or the selected member's.
    pub form: Option<Draft>,
    /// The values each Discard dropped, by whose form they were, with `Undo discard`.
    dropped: crate::design::Results<FormOf, Dropped>,
    /// Each member Delete removed, by member, with its Undo.
    deleted: crate::design::Results<Removed, Deleted>,
    /// The image index and the members the portraits were found for (`find_portraits`).
    portraits_for: Option<(Option<u64>, crate::design::memo::Revision)>,
    /// Why the last Delete removed nothing, with the member it was for. It ends at the next
    /// Delete, an Undo of one, and a change of campaign.
    pub delete_error: Option<(Uuid, String)>,
    /// The last completed member write in this campaign, including Delete and Undo.
    pub write_warning: Option<String>,
}

/// The member a Delete removed: its result's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removed(pub Uuid);

impl crate::design::results::Owner for Removed {
    type Scope = ();
    fn scope(&self) -> &() {
        &()
    }
}

/// A member Delete removed: the exact bytes its note held, for Undo. Undo writes them back
/// only where no file stands now; else it refuses with its reason and the other file stays. It
/// ends at its Undo and at a change of campaign: a deleted member has no other action.
pub struct Deleted {
    pub id: Uuid,
    pub name: String,
    /// Where the note was, in the campaign folder.
    path: PathBuf,
    bytes: Vec<u8>,
}

impl crate::design::results::Kept for Deleted {
    type Owner = Removed;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        owner_changed: crate::design::results::OwnerChanged::Ends,
        disk_changed: crate::design::results::DiskChanged::Stays,
        press: crate::design::results::Press::Undo,
    };
    fn owner(&self) -> Removed {
        Removed(self.id)
    }
}

/// Whose form a result belongs to: a member's, or the new character's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormOf {
    Member(Uuid),
    New,
}

crate::design::results::result_scope!(FormOf, ());

/// The values Discard dropped from a form: `Undo discard` puts them back into that form. It
/// ends with the next edit, Save or Discard of the same form, its Undo, a change of the
/// member's note on disk, and a change of campaign. A Discard of another form leaves it.
pub struct Dropped {
    draft: Draft,
    /// The current note can have moved since the draft opened.
    file: Option<(String, String)>,
}

impl crate::design::results::Kept for Dropped {
    type Owner = FormOf;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> FormOf {
        self.draft.of()
    }
}

impl Draft {
    /// Whose form this is.
    pub fn of(&self) -> FormOf {
        self.of
            .as_ref()
            .map_or(FormOf::New, |(id, ..)| FormOf::Member(*id))
    }
}

/// Guidance is separate from the last failed Save. A decision never survives a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Prompt {
    #[default]
    None,
    Stay,
    Changed(String),
    ConfirmDiscard(String),
}

/// The form open on the Party page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    /// The member it edits, with the bytes it was opened from; `None` for a new member.
    pub of: Option<(Uuid, String, String)>,
    pub saved: Form,
    pub form: Form,
    /// Why the last Save did not write. It ends at the next change or Save.
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    pub prompt: Prompt,
    /// Why the class and level are shown but cannot change here ([`locked`]).
    pub locked: Option<String>,
}

impl Draft {
    pub fn dirty(&self) -> bool {
        self.form != self.saved
    }

    /// The same advice applies on refocus and after Undo. An incomplete form
    /// cannot be compared with the new note until the DM finishes that field.
    fn changed_note(&self, path: &str, advice: &str) -> Prompt {
        let words = match self.form.problem() {
            Some(problem) => format!(
                "{path} changed. {problem} Finish the form, then choose Discard and Undo discard to check your edits against the current note."
            ),
            None => format!("{path} changed. {advice}"),
        };
        Prompt::Changed(words)
    }

    /// Carry only the DM's edits to the reloaded form. If the same field changed
    /// outside Splat, keep the old baseline so Save cannot replace that change.
    fn restore(&mut self, mut prior: Draft) {
        let fields = [Field::Name, Field::Level, Field::Class]
            .into_iter()
            .chain(STATS.map(|(_, field)| field));
        for field in fields {
            if prior.form.value(field) != prior.saved.value(field) {
                self.form.set(field, prior.form.value(field));
            }
        }
        if prior.form.guest != prior.saved.guest {
            self.form.guest = prior.form.guest;
        }
        let (Some((_, _, old)), Some((_, path, now))) = (&prior.of, &self.of) else {
            return;
        };
        if old == now {
            return;
        }
        if let Ok(before) = in_place::targets(old, &prior.saved, &prior.form)
            && let Ok(after) = in_place::targets(now, &self.saved, &self.form)
            && before == after
        {
            return;
        }
        prior.error = None;
        prior.prompt = prior.changed_note(
            path,
            "Splat cannot combine these changes safely. Copy your edits before discarding this draft.",
        );
        *self = prior;
    }
}

impl ByHand {
    /// Save can reach disk just before the draft checkpoint, including when
    /// a new member first receives its id. Reopen a matching note clean.
    fn saved_member(&self, draft: &Draft) -> Option<Uuid> {
        let values = draft.form.check().ok()?;
        let member = match &draft.of {
            Some((id, ..)) => self.member(*id)?,
            None => {
                let path = character_path(&values.name);
                self.members().iter().find(|m| m.path == path)?
            }
        };
        (member.guest == values.guest && member.facts == Facts::from(&values)).then_some(member.id)
    }

    /// Keep the original bytes with the draft. Saving a recovered form uses the
    /// same outside-change check as saving one that never left the screen.
    pub(crate) fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        if self
            .root
            .as_ref()
            .is_none_or(|(id, _)| Some(*id) != drafts.campaign())
        {
            return;
        }
        let (draft, draft_work) = drafts.claim::<Draft>(
            &self.draft_editor,
            splat_content::recovery::Kind::PARTY_CHARACTER,
        );
        if !self.dirty()
            && let Some(draft) = draft_work
        {
            if let Some(id) = self.saved_member(&draft) {
                self.select(id);
            } else {
                self.selected = draft.of.as_ref().map(|(id, ..)| *id);
                self.form = Some(draft);
                self.refresh_form();
            }
        }
        draft.changes(drafts, self.dirty(), || &self.form);
    }

    /// Follow the active campaign: its id and folder.
    pub fn sync(&mut self, campaign: Option<(Uuid, PathBuf)>) {
        if campaign != self.root {
            self.root = campaign;
            self.selected = None;
            self.form = None;
            self.dropped = crate::design::Results::new();
            self.deleted = crate::design::Results::new();
            self.write_warning = None;
            self.delete_error = None;
            self.reload();
        }
    }

    /// Read the folder again: at a campaign change, after a save, and when the app looks at its
    /// files again (an edit in another app, a sync).
    pub fn reload(&mut self) {
        let mut read = self
            .root
            .as_ref()
            .map_or_else(Read::default, |(_, root)| read(root));
        // A note that holds the same bytes keeps the portrait found for it, so a read that
        // changes nothing leaves the revision. A party is small: the pairs cost O(party²).
        for member in &mut read.members {
            member.portrait = self
                .read
                .members
                .iter()
                .find(|old| old.id == member.id && old.text == member.text)
                .and_then(|old| old.portrait.clone());
        }
        self.read.set(read);
        // A discarded form's Undo stays only while its note holds what it held then.
        self.dropped.disk_changed(|dropped| {
            let (FormOf::Member(id), Some((path, text))) = (dropped.draft.of(), &mut dropped.file)
            else {
                return true;
            };
            if let Some(member) = self.read.members.iter().find(|m| m.id == id) {
                if member.path != *path {
                    path.clone_from(&member.path);
                }
                return member.text == *text;
            }
            // An incomplete listing proves nothing. A second copy still ends the result.
            self.read.files_of(id).is_empty()
                && self.root.as_ref().is_some_and(|(_, root)| {
                    splat_campaign::file_batch::FileState::read(
                        &root.join(path.as_str()),
                        Some(text.as_bytes()),
                    )
                    .changed_file()
                    .is_none()
                })
        });
        if self
            .selected
            .is_some_and(|id| !self.members().iter().any(|m| m.id == id))
        {
            self.selected = None;
        }
        self.refresh_form();
    }

    /// Follow the member by id. A clean form follows its row immediately.
    /// Only the DM can give up a changed form, even if its row disappeared.
    fn refresh_form(&mut self) {
        let Some(draft) = &mut self.form else { return };
        let Some((id, path, text)) = &draft.of else {
            return;
        };
        let current = self.read.members.iter().find(|m| m.id == *id);
        self.selected = current.map(|m| m.id);
        if current.is_some_and(|m| m.path == *path && m.text == *text) {
            if !matches!(draft.prompt, Prompt::Stay) {
                draft.prompt = Prompt::None;
            }
        } else if !draft.dirty() && (current.is_some() || self.dropped.get(&draft.of()).is_none()) {
            let id = *id;
            self.select(id);
        } else if current.is_some() {
            draft.prompt = draft.changed_note(
                path,
                "Discard to load the current note. You can undo the discard.",
            );
        } else if !matches!(draft.prompt, Prompt::ConfirmDiscard(_)) {
            draft.prompt = Prompt::Changed(format!(
                "Check {path}. Splat needs one readable note for this character."
            ));
        }
    }

    /// Whose open form has values that are not saved: the one answer for that member's list
    /// row mark, the form's title and the leave question (`dirty`).
    pub fn unsaved(&self) -> Option<FormOf> {
        self.form
            .as_ref()
            .filter(|draft| draft.dirty())
            .map(Draft::of)
    }

    /// The open form has values that are not saved.
    pub fn dirty(&self) -> bool {
        self.unsaved().is_some()
    }

    pub fn members(&self) -> &[Member] {
        &self.read.members
    }

    pub fn faults(&self) -> &[Fault] {
        &self.read.faults
    }

    /// Advances when the members or the faults change.
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.read.revision()
    }

    pub fn member(&self, id: Uuid) -> Option<&Member> {
        self.members().iter().find(|member| member.id == id)
    }

    /// This remains true across edits, a failed save and a dismissed warning.
    pub fn changed_on_disk(&self, draft: &Draft) -> bool {
        draft.of.as_ref().is_some_and(|(id, path, text)| {
            self.member(*id)
                .is_none_or(|m| m.path != *path || m.text != *text)
        })
    }

    /// Whether the open form may give way to another: not while it holds unsaved values. Then
    /// the form says so and stays, so no click loses what the DM typed.
    pub fn may_leave(&mut self) -> bool {
        match &mut self.form {
            Some(draft) if draft.dirty() => {
                if draft.error.is_none() && matches!(draft.prompt, Prompt::None) {
                    draft.prompt = Prompt::Stay;
                }
                false
            }
            _ => true,
        }
    }

    /// Open the form for a new member, unless the open form has unsaved values.
    pub fn add(&mut self) {
        if !self.may_leave() {
            return;
        }
        let form = Form {
            level: "1".into(),
            ..Form::default()
        };
        self.form = Some(Draft {
            of: None,
            saved: form.clone(),
            form,
            error: None,
            prompt: Prompt::None,
            locked: None,
        });
    }

    /// Select a by-hand member, with its form open on what its note holds.
    pub fn select(&mut self, id: Uuid) {
        self.form = self.member(id).and_then(|member| {
            let entry = Entry::parse(&member.path, &plain(&member.text)).ok()?;
            let form = member.form.clone();
            Some(Draft {
                of: Some((id, member.path.clone(), member.text.clone())),
                saved: form.clone(),
                form,
                error: None,
                prompt: Prompt::None,
                locked: locked(&entry),
            })
        });
        self.selected = self.form.as_ref().map(|_| id);
    }

    /// The DM typed `words` in a value of the open form.
    pub fn edit(&mut self, field: Field, words: &str) {
        if let Some(draft) = &mut self.form {
            if draft.locked.is_some() && matches!(field, Field::Level | Field::Class) {
                return;
            }
            draft.form.set(field, words);
            self.edited();
        }
    }

    /// The DM ticked or cleared Guest.
    pub fn set_guest(&mut self, guest: bool) {
        if let Some(draft) = &mut self.form {
            draft.form.guest = guest;
            self.edited();
        }
    }

    fn edited(&mut self) {
        if let Some(draft) = &mut self.form {
            draft.error = None;
            draft.prompt = Prompt::None;
            self.dropped.owner_changed(&draft.of());
            if !draft.dirty() {
                self.refresh_form();
            }
        }
    }

    /// Put the form back to what the note holds now (read again, so a change from another
    /// program shows); a new member's form goes back to empty. The values it dropped stay for
    /// `Undo discard` ([`Dropped`]).
    pub fn discard(&mut self) {
        let Some(mut draft) = self.form.take() else {
            return;
        };
        self.reload();
        match &draft.of {
            Some((id, path, _)) => {
                self.select(*id);
                if self.form.is_none() && draft.dirty() {
                    let reason = if self.files_of(*id).len() > 1 {
                        format!("Two notes hold {}.", draft.saved.name)
                    } else {
                        format!("Splat cannot read this character from {path}.")
                    };
                    draft.prompt = Prompt::ConfirmDiscard(format!(
                        "{reason} Discard your edits? You cannot undo this."
                    ));
                    self.form = Some(draft);
                    return;
                }
            }
            None => self.add(),
        }
        if draft.dirty() {
            let file = self
                .form
                .as_ref()
                .and_then(|d| d.of.as_ref())
                .map(|(_, path, text)| (path.clone(), text.clone()));
            self.dropped.record(Dropped { draft, file });
        }
    }

    /// Only the form that asked can lose its words. An edit cancels the question.
    pub fn answer_discard(&mut self, owner: FormOf, discard: bool) {
        let Some(draft) = &mut self.form else { return };
        if draft.of() != owner || !matches!(draft.prompt, Prompt::ConfirmDiscard(_)) {
            return;
        }
        if discard {
            self.form = None;
            self.selected = None;
        } else {
            draft.prompt = Prompt::None;
        }
    }

    /// Close the open form for the list (`Back to the party`), unless it has unsaved values.
    pub fn leave(&mut self) {
        if self.may_leave() {
            self.form = None;
            self.selected = None;
        }
    }

    /// Close a new character's form that holds nothing typed (`Cancel`).
    pub fn cancel(&mut self) {
        if self.form.as_ref().is_some_and(|draft| draft.of.is_none()) && self.may_leave() {
            if let Some(id) = self.selected {
                self.select(id);
            } else {
                self.form = None;
            }
        }
    }

    /// The open form's discarded values, with their Undo, while they stand.
    pub fn discarded(&self) -> Option<crate::design::results::Shown<'_, Dropped>> {
        self.dropped.get(&self.form.as_ref()?.of())
    }

    /// `Undo discard` of the line `ticket` names: its values go back into their own form, while
    /// it is open. Another form's line is never undone here.
    pub fn undo_discard(&mut self, ticket: crate::design::results::Ticket) {
        self.reload();
        let open = self.form.as_ref().map(Draft::of);
        if let Some(FormOf::Member(id)) = open
            && self.member(id).is_none()
        {
            // refresh_form has named the unreadable note. Keep the ticket for a retry.
            return;
        }
        let undone = self.dropped.undo_by(ticket, |dropped| {
            (Some(dropped.draft.of()) == open).then_some(()).ok_or(())
        });
        if let (Ok((dropped, ())), Some(draft)) = (undone, &mut self.form) {
            draft.restore(dropped.draft);
        }
    }

    /// Find each member's portrait with `find`, which takes a note's bytes and gives the file
    /// of its first embedded image. Only when the image index (`index`, its load) or the
    /// members changed since the last time: a frame where neither did costs O(1).
    pub fn find_portraits(&mut self, index: Option<u64>, find: impl Fn(&str) -> Option<PathBuf>) {
        if self.portraits_for == Some((index, self.read.revision())) {
            return;
        }
        self.read.revise(|read| {
            let mut changed = crate::design::memo::Changed::No;
            for member in &mut read.members {
                let portrait = find(&member.text);
                if portrait != member.portrait {
                    member.portrait = portrait;
                    changed = crate::design::memo::Changed::Yes;
                }
            }
            changed
        });
        self.portraits_for = Some((index, self.read.revision()));
    }

    /// The files that hold member `id`, as the last read of the folder found them: its note,
    /// or each copy of it (a sync conflict leaves two). The one answer Save, Delete and the
    /// Undo of a Delete ask, each after it reads the folder again.
    pub fn files_of(&self, id: Uuid) -> Vec<&str> {
        self.read.files_of(id)
    }

    /// Delete the member `id`: its note goes while it still holds the bytes Splat read
    /// (`file_batch::remove_seen`), and its result keeps those exact bytes for Undo. Not while
    /// its form has unsaved values (the row's Delete waits with [`SAVE_OR_DISCARD`]). A note
    /// that changed since Splat read it stays, and the reason shows.
    pub fn delete(&mut self, id: Uuid) {
        use splat_campaign::file_batch::{Print, Written, remove_seen};
        let Some((_, root)) = self.root.clone() else {
            return;
        };
        if self.unsaved() == Some(FormOf::Member(id)) {
            return;
        }
        self.delete_error = None;
        let name = self.member(id).map(|member| member.facts.name.clone());
        // Read the folder first: a copy that came since (a sync conflict) means two notes hold
        // the member, and Delete waits until the DM keeps one.
        self.reload();
        if self.files_of(id).len() > 1 {
            self.delete_error = Some((
                id,
                format!(
                    "Two notes hold {}. Keep one and delete the other.",
                    name.as_deref().unwrap_or("this character")
                ),
            ));
            return;
        }
        let Some(member) = self.member(id).cloned() else {
            return;
        };
        let path = root.join(&member.path);
        let outcome = remove_seen(&path, &Print::of(member.text.as_bytes()));
        let words = outcome.words(&path);
        if let Written::Done(bytes) | Written::Unsynced(bytes, _) = outcome {
            self.deleted.record(Deleted {
                id,
                name: member.facts.name.clone(),
                path,
                bytes: bytes.into_undo(),
            });
            self.dropped.owner_changed(&FormOf::Member(id));
            // The form and the selection have their own owners: the form closes only when it
            // is this member's (a new character's form stays, with its typed values).
            if self.form.as_ref().map(Draft::of) == Some(FormOf::Member(id)) {
                self.form = None;
            }
            if self.selected == Some(id) {
                self.selected = None;
            }
            self.write_warning = words;
        } else if let Some(words) = words {
            self.delete_error = Some((id, words));
        }
        self.reload();
    }

    /// The members Delete removed, newest first, each with its Undo.
    pub fn deleted(
        &self,
        frame: &crate::design::outcome::PaneFrame,
    ) -> impl Iterator<Item = crate::design::results::Shown<'_, Deleted>> {
        self.deleted.unscoped(frame)
    }

    /// Undo of the Delete the line `ticket` names: the note's exact bytes go back to its path,
    /// while no file stands there. A file there now stays, and the line says why; so does a
    /// folder that refuses the write, and the bytes stay for another try.
    pub fn undo_delete(&mut self, ticket: crate::design::results::Ticket) {
        use crate::design::results::{
            Cause, FailedAct, Fallback, File, Folder, Kind, Name, Recovery, Refusal, Step, Thing,
        };
        use splat_campaign::file_batch::{Refusal as Refused, Written, write};
        self.delete_error = None;
        // Read the folder first: a note that holds the member's id again (a sync brought a
        // copy back) refuses the Undo, so no two notes hold one character.
        self.reload();
        let read = &self.read;
        let undone = self.deleted.undo_or_refuse(ticket, |deleted| {
            let refused = |cause, step| {
                let fallback = || Name::fallback(Fallback::ThisCharacter);
                let what = Name::new(&deleted.name).unwrap_or_else(fallback);
                Refusal::new(
                    FailedAct::NotPutBack {
                        what: Thing::new(Kind::Character, what),
                        into: Name::new(FOLDER).unwrap_or_else(fallback),
                    },
                    cause,
                    Recovery::First(step),
                )
            };
            if !read.files_of(deleted.id).is_empty() {
                let fallback = || Name::fallback(Fallback::ThisCharacter);
                let name = Name::new(&deleted.name).unwrap_or_else(fallback);
                return Err(refused(Cause::CharacterElsewhere(name), Step::MoveAside));
            }
            match write(&deleted.path, None, &deleted.bytes) {
                done @ (Written::Done(()) | Written::Unsynced(..)) => Ok(done.words(&deleted.path)),
                Written::Refused(Refused::Exists | Refused::Changed) => Err(refused(
                    Cause::Occupied(File::CharacterNote),
                    Step::MoveAside,
                )),
                Written::Refused(_) | Written::NotRestored { .. } => Err(refused(
                    Cause::FolderNotWritable(Folder::Characters),
                    Step::FixOutside(Folder::Characters),
                )),
            }
        });
        if let Ok((_, warning)) = undone {
            self.write_warning = warning;
            self.reload();
        }
    }

    /// Write the open form to its note. A new member's note is made; a member's note is
    /// replaced only while it still holds the bytes the form was opened from, so words that
    /// another program wrote stay. A failed save keeps the form and says why.
    pub fn save(&mut self) {
        let Some((_, root)) = self.root.clone() else {
            return;
        };
        // Read the folder first: a second copy that came since (a sync conflict) stops the
        // save, and the draft and both files stay until the DM keeps one.
        self.reload();
        let disputed = self.form.as_ref().and_then(|draft| {
            let (id, ..) = draft.of.as_ref()?;
            (self.files_of(*id).len() > 1).then(|| {
                format!(
                    "Two notes hold {}. Keep one and delete the other, then save.",
                    draft.saved.name
                )
            })
        });
        let Some(draft) = &mut self.form else {
            return;
        };
        let prompt = std::mem::take(&mut draft.prompt);
        if let Some(reason) = disputed {
            draft.error = Some(reason);
            return;
        }
        // The one write: a new note where none is, or a note that still holds `baseline`.
        let planned = match &draft.of {
            None => new_note(&draft.form).map(|(path, text)| (path, None, text)),
            Some((_, path, baseline)) => edited_note(baseline, &draft.saved, &draft.form)
                .map(|text| (path.clone(), Some(baseline.clone()), text)),
        };
        let written = planned.and_then(|(path, baseline, text)| {
            if baseline.as_deref() == Some(text.as_str()) {
                return Entry::parse(&path, &text).map(|entry| (entry.id, None));
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "the party form owns this member draft"
            )]
            let wrote =
                splat_content_ui::file_act::save_entry(&root, &path, baseline.as_deref(), &text);
            match wrote {
                Err(error) if error == crate::library::NOTE_CHANGED.as_str() => Err(match prompt {
                    Prompt::Changed(words) => words,
                    // The note changed after the folder read.
                    _ => format!("{path} changed. Check the note before discarding your edits."),
                }),
                other => other.map(|(entry, wrote)| (entry.id, Some(wrote))),
            }
        });
        match written {
            Ok((id, wrote)) => {
                if let Some(wrote) = wrote {
                    self.write_warning = wrote.unsynced().map(str::to_owned);
                }
                self.dropped.owner_changed(&draft.of());
                self.dropped.owner_changed(&FormOf::Member(id));
                self.reload();
                self.select(id);
            }
            Err(error) => draft.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    fn form(name: &str, level: &str) -> Form {
        Form {
            name: name.into(),
            level: level.into(),
            class: "Rogue".into(),
            armor_class: "14".into(),
            max_hp: "21".into(),
            initiative: "+3".into(),
            perception: "13".into(),
            insight: "11".into(),
            investigation: String::new(),
            guest: true,
        }
    }

    /// A new member's note reads back as a by-hand member with the form's facts; an edit
    /// changes only what the form writes and keeps the DM's words.
    #[test]
    fn a_member_made_by_hand_reads_back_and_edits_keep_other_words() {
        let (path, text) = new_note(&form("Mira Vey", "3")).unwrap();
        assert_eq!(path, "Characters/Mira Vey.md");
        assert!(
            text.contains("Splat data (edit in Splat)") && !text.contains("D&D Beyond"),
            "a hand-made note is edited in Splat: {text}"
        );
        let entry = Entry::parse(&path, &text).unwrap();
        assert_eq!(
            source(&entry, Some("123")),
            Some(Source::ByHand { guest: true })
        );
        let made = facts(&entry).unwrap();
        assert_eq!(
            (
                made.level,
                made.class.as_str(),
                made.armor_class,
                made.max_hp,
                made.initiative,
                made.perception,
                made.investigation
            ),
            (
                Some(3),
                "Rogue",
                Some(14),
                Some(21),
                Some(3),
                Some(13),
                None
            )
        );
        assert_eq!(Form::of(&entry), form("Mira Vey", "3"));
        // The same note elsewhere in the campaign is not a member: the Party page reads only
        // its folder, and the encounters agree.
        for elsewhere in ["World/Mira Vey.md", "Retired/Characters/Mira Vey.md"] {
            let elsewhere = Entry::parse(elsewhere, &text).unwrap();
            assert_eq!(source(&elsewhere, None), None, "{}", elsewhere.path);
        }

        let with_words = text.replace("# Mira Vey", "# Mira Vey\n\nKeep these words.");
        let with_words = if with_words == text {
            format!("{text}\nKeep these words.\n")
        } else {
            with_words
        };
        let mut changed = form("Mira Vey", "4");
        changed.guest = false;
        changed.perception.clear();
        let after = edited_note(&with_words, &form("Mira Vey", "3"), &changed).unwrap();
        assert!(after.contains("Keep these words."), "{after}");
        let entry = Entry::parse(&path, &after).unwrap();
        assert_eq!(facts(&entry).unwrap().level, Some(4));
        assert_eq!(facts(&entry).unwrap().perception, None);
        assert_eq!(source(&entry, None), Some(Source::ByHand { guest: false }));
    }

    /// A note the DM filled in by hand: a subclass, a second class, a stat's `unit` and
    /// `includes`, comments in the properties and in the data.
    fn rich_note() -> String {
        let (_, text) = new_note(&form("Ana", "5")).unwrap();
        let rich = text
            .replacen("splat_name: Ana", "splat_name: Ana # her table name", 1)
            .replacen(
                "- name: Rogue\n>     level: 5\n",
                "- name: Rogue # the first class\n>     level: 3\n>     subclass: Thief\n>   - name: Wizard\n>     level: 2\n",
                1,
            )
            .replacen(
                "max_hp:\n>     value: 21\n",
                "max_hp:\n>     value: 21\n>     includes:\n>     - constitution\n",
                1,
            )
            .replacen(
                "passive_perception:\n>     value: 13\n",
                "passive_perception:\n>     value: 13 # with the feat\n>     unit: points\n",
                1,
            );
        let entry = Entry::parse("Characters/Ana.md", &rich).unwrap();
        assert_eq!(
            (
                class_rows(&entry),
                rich.matches(" # ").count(),
                rich.contains("includes") && rich.contains("unit: points")
            ),
            (2, 3, true),
            "the fixture holds what the form cannot show:\n{text}"
        );
        rich
    }

    /// Finding 1 of the review of PR 1110: Save changes only what the DM changed, each value in
    /// its place, and every other byte of the note stays. Two classes are shown and cannot
    /// change here.
    #[test]
    fn a_save_changes_only_what_the_dm_changed() {
        let rich = rich_note();
        let entry = Entry::parse("Characters/Ana.md", &rich).unwrap();
        assert_eq!(
            locked(&entry).as_deref(),
            Some("Ana has two classes. Edit them in the note.")
        );
        let saved = Form::of(&entry);
        assert_eq!(
            (saved.class.as_str(), saved.level.as_str()),
            ("Rogue / Wizard", "5")
        );
        // Guest only: one word of the note changes.
        let mut guest = saved.clone();
        guest.guest = false;
        assert_eq!(
            edited_note(&rich, &saved, &guest).as_deref(),
            Ok(rich.replacen("guest: true", "guest: false", 1).as_str()),
            "a Guest change keeps every other byte"
        );
        // A passive with its unit and comment: only its number changes.
        let mut passive = saved.clone();
        passive.perception = "15".into();
        assert_eq!(
            edited_note(&rich, &saved, &passive).as_deref(),
            Ok(rich.replacen("value: 13 #", "value: 15 #", 1).as_str())
        );
        // A passive the note does not have yet is added; one the DM cleared goes. The other
        // lines stay, in their order.
        let mut added = saved.clone();
        added.investigation = "12".into();
        added.insight.clear();
        let after = edited_note(&rich, &saved, &added).unwrap();
        let read = facts(&Entry::parse("Characters/Ana.md", &after).unwrap()).unwrap();
        assert_eq!((read.investigation, read.insight), (Some(12), None));
        let mut kept = after.lines();
        for line in rich
            .lines()
            .filter(|line| !line.contains("passive_insight"))
        {
            if line.trim_start_matches(['>', ' ']) == "value: 11" {
                continue;
            }
            assert!(
                kept.any(|l| l == line),
                "{line:?} stays in its place:\n{after}"
            );
        }
        // The class and level wait for the note.
        let mut class = saved.clone();
        class.level = "6".into();
        assert_eq!(
            edited_note(&rich, &saved, &class),
            Err("Ana has two classes. Edit them in the note.".to_owned())
        );
        // With one class, its name and level change in place; its subclass stays.
        let one = rich.replacen(">   - name: Wizard\n>     level: 2\n", "", 1);
        let entry = Entry::parse("Characters/Ana.md", &one).unwrap();
        assert_eq!(locked(&entry), None);
        let saved = Form::of(&entry);
        let mut level = saved.clone();
        level.level = "6".into();
        level.class = "Ranger".into();
        let after = edited_note(&one, &saved, &level).unwrap();
        assert_eq!(
            after,
            one.replacen("level: 5", "level: 6", 1)
                .replacen("level: 3\n", "level: 6\n", 1)
                .replacen("name: Rogue #", "name: Ranger #", 1),
            "the class row keeps its subclass and comment"
        );

        // Discard and Undo must protect the bytes Save replaces, even where the
        // outside change is invisible in the form.
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("Characters/Ana.md");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        let mut overwritten = Vec::new();
        for (field, typed, old, new) in [
            (Field::Level, "6", "level: 3", "level: 4"),
            (Field::Class, "", "subclass: Thief", "subclass: Scout"),
            (
                Field::Insight,
                "",
                "value: 11",
                "value: 11\n>     unit: points",
            ),
        ] {
            let outside = one.replacen(old, new, 1);
            assert_ne!(one, outside, "{field:?} has an outside edit");
            std::fs::write(&file, &one).unwrap();
            let mut party = ByHand::default();
            party.sync(Some((Uuid::new_v4(), root.path().to_path_buf())));
            party.select(entry.id);
            party.edit(field, typed);
            std::fs::write(&file, &outside).unwrap();
            party.discard();
            let ticket = party.discarded().unwrap().ticket_for_caller_test();
            party.undo_discard(ticket);
            assert_eq!(party.form.as_ref().unwrap().form.value(field), typed);
            party.save();
            if std::fs::read_to_string(&file).unwrap() != outside
                || !party.dirty()
                || party.form.as_ref().unwrap().error.is_none()
            {
                overwritten.push(field);
            }
        }
        assert!(overwritten.is_empty(), "lost conflict for {overwritten:?}");
    }

    #[test]
    fn the_form_names_its_first_wrong_value() {
        assert_eq!(form("", "3").problem().as_deref(), Some("Enter a name."));
        assert_eq!(
            form("A", "21").problem().as_deref(),
            Some("Level must be a whole number from 1 to 20.")
        );
        let mut no_ac = form("A", "2");
        no_ac.armor_class.clear();
        assert_eq!(no_ac.problem().as_deref(), Some("Enter armor class."));
        let mut bad = form("A", "2");
        bad.insight = "x".into();
        assert_eq!(
            bad.problem().as_deref(),
            Some("Passive insight must be a whole number from 1 to 50.")
        );
        let mut huge = form("A", "2");
        huge.max_hp = "99999999999999999999".into();
        assert_eq!(
            huge.problem().as_deref(),
            Some("Maximum HP must be a whole number from 1 to 9,999.")
        );
        huge.max_hp = "10000".into();
        assert_eq!(
            huge.problem().as_deref(),
            Some("Maximum HP must be a whole number from 1 to 9,999."),
            "the top limit"
        );
        assert_eq!(form("A", "2").problem(), None);
    }

    /// A note that does not parse, and two copies of one member, each stop only themselves and
    /// are named; the other members stay.
    #[test]
    fn a_wrong_note_stops_only_itself() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let (_, good) = new_note(&form("Ana", "2")).unwrap();
        let (_, copied) = new_note(&form("Bex", "2")).unwrap();
        std::fs::write(folder.join("Ana.md"), &good).unwrap();
        std::fs::write(folder.join("Bex.md"), &copied).unwrap();
        std::fs::write(folder.join("Bex (conflict).md"), &copied).unwrap();
        let broken = good.replace("level: 2", "level: two").replace(
            &Entry::parse("a.md", &good).unwrap().id.to_string(),
            &Uuid::new_v4().to_string(),
        );
        std::fs::write(folder.join("Cal.md"), broken).unwrap();
        // Readable, with hit points the form refuses: the reader keeps to the form's check.
        let (_, huge) = new_note(&form("Dee", "2")).unwrap();
        let huge = huge.replace("value: 21", "value: 1000000000000");
        std::fs::write(folder.join("Dee.md"), huge).unwrap();
        std::fs::write(folder.join("Notes.md"), "Not a character.\n").unwrap();
        let read = read(root.path());
        assert_eq!(
            read.members
                .iter()
                .map(|m| m.facts.name.as_str())
                .collect::<Vec<_>>(),
            ["Ana"],
            "only the readable member with one copy"
        );
        let mut faults: Vec<_> = read.faults.iter().map(|f| f.path.as_str()).collect();
        faults.sort();
        assert_eq!(
            faults,
            [
                "Characters/Bex (conflict).md",
                "Characters/Bex.md",
                "Characters/Cal.md",
                "Characters/Dee.md"
            ]
        );
        let dee = read.faults.iter().find(|f| f.path == "Characters/Dee.md");
        assert_eq!(
            dee.map(|f| f.reason.as_str()),
            Some("Maximum HP must be a whole number from 1 to 9,999."),
            "the reader names the value the form would refuse"
        );
    }

    /// Finding 5 of the review of PR 1110: Discard keeps the dropped values with `Undo
    /// discard`, one per form, until the next action on that form. A Discard of A leaves B's.
    #[test]
    fn discard_keeps_an_undo_for_its_own_form() {
        let root = tempfile::tempdir().unwrap();
        let mut party = ByHand::default();
        party.sync(Some((Uuid::new_v4(), root.path().to_path_buf())));
        for name in ["Ana", "Bex"] {
            party.add();
            for (field, words) in [
                (Field::Name, name),
                (Field::Level, "2"),
                (Field::ArmorClass, "15"),
                (Field::MaxHp, "18"),
            ] {
                party.edit(field, words);
            }
            party.save();
        }
        let id = |party: &ByHand, name: &str| {
            party
                .members()
                .iter()
                .find(|m| m.facts.name == name)
                .unwrap()
                .id
        };
        let (ana, bex) = (id(&party, "Ana"), id(&party, "Bex"));
        let level = |party: &ByHand| party.form.as_ref().unwrap().form.level.clone();
        // Discard B's typed level, then A's.
        party.select(bex);
        party.edit(Field::Level, "7");
        party.discard();
        assert_eq!(level(&party), "2");
        party.select(ana);
        party.edit(Field::Level, "5");
        party.edit(Field::MaxHp, "30");
        // The DM changed level and HP. A sync changed AC and the note's prose.
        let file = root.path().join("Characters/Ana.md");
        let outside = format!(
            "{}\nA promise to Bex.\n",
            std::fs::read_to_string(&file)
                .unwrap()
                .replace("value: 15", "value: 17")
        );
        std::fs::write(&file, &outside).unwrap();
        party.discard();
        assert_eq!(level(&party), "2", "Discard puts the saved values back");
        let ticket = party
            .discarded()
            .expect("A's Undo discard")
            .ticket_for_caller_test();
        let aside = root.path().join("aside");
        std::fs::rename(&file, &aside).unwrap();
        splat_campaign::file_batch::fail_read(Some(&file));
        party.undo_discard(ticket);
        splat_campaign::file_batch::fail_read(None);
        std::fs::rename(&aside, &file).unwrap();
        assert!(
            party.discarded().is_some()
                && matches!(&party.form.as_ref().unwrap().prompt, Prompt::Changed(why) if why.contains("Characters/Ana.md")),
            "an incomplete read names the character and keeps Undo discard"
        );
        party.undo_discard(party.discarded().unwrap().ticket_for_caller_test());
        let form = &party.form.as_ref().unwrap().form;
        assert_eq!(
            (form.level.as_str(), form.max_hp.as_str()),
            ("5", "30"),
            "Undo puts A's values back"
        );
        assert!(party.discarded().is_none(), "the Undo is used");
        assert_eq!(form.armor_class, "17", "Undo keeps the outside AC");
        party.save();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            outside
                .replace("level: 2", "level: 5")
                .replace("value: 18", "value: 30"),
            "Save writes only the two edits that Undo restored"
        );
        // The DM is still typing HP when a sync changes only the prose.
        party.edit(Field::MaxHp, "3x");
        let before = std::fs::read_to_string(&file).unwrap();
        let latest = format!("{before}\nBex was here.\n");
        std::fs::write(&file, &latest).unwrap();
        party.discard();
        party.undo_discard(party.discarded().unwrap().ticket_for_caller_test());
        let draft = party.form.as_ref().unwrap();
        assert_eq!(draft.form.max_hp, "3x");
        assert_eq!(draft.of.as_ref().unwrap().2, before);
        assert!(
            matches!(&draft.prompt, Prompt::Changed(words)
                if words.contains("Characters/Ana.md changed")
                    && words.contains("Maximum HP must be a whole number from 1 to 9,999.")
                    && words.contains("Discard and Undo discard")),
            "name the unfinished field and how to retry: {:?}",
            draft.prompt
        );
        party.edit(Field::MaxHp, "31");
        party.save();
        assert!(
            party.dirty(),
            "fixing the number alone cannot bypass the guard"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), latest);
        party.discard();
        party.undo_discard(party.discarded().unwrap().ticket_for_caller_test());
        party.save();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            latest.replace("value: 30", "value: 31"),
            "the retry keeps the outside prose"
        );
        // When both changed the same field, Undo must keep the original write guard.
        party.edit(Field::Level, "6");
        let conflict = std::fs::read_to_string(&file)
            .unwrap()
            .replace("level: 5", "level: 7");
        std::fs::write(&file, &conflict).unwrap();
        party.discard();
        assert_eq!(level(&party), "7");
        party.undo_discard(party.discarded().unwrap().ticket_for_caller_test());
        assert_eq!(level(&party), "6");
        party.save();
        assert!(party.dirty() && party.form.as_ref().unwrap().error.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), conflict);
        // B's result is still there, in B's form only.
        party.discard();
        party.select(bex);
        let ticket = party
            .discarded()
            .expect("A's Discard leaves B's Undo")
            .ticket_for_caller_test();
        // An edit of B's form is the next action on it: its Undo ends.
        party.edit(Field::Name, "Bex");
        assert!(party.discarded().is_none(), "an edit ends the form's Undo");
        party.undo_discard(ticket);
        assert_eq!(level(&party), "2", "a used ticket changes nothing");
        // The new character's form: Discard empties it and keeps an Undo; Cancel closes it.
        party.add();
        party.edit(Field::Name, "Cal");
        party.discard();
        let draft = party.form.as_ref().expect("the new form stays open");
        assert_eq!(draft.form.name, "");
        let ticket = party.discarded().unwrap().ticket_for_caller_test();
        party.undo_discard(ticket);
        assert_eq!(party.form.as_ref().unwrap().form.name, "Cal");
    }

    /// A save replaces the note only while it holds the bytes the form was opened from: an
    /// outside change stays, and the form keeps the DM's values with the reason.
    #[test]
    fn a_save_keeps_an_outside_change() {
        let root = tempfile::tempdir().unwrap();
        let mut party = ByHand::default();
        let campaign = Uuid::new_v4();
        let open = || Some((campaign, root.path().to_path_buf()));
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        party.sync(open());
        party.add();
        for (field, words) in [
            (Field::Name, "Ana"),
            (Field::Level, "2"),
            (Field::ArmorClass, "15"),
            (Field::MaxHp, "18"),
        ] {
            party.edit(field, words);
        }
        party.edit(Field::Level, "2x");
        party.recover(&mut drafts);
        drafts.restart();
        party = ByHand::default();
        party.sync(open());
        party.recover(&mut drafts);
        assert!(party.members().is_empty(), "no character created");
        assert_eq!(party.form.as_ref().unwrap().form.level, "2x");
        party.edit(Field::Level, "2");
        party.recover(&mut drafts);
        party.save();
        assert_eq!(party.form.as_ref().and_then(|d| d.error.clone()), None);
        let id = party.members()[0].id;
        drafts.restart();
        party = ByHand::default();
        party.sync(open());
        party.recover(&mut drafts);
        assert!(!party.dirty(), "a completed Save retired the older draft");
        assert_eq!(party.selected, Some(id));
        party.edit(Field::Level, "3");
        party.recover(&mut drafts);
        let file = root.path().join("Characters/Ana.md");
        let outside = format!(
            "{}\nWords from another program.\n",
            std::fs::read_to_string(&file).unwrap()
        );
        std::fs::write(&file, &outside).unwrap();
        drafts.restart();
        party = ByHand::default();
        party.sync(open());
        party.recover(&mut drafts);
        assert_eq!(party.selected, Some(id));
        party.save();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            outside,
            "the outside words stay"
        );
        let draft = party.form.as_ref().unwrap();
        assert!(draft.error.is_some(), "the save says why");
        assert_eq!(draft.form.level, "3", "the DM’s value stays");

        // Finding 4 of the review of PR 1110: an editor saved the note with `\r\n` line ends and
        // a byte-order mark. Splat reads it, and a save is not an outside change: it writes
        // the note with `\n` line ends.
        let windows = format!("\u{feff}{}", outside.replace('\n', "\r\n"));
        std::fs::write(&file, &windows).unwrap();
        party.discard();
        party.recover(&mut drafts);
        drafts.restart();
        party.recover(&mut drafts);
        assert!(!party.dirty(), "discard removed the recovered form");
        assert_eq!(party.members().len(), 1, "the note reads");
        party.edit(Field::Level, "3");
        party.save();
        assert_eq!(party.form.as_ref().and_then(|d| d.error.clone()), None);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            outside.replacen("level: 2", "level: 3", 2),
            "the save writes the change with \\n line ends"
        );

        // Finding 3: a sync conflict left a second copy while the form has changes. Save
        // refuses with the reason; the draft and both files stay until the DM keeps one.
        let saved = std::fs::read_to_string(&file).unwrap();
        let copy = root.path().join("Characters/Ana (conflict).md");
        std::fs::write(&copy, &saved).unwrap();
        party.edit(Field::Level, "4");
        party.save();
        let draft = party.form.as_ref();
        assert_eq!(
            (
                draft.and_then(|d| d.error.as_deref()),
                draft.map(|d| d.form.level.as_str())
            ),
            (
                Some("Two notes hold Ana. Keep one and delete the other, then save."),
                Some("4")
            ),
            "a disputed character is not written"
        );
        for path in [&file, &copy] {
            assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                saved,
                "both files stay"
            );
        }
        // With no single readable note, one press cannot discard without Undo.
        for fault in ["duplicate", "broken", "missing"] {
            match fault {
                "broken" => {
                    std::fs::remove_file(&copy).unwrap();
                    std::fs::write(&file, "---\nsplat_party: [\n").unwrap();
                }
                "missing" => std::fs::remove_file(&file).unwrap(),
                _ => {}
            }
            party.discard();
            assert_eq!(party.unsaved(), Some(FormOf::Member(id)), "{fault}");
            assert!(party.discarded().is_none());
            party.recover(&mut drafts);
            drafts.restart();
            party = ByHand::default();
            party.sync(open());
            party.recover(&mut drafts);
            let draft = party.form.as_ref().expect("the draft survives a restart");
            assert_eq!(draft.form.level, "4");
            assert_eq!(draft.of.as_ref().unwrap().2, saved);
        }
        assert!(!file.exists() && !copy.exists());
        std::fs::write(&file, &saved).unwrap();
        party.discard();
        assert!(!party.dirty());
        party.undo_discard(party.discarded().unwrap().ticket_for_caller_test());
        assert_eq!(party.form.as_ref().unwrap().form.level, "4");

        let warned = |party: &ByHand| {
            party
                .write_warning
                .as_deref()
                .is_some_and(|w| w.contains("did not confirm"))
        };
        splat_campaign::file_batch::fail_folder_sync(true);
        party.save();
        splat_campaign::file_batch::fail_folder_sync(false);
        let saved = warned(&party) && !party.dirty() && party.selected == Some(id);
        let bytes = std::fs::read(&file).unwrap();
        party.delete(id);
        let cleared = !warned(&party);
        let frame = crate::design::outcome::PaneFrame::new();
        let ticket = party
            .deleted(&frame)
            .next()
            .unwrap()
            .ticket_for_caller_test();
        splat_campaign::file_batch::fail_folder_sync(true);
        party.undo_delete(ticket);
        splat_campaign::file_batch::fail_folder_sync(false);
        assert!(
            saved
                && cleared
                && warned(&party)
                && party.deleted(&frame).next().is_none()
                && std::fs::read(&file).unwrap() == bytes,
            "Party keeps the saved member and reports the completed Undo"
        );
    }
}
