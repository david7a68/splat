//! Schema 2 campaign lists and encounter tables. Unknown text stays in the source.
use super::{
    Entry, Mapping, Value, formats,
    layout::{Cell, Document, Fault, Flag, FlagKind},
    patch_fields,
};
use uuid::Uuid;

/// One column of the table a list note owns: a group's Members or an encounter's Roster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Side,
    Count,
    Creature,
    Name,
    Changes,
    Note,
}

const GROUP_COLUMNS: &[Column] = &[
    Column::Count,
    Column::Creature,
    Column::Name,
    Column::Changes,
    Column::Note,
];
const ROSTER_COLUMNS: &[Column] = &[
    Column::Side,
    Column::Count,
    Column::Creature,
    Column::Name,
    Column::Changes,
    Column::Note,
];
impl Column {
    fn word(self) -> &'static str {
        match self {
            Self::Side => "Side",
            Self::Count => "Count",
            Self::Creature => "Creature",
            Self::Name => "Name",
            Self::Changes => "Changes",
            Self::Note => "Note",
        }
    }
}

/// The table a list note owns, read in a form the reader takes, with its columns: the one owner
/// of where each cell is, for the reader, the writer and every caller.
pub struct Owned {
    pub table: super::layout::Table,
    columns: &'static [Column],
}

impl Owned {
    /// The row's cell in `column`; none when the form has no such column or the row is short.
    pub fn cell<'r>(&self, row: &'r [Cell], column: Column) -> Option<&'r Cell> {
        row.get(self.columns.iter().position(|c| *c == column)?)
    }
    /// The row's words in `column`, empty when it has none.
    pub fn value<'r>(&self, row: &'r [Cell], column: Column) -> &'r str {
        self.cell(row, column)
            .map_or("", |cell| cell.value.as_str())
    }
    /// Whether the row has exactly one cell for each column.
    pub fn whole(&self, row: &[Cell]) -> bool {
        row.len() == self.columns.len()
    }
}

/// The header the writer writes: a group's Members (`group`) or an encounter's Roster.
pub fn owned_header(group: bool) -> Vec<&'static str> {
    let columns = if group { GROUP_COLUMNS } else { ROSTER_COLUMNS };
    columns.iter().map(|c| c.word()).collect()
}

/// The table a list note owns: a group's Members (`group`) or an encounter's Roster, with the
/// header the writer writes (`owned_header`). Any other header is not this table. A group's
/// Members may also stand outside its section.
pub fn owned_table(text: &str, group: bool) -> Option<Owned> {
    let columns = if group { GROUP_COLUMNS } else { ROSTER_COLUMNS };
    let headers: Vec<&str> = columns.iter().map(|c| c.word()).collect();
    table(text, member_section(group), &headers)
        .or_else(|| group.then(|| Document::new(text).table(&headers)).flatten())
        .map(|table| Owned { table, columns })
}

/// A Count cell, as Members and the Roster read it: empty is 1.
fn read_count(cell: &str) -> Result<u64, String> {
    let count = if cell.is_empty() {
        1
    } else {
        cell.parse::<u64>()
            .map_err(|_| "Count: use a positive integer")?
    };
    if !(1..=super::encounter_group::MAX_COUNT).contains(&count) {
        return Err("Count: use 1 to 100".into());
    }
    Ok(count)
}

/// A row as the writer writes it, in `owned_header` order.
fn owned_row(group: bool, lead: String, count: u64, rest: [String; 4]) -> String {
    let mut cells = vec![lead];
    if !group {
        cells.push(count.to_string());
    }
    cells.extend(rest);
    row(&cells)
}
const RULES: &[&str] = &["Rule", "Choice"];
const STATS: &[(&str, &str)] = &[
    ("HP", "max_hp"),
    ("AC", "armor_class"),
    ("Attack", "attack_bonus"),
    ("Damage", "damage_bonus"),
    ("Speed", "speed"),
    ("Initiative", "initiative_bonus"),
];

pub fn machine(text: &str, key: &str) -> Option<String> {
    text.split("%% splat ").skip(1).find_map(|comment| {
        comment
            .split_once("%%")?
            .0
            .split_whitespace()
            .find_map(|term| term.strip_prefix(&format!("{key}=")).map(str::to_owned))
    })
}
fn visible(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("%% splat ") {
        let Some(end) = rest[start + 9..].find("%%") else {
            break;
        };
        out.push_str(&rest[..start]);
        rest = &rest[start + 9 + end + 2..];
        if out.ends_with(char::is_whitespace) {
            rest = rest.trim_start();
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn map(items: &[(&str, Value)]) -> Value {
    Value::Mapping(
        items
            .iter()
            .map(|(k, v)| (Value::from(*k), v.clone()))
            .collect(),
    )
}
fn seq(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default()
}
fn words<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn unread_change(term: &str) -> Fault {
    let example = term.split_whitespace().next().and_then(|stat| {
        STATS
            .iter()
            .find(|(label, _)| label.eq_ignore_ascii_case(stat))
    });
    let repair = example.map_or_else(
        || "Write a change such as HP +5.".to_owned(),
        |(stat, _)| format!("Use a number, such as {stat} +5."),
    );
    Fault::new(
        format!("the change {} was not read.", super::formats::quoted(term)),
        repair,
    )
}

pub fn changes(text: &str, name: &str, note: &str) -> Result<Mapping, String> {
    read_changes(text, name, note).map_err(String::from)
}

/// `changes`, with the cause of a refusal apart from its help, for a row's flag.
fn read_changes(text: &str, name: &str, note: &str) -> Result<Mapping, Fault> {
    let mut out = Mapping::new();
    if !name.is_empty() {
        out.insert("name".into(), name.into());
    }
    if !note.is_empty() {
        out.insert("note".into(), note.into());
    }
    let (text, loot) = super::loot::split_changes(text);
    if let Some(loot) = loot {
        if loot.is_empty() {
            return Err("Changes: Loot needs what the creature carries".into());
        }
        out.insert("loot".into(), loot.into());
    }
    let mut conditions = Vec::new();
    for term in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if term.eq_ignore_ascii_case("loot") {
            return Err("Changes: Loot needs what the creature carries".into());
        }
        if term.to_ascii_lowercase().starts_with("start hp ") {
            return Err("Start HP is set on an encounter’s roster".into());
        }
        if let Some((stat, rest)) = term.split_once(' ') {
            if stat.eq_ignore_ascii_case("side") {
                if rest.trim().is_empty() || out.contains_key("side") {
                    return Err("Changes: invalid Side".into());
                }
                out.insert("side".into(), rest.trim().into());
                continue;
            }
            let (_, key) = STATS
                .iter()
                .find(|(label, _)| label.eq_ignore_ascii_case(stat))
                .ok_or_else(|| unread_change(term))?;
            let amount = if *key == "speed" {
                rest.trim()
                    .strip_suffix(" ft.")
                    .or_else(|| rest.trim().strip_suffix(" ft"))
                    .unwrap_or(rest.trim())
            } else {
                rest.trim()
            };
            let number: i64 = amount.parse().map_err(|_| unread_change(term))?;
            if out.contains_key(*key) {
                return Err(format!("Changes: duplicate {stat}").into());
            }
            out.insert(
                (*key).into(),
                map(&[(
                    if rest.trim().starts_with(['+', '-']) {
                        "add"
                    } else {
                        "set"
                    },
                    number.into(),
                )]),
            );
        } else if term.chars().all(|c| c.is_alphabetic() || c == '-') {
            conditions.push(Value::from(term));
        } else {
            return Err(unread_change(term));
        }
    }
    if !conditions.is_empty() {
        out.insert("conditions".into(), Value::Sequence(conditions));
    }
    super::overrides::Overrides::parse(&out)?;
    Ok(out)
}
pub fn show_changes(overrides: &Value) -> String {
    let mut terms = Vec::new();
    for (label, key) in STATS {
        if let Some(change) = overrides.get(*key) {
            if let Some(n) = change.get("add").and_then(Value::as_i64) {
                terms.push(format!(
                    "{label} {n:+}{}",
                    if *key == "speed" { " ft." } else { "" }
                ));
            }
            if let Some(n) = change.get("set").and_then(Value::as_i64) {
                terms.push(format!(
                    "{label} {n}{}",
                    if *key == "speed" { " ft." } else { "" }
                ));
            }
        }
    }
    if let Some(side) = overrides.get("side").and_then(Value::as_str) {
        terms.push(format!("Side {side}"));
    }
    terms.extend(super::overrides::condition_names(&overrides["conditions"]));
    // Last, because its words can hold commas.
    if let Some(loot) = overrides.get("loot").and_then(Value::as_str) {
        terms.push(format!("Loot {loot}"));
    }
    terms.join(", ")
}
fn reference(text: &str) -> Result<Value, String> {
    let raw = visible(text);
    if let Some((_, tail)) = raw.split_once("](splat:") {
        let key = tail.strip_suffix(')').ok_or("Creature: invalid link")?;
        if !super::resource_key(key) {
            return Err("Creature: invalid key".into());
        }
        if let Some(id) = machine(text, "id") {
            return Ok(map(&[("id", id.into()), ("link", raw.into())]));
        }
        return Ok(map(&[("key", key.into())]));
    }
    if raw.starts_with("[[") && raw.ends_with("]]") {
        let target = raw[2..raw.len() - 2].split('|').next().unwrap_or("");
        let id = machine(text, "id").or_else(|| {
            machine(text, "key")
                .is_none()
                .then(|| Uuid::parse_str(target).ok().map(|id| id.to_string()))
                .flatten()
        });
        let mut result = Mapping::new();
        if let Some(id) = id {
            result.insert("id".into(), id.into());
        }
        if let Some(key) = machine(text, "key") {
            result.insert("key".into(), key.into());
        }
        // A UUID-only wikilink is the readable spelling of an id-only reference.
        if Uuid::parse_str(target).is_err() || raw != format!("[[{target}]]") {
            result.insert("link".into(), raw.into());
        }
        return Ok(Value::Mapping(result));
    }
    let value = formats::model_reference(raw.clone().into());
    if value.is_mapping() {
        Ok(value)
    } else if !raw.is_empty() {
        Ok(map(&[("link", raw.into())]))
    } else {
        Err("Creature: enter a name or one link".into())
    }
}
fn show_reference(value: &Value) -> String {
    if let Some(link) = value.get("link").and_then(Value::as_str) {
        let backup = value
            .get("id")
            .and_then(Value::as_str)
            .map(|id| format!(" %% splat id={id} %%"))
            .unwrap_or_default();
        let key = value
            .get("key")
            .and_then(Value::as_str)
            .map(|key| format!(" %% splat key={key} %%"))
            .unwrap_or_default();
        return format!("{link}{backup}{key}");
    }
    if let Some(key) = value.get("key").and_then(Value::as_str) {
        return format!(
            "[{}](splat:{key})",
            key.rsplit('/').next().unwrap_or(key).replace('_', " ")
        );
    }
    format!("[[{}]]", words(value, "id"))
}
fn table(text: &str, section: &str, headers: &[&str]) -> Option<super::layout::Table> {
    Document::new(text)
        .section(section)
        .and_then(|s| s.table(headers))
}

/// The section of the table a list note owns: a group's Members (`group`) or an encounter's
/// Roster.
fn member_section(group: bool) -> &'static str {
    if group { "Members" } else { "Roster" }
}

fn model_key(group: bool) -> &'static str {
    if group {
        "splat_encounter_group"
    } else {
        "splat_encounter"
    }
}

/// A rejected table row stays visible without becoming a runnable member.
pub struct UnreadGroupMember {
    pub before: usize,
    pub creature: Option<Value>,
    pub label: String,
    pub name: String,
    pub count: Option<u64>,
    pub flag: Flag,
}

pub fn unread_group_members(text: &str, flags: &[Flag]) -> Vec<UnreadGroupMember> {
    let mut before = 0;
    let mut unread = Vec::new();
    if let Some(owned) = owned_table(text, true) {
        for row in &owned.table.rows {
            if let Some(flag) = flags.iter().find(|flag| {
                row.first().is_some_and(|c| c.line == flag.line)
                    && flag.kind != FlagKind::CreatureNotFound
            }) {
                let label = owned.value(row, Column::Creature);
                unread.push(UnreadGroupMember {
                    before,
                    creature: reference(label).ok(),
                    label: label.into(),
                    name: owned.value(row, Column::Name).to_owned(),
                    count: owned
                        .cell(row, Column::Count)
                        .and_then(|cell| read_count(&cell.value).ok()),
                    flag: flag.clone(),
                });
            } else {
                before += 1;
            }
        }
    }
    unread
}

/// The physical line of each member that reads, in the order of the group's `members`: a row of
/// the Members table that is not unread, or else an item of `members` in block-style front
/// matter. A member with no line of its own (flow-style front matter) is left out, so a caller
/// matches by index and finds no line for it.
pub fn group_member_lines(text: &str, flags: &[Flag]) -> Vec<usize> {
    if let Some(owned) = owned_table(text, true) {
        return owned
            .table
            .rows
            .iter()
            .filter_map(|row| row.first())
            .filter(|cell| {
                !flags
                    .iter()
                    .any(|flag| cell.line == flag.line && flag.kind != FlagKind::CreatureNotFound)
            })
            .map(|cell| cell.line)
            .collect();
    }
    front_matter_member_lines(text)
}

/// The items of `splat_encounter_group.members` in block-style front matter. The scan stops at
/// the closing fence, so body text that looks like a member is never counted.
fn front_matter_member_lines(text: &str) -> Vec<usize> {
    let mut lines = text.lines().enumerate();
    if lines
        .next()
        .is_none_or(|(_, line)| line.trim_end() != "---")
    {
        return Vec::new();
    }
    let (mut in_group, mut members, mut item) = (false, None::<usize>, None::<usize>);
    let mut found = Vec::new();
    for (index, line) in lines {
        if matches!(line.trim_end(), "---" | "...") {
            break;
        }
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let is_item = trimmed == "-" || trimmed.starts_with("- ");
        if indent == 0 && !is_item {
            in_group = trimmed.starts_with("splat_encounter_group:");
            (members, item) = (None, None);
            continue;
        }
        if !in_group {
            continue;
        }
        match members {
            Some(at) if indent > at || (indent == at && is_item) => {
                if is_item && *item.get_or_insert(indent) == indent {
                    found.push(index + 1);
                }
            }
            _ => {
                (members, item) = (None, None);
                if trimmed.starts_with("members:") {
                    members = Some(indent);
                }
            }
        }
    }
    found
}

fn only_references(raw: &str) -> Result<Vec<Value>, String> {
    let mut square = 0usize;
    let mut round = 0usize;
    let mut start = 0;
    let mut values = Vec::new();
    for (at, ch) in raw.char_indices() {
        match ch {
            '[' => square += 1,
            ']' => square = square.saturating_sub(1),
            '(' if square == 0 => round += 1,
            ')' if square == 0 => round = round.saturating_sub(1),
            ',' if square == 0 && round == 0 => {
                values.push(reference(raw[start..at].trim())?);
                start = at + 1;
            }
            _ => {}
        }
    }
    if square != 0 || round != 0 {
        return Err("Only: link not closed".into());
    }
    if !raw.trim().is_empty() {
        values.push(reference(raw[start..].trim())?);
    }
    Ok(values)
}

/// Read each Only line in the context of its package. A disabled task still reports a bad reference.
fn read_packages(text: &str, flags: &mut Vec<Flag>) -> Vec<Value> {
    enum PreviousTask {
        Missing,
        Disabled,
        Enabled(usize),
    }
    let mut previous = PreviousTask::Missing;
    let mut packages: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for cell in package_section_lines(text) {
        let mut flag = |message| flags.push(Flag::new(cell.line, message));
        match package_line(&cell.value) {
            PackageLine::Blank => {}
            PackageLine::Prose => previous = PreviousTask::Missing,
            PackageLine::Only(only) => {
                if matches!(previous, PreviousTask::Missing) {
                    flag("Only: needs a package task first.".into());
                    continue;
                }
                let entries = only_references(only.trim()).unwrap_or_else(|message| {
                    flag(message);
                    Vec::new()
                });
                if let PreviousTask::Enabled(at) = previous {
                    packages[at]["selection"] = map(&[
                        ("mode", "selected".into()),
                        ("entries", Value::Sequence(entries)),
                    ]);
                }
            }
            PackageLine::Item(item) => {
                previous = match package_value(item, &mut seen) {
                    Ok((true, value)) => {
                        packages.push(value);
                        PreviousTask::Enabled(packages.len() - 1)
                    }
                    Ok((false, _)) => PreviousTask::Disabled,
                    Err(message) => {
                        flag(message);
                        PreviousTask::Missing
                    }
                };
            }
        }
    }
    packages
}

fn package_value(
    item: &str,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<(bool, Value), String> {
    let TaskParts {
        enabled, name, id, ..
    } = listed_task(item, seen)?;
    let reference = if id.is_empty() {
        map(&[("link", name.into())])
    } else {
        map(&[("id", id.into())])
    };
    Ok((
        enabled,
        map(&[
            ("name", name.into()),
            ("package", reference),
            ("selection", map(&[("mode", "all".into())])),
        ]),
    ))
}

/// The same relations apply to a new encounter and a note with no sides.
pub fn default_sides() -> Mapping {
    let hostile = |target: &str| map(&[("hostile_to", Value::Sequence(vec![target.into()]))]);
    Mapping::from_iter([
        ("party".into(), hostile("enemies")),
        ("enemies".into(), hostile("party")),
    ])
}

fn with_limit_defaults(mut limits: Mapping) -> Value {
    limits.entry(Value::from("rounds")).or_insert(20.into());
    limits
        .entry(Value::from("resolution_events"))
        .or_insert(10000.into());
    limits.into()
}

fn encounter_defaults(model: &mut Mapping) {
    model
        .entry(Value::from("sides"))
        .or_insert_with(|| default_sides().into());
    model
        .entry(Value::from("assumptions"))
        .or_insert_with(|| Value::Sequence(Vec::new()));
    model
        .entry(Value::from("completion"))
        .or_insert_with(|| map(&[("mode", "manual".into())]));
}

pub fn read(text: &str, fields: &mut Mapping, flags: &mut Vec<Flag>) {
    let kind = fields
        .get("splat_kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if !["campaign", "encounter", "encounter_group"].contains(&kind.as_str()) {
        return;
    }
    let mut data = fields
        .remove("splat_list_data")
        .and_then(|v| v.as_mapping().cloned())
        .unwrap_or_default();
    if kind == "campaign" {
        for (flat, old) in [
            ("splat_run_folder", "splat_run_storage"),
            ("splat_session_folder", "splat_session_storage"),
        ] {
            if let Some(value) = fields.remove(flat) {
                fields.insert(old.into(), map(&[("directory", value)]));
            }
        }
        let packages = read_packages(text, flags);
        fields.insert("splat_packages".into(), Value::Sequence(packages));
        let mut choices = Mapping::new();
        if let Some(table) = table(text, "Rule choices", RULES) {
            for row in table.rows {
                let line = row.first().map_or(1, |c| c.line);
                let parsed = (|| {
                    if row.len() != 2 {
                        return Err(Flag::new(line, "Rule: missing or extra cells".into()));
                    }
                    let slot = rule_slot(&row[0].value, &row[1].value);
                    if !super::resource_key(&slot) {
                        return Err(Flag::new(line, "Rule not found; default used".into()));
                    }
                    let Some(id) =
                        machine(&row[1].value, "id").filter(|id| Uuid::parse_str(id).is_ok())
                    else {
                        return Err(Flag::of(
                            FlagKind::RuleChoiceId,
                            line,
                            "Rule choice id not found".into(),
                        ));
                    };
                    if choices.contains_key(slot.as_str()) {
                        return Err(Flag::new(line, "Duplicate rule choice".into()));
                    }
                    choices.insert(slot.into(), map(&[("id", id.into())]));
                    Ok(())
                })();
                if let Err(flag) = parsed {
                    flags.push(flag);
                }
            }
        }
        fields.insert("splat_rule_choices".into(), Value::Mapping(choices));
        for (key, value) in data {
            fields.entry(key).or_insert(value);
        }
        return;
    }
    let group = kind == "encounter_group";
    let key = model_key(group);
    let mut model = data
        .remove(key)
        .and_then(|v| v.as_mapping().cloned())
        .unwrap_or_default();
    if group {
        model.insert(
            "side".into(),
            fields
                .remove("splat_side")
                .unwrap_or_else(|| "enemies".into()),
        );
        let backup = model.remove("encounter_backup");
        if let Some(owner) = fields.remove("splat_encounter") {
            let mut owner = reference(owner.as_str().unwrap_or(""))
                .unwrap_or_else(|_| formats::model_reference(owner));
            if let Some(backup) = backup
                && let Some(owner) = owner.as_mapping_mut()
            {
                owner.entry(Value::from("id")).or_insert(backup);
            }
            model.insert("encounter".into(), owner);
        }
    } else {
        let mut limits = match model.remove("limits") {
            Some(Value::Mapping(limits)) => limits,
            None => Mapping::new(),
            Some(_) => {
                let line = text.lines().position(|line| line.contains("limits:"));
                flags.push(Flag::new(
                    line.map_or(1, |at| at + 1),
                    "Invalid encounter limits".into(),
                ));
                Mapping::new()
            }
        };
        if let Some(rounds) = fields.remove("splat_rounds") {
            limits.insert("rounds".into(), rounds);
        }
        model.insert("limits".into(), with_limit_defaults(limits));
        if let Some(value) = fields.remove("splat_sides") {
            let sides = if let Some(names) = value.as_sequence() {
                let saved = model
                    .remove("sides")
                    .and_then(|v| v.as_mapping().cloned())
                    .unwrap_or_default();
                let mut sides = Mapping::new();
                let defaults = super::sides::Sides::default();
                for name in names.iter().filter_map(Value::as_str) {
                    if let Some(data) = saved.get(name) {
                        sides.insert(name.into(), data.clone());
                    } else {
                        super::sides::include(&mut sides, name, &defaults);
                    }
                }
                Value::Mapping(sides)
            } else {
                value
            };
            model.insert("sides".into(), sides);
        }
        encounter_defaults(&mut model);
        former::read_sides(&mut model, flags);
    }
    let mut rows = Vec::new();
    let mut keys = std::collections::BTreeSet::new();
    let mut party_slots = std::collections::BTreeSet::new();
    if let Some(owned) = owned_table(text, group) {
        for (index, row) in owned.table.rows.iter().enumerate() {
            let parsed = (|| {
                if !owned.whole(row) {
                    return Err("Missing or extra cells".into());
                }
                let at = |column| owned.value(row, column);
                let line = row[0].line;
                let mut start_hp = None;
                let mut terms = Vec::new();
                let (stats, loot) = super::loot::split_changes(at(Column::Changes));
                for term in stats.split(',').map(str::trim) {
                    if !group && term.to_ascii_lowercase().starts_with("start hp ") {
                        let hp = term[9..]
                            .trim()
                            .parse::<i64>()
                            .ok()
                            .filter(|hp| *hp >= 0)
                            .ok_or_else(|| unread_change(term))?;
                        if start_hp.replace(hp).is_some() {
                            return Err("Changes: duplicate Start HP".into());
                        }
                    } else {
                        terms.push(term);
                    }
                }
                let mut text = terms.join(", ");
                if let Some(loot) = loot {
                    text.push_str(&format!(", Loot {loot}"));
                }
                let mut overrides =
                    read_changes(&text, at(Column::Name), &visible(at(Column::Note)))?;
                // A Roster without the Count column counts each row once.
                let count = read_count(at(Column::Count))?;
                if group {
                    let creature = reference(at(Column::Creature))?;
                    if let Some(extra) = model
                        .get("members_data")
                        .and_then(|v| v.get(index))
                        .and_then(Value::as_mapping)
                    {
                        for (key, value) in extra {
                            overrides.entry(key.clone()).or_insert(value.clone());
                        }
                    }
                    let mut member = map(&[("creature", creature), ("count", count.into())]);
                    if !overrides.is_empty() {
                        member["overrides"] = overrides.into();
                    }
                    Ok(member)
                } else {
                    let original_slot = machine(at(Column::Note), "slot")
                        .unwrap_or_else(|| format!("actor_line_{line}"));
                    let mut slot = original_slot.clone();
                    let mut suffix = 1;
                    while !keys.insert(slot.clone()) {
                        slot = format!("actor_line_{line}_{suffix}");
                        suffix += 1;
                    }
                    let mut extra = model
                        .get("slots")
                        .and_then(|v| v.get(original_slot.as_str()))
                        .and_then(Value::as_mapping)
                        .cloned()
                        .unwrap_or_default();
                    if let Some(party) = extra.get("party_slot").and_then(Value::as_str)
                        && !party_slots.insert(party.to_owned())
                    {
                        return Err("This party member is already in the roster".into());
                    }
                    if slot != original_slot {
                        extra.clear();
                    }
                    if at(Column::Creature).is_empty() && extra.contains_key("party_slot") {
                        extra.remove("creature");
                    } else {
                        extra.insert("creature".into(), reference(at(Column::Creature))?);
                    }
                    // A count of 1 is the slot's own; the model writes only another.
                    extra.remove("count");
                    if count != 1 {
                        extra.insert("count".into(), count.into());
                    }
                    let mut side = at(Column::Side).to_owned();
                    let explicit_role = side.ends_with(" (player)") || side.ends_with(" (GM)");
                    let role = if side.ends_with(" (player)") {
                        side.truncate(side.len() - 9);
                        "player"
                    } else if side.ends_with(" (GM)") {
                        side.truncate(side.len() - 5);
                        "gm"
                    } else if side.eq_ignore_ascii_case("party") {
                        "player"
                    } else {
                        "gm"
                    };
                    let side = model
                        .get("sides")
                        .and_then(Value::as_mapping)
                        .and_then(|sides| {
                            sides
                                .keys()
                                .filter_map(Value::as_str)
                                .find(|key| key.eq_ignore_ascii_case(&side))
                        })
                        .unwrap_or(&side)
                        .to_owned();
                    if side.is_empty() {
                        return Err("Side not set".into());
                    }
                    if let Some(hp) = start_hp {
                        let initial = extra
                            .entry(Value::from("initial"))
                            .or_insert_with(|| map(&[]));
                        initial
                            .as_mapping_mut()
                            .ok_or("Invalid starting values")?
                            .insert("hp".into(), hp.into());
                    }
                    extra.insert("key".into(), slot.into());
                    extra.insert("side".into(), side.into());
                    let controller = extra
                        .entry(Value::from("controller"))
                        .or_insert_with(|| map(&[("kind", "manual".into()), ("role", role.into())]))
                        .as_mapping_mut()
                        .ok_or("Invalid controller")?;
                    if explicit_role {
                        controller.insert("role".into(), role.into());
                    }
                    let mut merged = extra
                        .remove("overrides")
                        .and_then(|v| v.as_mapping().cloned())
                        .unwrap_or_default();
                    merged.extend(overrides);
                    extra.insert("overrides".into(), merged.into());
                    Ok(extra.into())
                }
            })();
            match parsed {
                Ok(value) => rows.push(value),
                Err(fault) => flags.push(Flag::fault(
                    FlagKind::Plain,
                    row.first().map_or(1, |c| c.line),
                    fault,
                )),
            }
        }
    } else if !group && former::holds(text) {
        flags.push(former::flag());
    } else {
        flags.push(Flag::new(1, "Member table not found".into()));
    }
    model.remove("slots");
    model.remove("members_data");
    model.insert(
        if group { "members" } else { "roster" }.into(),
        Value::Sequence(rows),
    );
    fields.insert(key.into(), model.into());
}
fn cell(value: &str) -> String {
    value
        .replace("\\|", "|")
        .replace('|', "\\|")
        .replace(['\n', '\r'], " ")
}
fn row(values: &[String]) -> String {
    format!(
        "| {} |\n",
        values
            .iter()
            .map(|value| cell(value))
            .collect::<Vec<_>>()
            .join(" | ")
    )
}
fn header(headers: &[&str]) -> String {
    format!(
        "\n{}{}",
        row(&headers.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        row(&headers.iter().map(|_| "---".into()).collect::<Vec<_>>())
    )
}
fn rule_slot(label: &str, choice: &str) -> String {
    machine(choice, "rule").unwrap_or_else(|| {
        if label.eq_ignore_ascii_case("Combat initiative") {
            "dnd2024:rules/combat_initiative".into()
        } else {
            label.into()
        }
    })
}

fn choice_name(choice: &Value) -> &str {
    choice
        .get("link")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && Uuid::parse_str(name).is_err())
        .unwrap_or("Campaign initiative")
}

fn only_line(package: &Value) -> String {
    if words(&package["selection"], "mode") != "selected" {
        return String::new();
    }
    let entries = seq(&package["selection"], "entries");
    let links = entries.iter().map(show_reference).collect::<Vec<_>>();
    format!("  - Only: {}\n", links.join(", "))
}

fn package_markdown(package: &Value) -> Result<String, String> {
    let id = words(&package["package"], "id");
    if id.is_empty() {
        return Err("Package needs an id".into());
    }
    let name = package.get("name").and_then(Value::as_str).unwrap_or(id);
    Ok(format!(
        "- [x] {} ^{id}\n{}",
        cell(name),
        only_line(package)
    ))
}

/// Generate just the owned list/table and flat fields; all other machine values stay at the end.
type Rendered = (Vec<(&'static str, Option<Value>)>, String, Mapping);
fn render(fields: &Mapping) -> Result<Rendered, String> {
    let kind = fields
        .get("splat_kind")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut front = Vec::new();
    let mut body = String::new();
    let mut data = Mapping::new();
    if kind == "campaign" {
        body.push_str("\n## Packages\n\n");
        for package in fields
            .get("splat_packages")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
        {
            body.push_str(&package_markdown(package)?);
        }
        front.push(("splat_packages", None));
        body.push_str("\n## Rule choices\n");
        body.push_str(&header(RULES));
        if let Some(choices) = fields.get("splat_rule_choices").and_then(Value::as_mapping) {
            for (slot, choice) in choices {
                let slot = slot.as_str().ok_or("Rule slot must be text")?;
                let id = words(choice, "id");
                if id.is_empty() {
                    return Err("Rule choice needs an id".into());
                }
                body.push_str(&row(&[
                    cell(if slot == "dnd2024:rules/combat_initiative" {
                        "Combat initiative"
                    } else {
                        slot
                    }),
                    format!("{} %% splat rule={slot} id={id} %%", choice_name(choice)),
                ]));
            }
        }
        front.push(("splat_rule_choices", None));
        for (old, flat) in [
            ("splat_run_storage", "splat_run_folder"),
            ("splat_session_storage", "splat_session_folder"),
        ] {
            if let Some(value) = fields.get(old) {
                if value.as_mapping().is_none_or(|m| m.len() != 1)
                    || value.get("directory").and_then(Value::as_str).is_none()
                {
                    return Err(format!("{old} needs review"));
                }
                front.push((old, None));
                front.push((flat, Some(value["directory"].clone())));
            }
        }
        return Ok((front, body, data));
    }
    let group = kind == "encounter_group";
    let key = model_key(group);
    let mut model = fields
        .get(key)
        .and_then(Value::as_mapping)
        .cloned()
        .ok_or("Missing encounter model")?;
    let members = model
        .remove(if group { "members" } else { "roster" })
        .unwrap_or_else(|| Value::Sequence(Vec::new()));
    front.push((key, None));
    if group {
        front.push(("splat_side", model.remove("side")));
        let owner = model.remove("encounter");
        let flat = owner.as_ref().map(|owner| {
            if let Some(link) = owner.get("link").and_then(Value::as_str) {
                if let Some(id) = owner.get("id") {
                    model.insert("encounter_backup".into(), id.clone());
                }
                Value::from(link)
            } else {
                formats::flat_reference(owner)
            }
        });
        front.push(("splat_encounter", flat));
    }
    body.push_str(&format!("\n## {}\n", member_section(group)));
    body.push_str(&header(&owned_header(group)));
    let mut slots = Mapping::new();
    let mut members_data = Vec::new();
    for member in members.as_sequence().into_iter().flatten() {
        let overrides = member
            .get("overrides")
            .cloned()
            .unwrap_or_else(|| Value::Mapping(Mapping::new()));
        let mut overrides_left = overrides.as_mapping().cloned().ok_or("Invalid overrides")?;
        for (_, key) in STATS {
            overrides_left.remove(*key);
        }
        for key in ["name", "note", "conditions", "side", "loot"] {
            overrides_left.remove(key);
        }
        members_data.push(Value::Mapping(overrides_left.clone()));
        let mut stat_changes = overrides.clone();
        if let Some(changes) = stat_changes.as_mapping_mut() {
            changes.remove("loot");
        }
        let mut shown_changes = show_changes(&stat_changes);
        if !group
            && let Some(hp) = member
                .get("initial")
                .and_then(|initial| initial.get("hp"))
                .and_then(Value::as_i64)
        {
            if !shown_changes.is_empty() {
                shown_changes.push_str(", ");
            }
            shown_changes.push_str(&format!("Start HP {hp}"));
        }
        // Loot is last, because its words can hold commas.
        if let Some(loot) = overrides.get("loot").and_then(Value::as_str) {
            if !shown_changes.is_empty() {
                shown_changes.push_str(", ");
            }
            shown_changes.push_str(&format!("Loot {loot}"));
        }
        let mut note = cell(words(&overrides, "note"));
        let count = member.get("count").and_then(Value::as_u64).unwrap_or(1);
        let first = if group {
            count.to_string()
        } else {
            let key = words(member, "key");
            note.push_str(&format!(" %% splat slot={key} %%"));
            let mut extra = member.as_mapping().cloned().ok_or("Invalid roster slot")?;
            for key in ["key", "creature", "side", "count", "overrides"] {
                extra.remove(key);
            }
            if !overrides_left.is_empty() {
                extra.insert("overrides".into(), overrides_left.into());
            }
            let side = words(member, "side");
            let default_role = if side == "party" { "player" } else { "gm" };
            let role = words(&member["controller"], "role");
            if words(&member["controller"], "kind") == "manual"
                && member["controller"]
                    .as_mapping()
                    .is_some_and(|m| m.len() == 2)
            {
                extra.remove("controller");
            }
            if let Some(initial) = extra.get_mut("initial").and_then(Value::as_mapping_mut) {
                initial.remove("hp");
                if initial.is_empty() {
                    extra.remove("initial");
                }
            }
            if !extra.is_empty() {
                slots.insert(key.into(), extra.into());
            }
            if ["player", "gm"].contains(&role) && role != default_role {
                format!(
                    "{side} ({})",
                    if role == "player" { "player" } else { "GM" }
                )
            } else {
                side.to_owned()
            }
        };
        body.push_str(&owned_row(
            group,
            cell(&first),
            count,
            [
                if member.get("creature").is_none_or(Value::is_null) {
                    String::new()
                } else {
                    show_reference(&member["creature"])
                },
                cell(words(&overrides, "name")),
                shown_changes,
                note,
            ],
        ));
    }
    if group
        && members_data
            .iter()
            .any(|v| v.as_mapping().is_some_and(|m| !m.is_empty()))
    {
        model.insert("members_data".into(), members_data.into());
    }
    if !slots.is_empty() {
        model.insert("slots".into(), slots.into());
    }
    if !group {
        if let Some(limits) = model.get_mut("limits").and_then(Value::as_mapping_mut) {
            if let Some(rounds) = limits.remove("rounds") {
                front.push((
                    "splat_rounds",
                    (rounds.as_u64() != Some(20)).then_some(rounds),
                ));
            }
            if limits.get("resolution_events") == Some(&Value::from(10000)) {
                limits.remove("resolution_events");
            }
            if limits.is_empty() {
                model.remove("limits");
            }
        }
        // Defaults have no separate source in schema 2.
        if model.get("completion") == Some(&map(&[("mode", "manual".into())])) {
            model.remove("completion");
        }
        if model
            .get("assumptions")
            .and_then(Value::as_sequence)
            .is_some_and(Vec::is_empty)
        {
            model.remove("assumptions");
        }
        if model.get("sides") == Some(&Value::Mapping(default_sides())) {
            model.remove("sides");
            front.push(("splat_sides", None));
        } else if let Some(sides) = model.get("sides").and_then(Value::as_mapping) {
            front.push((
                "splat_sides",
                Some(Value::Sequence(sides.keys().cloned().collect())),
            ));
            model.insert("side_rules".into(), 1.into());
        }
    }
    if !model.is_empty() {
        data.insert(key.into(), model.into());
    }
    Ok((front, body, data))
}

pub(super) fn canonical(fields: &Mapping) -> Mapping {
    let mut fields = fields.clone();
    fields.remove("splat_schema");
    if let Some(model) = fields
        .get_mut("splat_encounter")
        .and_then(Value::as_mapping_mut)
    {
        encounter_defaults(model);
        model
            .entry(Value::from("roster"))
            .or_insert_with(|| Value::Sequence(Vec::new()));
        model
            .entry(Value::from("limits"))
            .or_insert_with(|| with_limit_defaults(Mapping::new()));
    }

    if let Some(members) = fields
        .get_mut("splat_encounter_group")
        .and_then(|v| v.get_mut("members"))
        .and_then(Value::as_sequence_mut)
    {
        for member in members {
            if let Some(member) = member.as_mapping_mut() {
                member.entry(Value::from("count")).or_insert(1.into());
            }
        }
    }
    if fields.get("splat_kind").and_then(Value::as_str) == Some("campaign")
        && let Some(packages) = fields
            .get_mut("splat_packages")
            .and_then(Value::as_sequence_mut)
    {
        for package in packages.iter_mut().filter_map(Value::as_mapping_mut) {
            package.remove("name");
        }
    }
    for key in ["splat_packages", "splat_rule_choices"] {
        if fields.get(key).is_some_and(|v| {
            v.as_sequence().is_some_and(Vec::is_empty)
                || v.as_mapping().is_some_and(Mapping::is_empty)
        }) {
            fields.remove(key);
        }
    }
    fn tidy(value: &mut Value) {
        match value {
            Value::Mapping(m) => {
                if m.contains_key("id") || m.contains_key("key") {
                    m.remove("link");
                }
                for v in m.values_mut() {
                    tidy(v);
                }
                for key in ["overrides", "initial"] {
                    if m.get(key)
                        .and_then(Value::as_mapping)
                        .is_some_and(Mapping::is_empty)
                    {
                        m.remove(key);
                    }
                }
            }
            Value::Sequence(a) => {
                for v in a {
                    tidy(v)
                }
            }
            _ => {}
        }
    }
    for v in fields.values_mut() {
        tidy(v);
    }
    fields
}

/// Write a list note. `entry` is the model of `fields` and `body`. The returned text, with its data
/// folded, must read back to the same model, or nothing is returned.
pub(super) fn write(entry: &Entry, fields: &Mapping, body: &str) -> Result<String, String> {
    let (changes, lists, data) = render(&entry.fields)?;
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut after = formats::note(fields, changes, body)?;
    after.push_str(&lists.replace('\n', newline));
    if !data.is_empty() {
        after.push_str(
            &format!(
                "\n## Splat data\n\n<!-- splat:yaml path=splat_list_data -->\n\n```yaml\n{}```\n",
                serde_yaml_ng::to_string(&data).map_err(|e| e.to_string())?
            )
            .replace('\n', newline),
        );
    }
    let after = formats::folded_data(&after);
    let checked = Entry::parse(&entry.path, &after)?;
    if canonical(&entry.fields) != canonical(&checked.fields) || !checked.flags.is_empty() {
        return Err("The written note does not read back to the same values.".into());
    }
    Ok(after)
}

pub fn patch(text: &str, changes: &[(&str, Option<Value>)]) -> Result<String, String> {
    patch_lists(text, changes, None)
}

/// Keep each existing choice on its task. Return the input indices in the order a reload
/// will see them, including newly ticked tasks and additions at the end.
pub fn patch_packages(
    text: &str,
    mut packages: Vec<Value>,
) -> Result<(String, Vec<usize>), String> {
    // A parsed UUID need not have the spelling the DM gave it.
    let spellings: std::collections::BTreeMap<_, _> = package_tasks(text)
        .into_iter()
        .filter_map(|task| Some((Uuid::parse_str(&task.id).ok()?, task.id)))
        .collect();
    for choice in &mut packages {
        if let Ok(id) = Uuid::parse_str(words(&choice["package"], "id"))
            && let Some(spelling) = spellings.get(&id)
        {
            choice["package"]["id"] = spelling.clone().into();
        }
    }
    let mut order: Vec<_> = (0..packages.len()).collect();
    let changes = [("splat_packages", Some(Value::Sequence(packages)))];
    let after = patch_lists(text, &changes, Some(&mut order))?;
    Ok((after, order))
}

fn patch_lists(
    text: &str,
    changes: &[(&str, Option<Value>)],
    mut package_order: Option<&mut [usize]>,
) -> Result<String, String> {
    let original = Entry::parse("note.md", text)?;
    let mut expected = (*original.fields).clone();
    for (key, value) in changes {
        if let Some(value) = value {
            expected.insert((*key).into(), value.clone());
        } else {
            expected.remove(*key);
        }
    }
    let mut after = text.to_owned();
    for (key, value) in changes {
        let needs_slot_keys = *key == "splat_encounter"
            && owned_table(text, false).is_some_and(|owned| {
                owned
                    .table
                    .rows
                    .iter()
                    .zip(seq(&original.fields["splat_encounter"], "roster"))
                    .any(|(row, slot)| {
                        machine(owned.value(row, Column::Note), "slot").as_deref()
                            != Some(words(&slot, "key"))
                            || (slot
                                .get("initial")
                                .and_then(|initial| initial.get("hp"))
                                .is_some()
                                && !owned
                                    .value(row, Column::Changes)
                                    .to_ascii_lowercase()
                                    .contains("start hp "))
                    })
            });
        if original.fields.get(*key) == value.as_ref() && !needs_slot_keys {
            continue;
        }
        if *key == "splat_packages" {
            let mut wanted: Vec<_> = value
                .as_ref()
                .and_then(Value::as_sequence)
                .into_iter()
                .flatten()
                .enumerate()
                .collect();
            let mut positions = vec![usize::MAX; wanted.len()];
            // read_packages emits one choice per enabled, readable task in file order.
            // Keep that pairing even when a name gains an id or occurs twice.
            let mut choices = original
                .fields
                .get("splat_packages")
                .and_then(Value::as_sequence)
                .into_iter()
                .flatten();
            // All ranges refer to the same reading. A prose line ending in a task's id
            // cannot supply its name or own its Only lines.
            let mut listed = std::collections::BTreeSet::new();
            let mut tasks: Vec<_> = task_lines(&after, |item| listed_task(item, &mut listed))
                .into_iter()
                .map(|task| {
                    let old = if task.enabled { choices.next() } else { None };
                    (task, old)
                })
                .collect();
            // An unchecked namesake must not take a choice from an existing task.
            tasks.sort_by_key(|(task, _)| (task.id.is_empty(), !task.enabled));
            let mut patches = Vec::new();
            for (task, old) in tasks {
                let selected = wanted
                    .iter()
                    .position(|(_, p)| {
                        if task.id.is_empty() {
                            words(p, "name") == task.name
                                || words(&p["package"], "link") == task.name
                        } else {
                            words(&p["package"], "id") == task.id
                        }
                    })
                    .map(|at| wanted.remove(at));
                if task.enabled != selected.is_some() {
                    let tick = if task.enabled { " " } else { "x" };
                    patches.push((task.tick..task.tick + 1, tick.to_owned()));
                }
                let Some((index, package)) = selected else {
                    continue;
                };
                positions[index] = task.tick;
                let id = words(&package["package"], "id");
                if task.id.is_empty() && !id.is_empty() {
                    let at = task.label.end;
                    patches.push((at..at, format!(" ^{id}")));
                }
                if let Some(name) = package.get("name").and_then(Value::as_str)
                    && let Some(old) = old
                    && old.get("name").and_then(Value::as_str) != Some(name)
                {
                    patches.push((task.label, name.to_owned()));
                }
                if old.and_then(|p| p.get("selection")) != package.get("selection")
                    && let Some((line, children)) = task.lines.split_first()
                {
                    let range = children.last().cloned().unwrap_or(line.end..line.end);
                    patches.push((range, only_line(package)));
                }
            }
            patches.sort_by_key(|(range, _)| range.start);
            for (range, value) in patches.into_iter().rev() {
                after.replace_range(range, &value);
            }
            for (_, package) in wanted {
                let task = package_markdown(package)?;
                let at = package_list_end(&after);
                after.insert_str(at, &task);
            }
            if let Some(order) = package_order.as_deref_mut()
                && let Some(packages) = expected.get_mut(*key).and_then(Value::as_sequence_mut)
            {
                order.sort_by_key(|&index| positions[index]);
                *packages = order
                    .iter()
                    .map(|&index| std::mem::take(&mut packages[index]))
                    .collect();
            }
        } else if ["splat_run_storage", "splat_session_storage"].contains(key) {
            after = patch_fields(
                &after,
                &[(
                    if *key == "splat_run_storage" {
                        "splat_run_folder"
                    } else {
                        "splat_session_folder"
                    },
                    value.as_ref().and_then(|v| v.get("directory")).cloned(),
                )],
            )?;
        } else if *key == "splat_rule_choices" {
            let wanted = value
                .as_ref()
                .and_then(Value::as_mapping)
                .cloned()
                .unwrap_or_default();
            let old = original
                .fields
                .get("splat_rule_choices")
                .and_then(Value::as_mapping)
                .cloned()
                .unwrap_or_default();
            let mut keys: std::collections::BTreeSet<String> = old
                .keys()
                .chain(wanted.keys())
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            for slot in std::mem::take(&mut keys) {
                if old.get(slot.as_str()) == wanted.get(slot.as_str()) {
                    continue;
                }
                let found = table(&after, "Rule choices", RULES).and_then(|t| {
                    t.rows.into_iter().find(|r| {
                        r.len() == 2
                            && (machine(&r[1].value, "rule").as_deref() == Some(slot.as_str())
                                || r[0].value == slot
                                || (r[0].value.eq_ignore_ascii_case("Combat initiative")
                                    && slot == "dnd2024:rules/combat_initiative"))
                    })
                });
                let replacement = wanted.get(slot.as_str()).map(|choice| {
                    format!(
                        "{} %% splat rule={slot} id={} %%",
                        choice_name(choice),
                        words(choice, "id")
                    )
                });
                match (found, replacement) {
                    (Some(row), Some(value)) => {
                        after = super::layout::replace_cell(
                            &after,
                            "Rule choices",
                            RULES,
                            &row[0].value,
                            1,
                            &value,
                        )?
                    }
                    (Some(row), None) => {
                        after.replace_range(row[0].line_range(&after), "");
                    }
                    (None, Some(value)) => {
                        if let Some(t) = table(&after, "Rule choices", RULES) {
                            let at = t.end(&after);
                            after.insert_str(at, &row(&[slot, value]));
                        } else {
                            after.push_str(&format!(
                                "\n## Rule choices\n{}{}",
                                header(RULES),
                                row(&[slot, value])
                            ));
                        }
                    }
                    _ => {}
                }
            }
        } else if ["splat_encounter_group", "splat_encounter"].contains(key) {
            let group = original.kind == "encounter_group";
            let (front, body, data) = render(&expected)?;
            let proposed = format!("# Note\n{body}");
            if !original.flags.is_empty() {
                return Err("Repair flagged table rows before saving this list.".into());
            }
            let old = owned_table(&after, group).ok_or("Member table not found")?;
            let next = owned_table(&proposed, group).ok_or("Member table not found")?;
            let members = if group { "members" } else { "roster" };
            let [old_model, new_model] = [&original.fields[*key], &expected[*key]].map(|model| {
                model
                    .get(members)
                    .and_then(Value::as_sequence)
                    .map_or(&[][..], Vec::as_slice)
            });
            let mut patches = Vec::new();
            for (index, (was, now)) in old.table.rows.iter().zip(&next.table.rows).enumerate() {
                if !old.whole(was) || !next.whole(now) {
                    return Err("Repair flagged table rows before saving".into());
                }
                let old_value = &old_model[index];
                let new_value = &new_model[index];
                let differs = |key: &str| old_value.get(key) != new_value.get(key);
                let changed = |column: Column| match column {
                    Column::Side => differs("side"),
                    Column::Count => differs("count"),
                    Column::Creature => {
                        clean_reference(old_value.get("creature"))
                            != clean_reference(new_value.get("creature"))
                    }
                    Column::Name => {
                        old_value.get("overrides").and_then(|v| v.get("name"))
                            != new_value.get("overrides").and_then(|v| v.get("name"))
                    }
                    Column::Changes => {
                        show_changes(&old_value["overrides"])
                            != show_changes(&new_value["overrides"])
                            || old_value.get("initial").and_then(|v| v.get("hp"))
                                != new_value.get("initial").and_then(|v| v.get("hp"))
                            || (!group
                                && new_value.get("initial").and_then(|v| v.get("hp")).is_some()
                                && !old
                                    .value(was, Column::Changes)
                                    .to_ascii_lowercase()
                                    .contains("start hp "))
                    }
                    Column::Note => {
                        old_value.get("overrides").and_then(|v| v.get("note"))
                            != new_value.get("overrides").and_then(|v| v.get("note"))
                            || differs("key")
                            || (!group
                                && machine(old.value(was, Column::Note), "slot").as_deref()
                                    != new_value.get("key").and_then(Value::as_str))
                    }
                };
                for (column, (a, b)) in old.columns.iter().zip(was.iter().zip(now)) {
                    if changed(*column) && a.value != b.value {
                        patches.push((a.range.clone(), cell(&b.value)));
                    }
                }
            }
            for row in old.table.rows.iter().skip(next.table.rows.len()) {
                patches.push((row[0].line_range(&after), String::new()));
            }
            if next.table.rows.len() > old.table.rows.len() {
                let at = old.table.end(&after);
                let mut addition = next
                    .table
                    .rows
                    .iter()
                    .skip(old.table.rows.len())
                    .map(|r| row(&r.iter().map(|c| c.value.clone()).collect::<Vec<_>>()))
                    .collect::<String>();
                if at > 0 && !after[..at].ends_with('\n') {
                    addition.insert(0, '\n');
                }
                patches.push((at..at, addition));
            }
            for (range, value) in patches.into_iter().rev() {
                after.replace_range(range, &value);
            }
            after = patch_fields(
                &after,
                &front
                    .into_iter()
                    .filter(|(key, _)| *key != model_key(group))
                    .collect::<Vec<_>>(),
            )?;
            after = patch_data(&after, &data)?;
        } else {
            after = patch_fields(&after, &[(*key, value.clone())])?;
        }
    }
    let checked = Entry::parse("note.md", &after)?;
    if canonical(&checked.fields) != canonical(&expected) {
        return Err("Edit changed another value. The file was kept.".into());
    }
    super::layout::replace_value(
        text,
        0..text.len(),
        &after,
        &["fields"],
        Value::Mapping(canonical(&expected)),
        |raw| {
            Ok(map(&[(
                "fields",
                Value::Mapping(canonical(&Entry::parse("note.md", raw)?.fields)),
            )]))
        },
    )
}
fn clean_reference(value: Option<&Value>) -> Option<Value> {
    value.map(|value| {
        let mut value = value.clone();
        if let Some(map) = value.as_mapping_mut()
            && (map.contains_key("id") || map.contains_key("key"))
        {
            map.remove("link");
        }
        value
    })
}
fn patch_data(text: &str, data: &Mapping) -> Result<String, String> {
    let mut existing = Mapping::new();
    super::markdown::read(text, &mut existing)?;
    if existing.get("splat_list_data").and_then(Value::as_mapping) == Some(data)
        || (data.is_empty() && !existing.contains_key("splat_list_data"))
    {
        return Ok(text.into());
    }
    let marker = "<!-- splat:yaml path=splat_list_data -->";
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let encoded = serde_yaml_ng::to_string(data)
        .map_err(|e| e.to_string())?
        .replace('\n', newline);
    if let Some(at) = text.find(marker) {
        let open = text[at..].find("```yaml").ok_or("Missing data fence")? + at;
        let start = text[open..].find('\n').ok_or("Missing data line")? + open + 1;
        let end = text[start..].find("```").ok_or("Missing data end")? + start;
        let folded = text[start..].starts_with('>');
        let end = if folded {
            text[..end].rfind('>').unwrap_or(end)
        } else {
            end
        };
        let encoded = if folded {
            encoded
                .lines()
                .map(|line| format!("> {line}{newline}"))
                .collect::<String>()
        } else {
            encoded
        };
        let mut after = text.to_owned();
        after.replace_range(start..end, &encoded);
        Ok(after)
    } else if data.is_empty() {
        Ok(text.into())
    } else {
        Ok(formats::folded_data(&format!(
            "{text}{newline}## Splat data{newline}{newline}{marker}{newline}{newline}```yaml{newline}{encoded}```{newline}"
        )))
    }
}

fn visible_target(raw: &str) -> &str {
    raw.split_once("](splat:")
        .and_then(|(_, tail)| tail.strip_suffix(')'))
        .unwrap_or(raw)
}

fn resolve_reference(reference: &Value, entries: &formats::Readable) -> Result<Uuid, String> {
    if let Some(link) = reference.get("link").and_then(Value::as_str)
        && let Ok(id) = entries.resolve(visible_target(&link.replace("\\|", "|")), |_| true)
    {
        return Ok(id);
    }
    let raw = reference
        .get("key")
        .or_else(|| reference.get("id"))
        .or_else(|| reference.get("link"))
        .and_then(Value::as_str)
        .ok_or("Creature reference not read")?;
    entries.resolve(raw, |_| true)
}

/// Save resolved cells with the catalogue's name, preserving all other cells and prose.
pub fn write_references<'a>(
    text: &str,
    entries: impl IntoIterator<Item = &'a Entry>,
) -> Result<String, String> {
    write_resolved(text, &formats::Readable::new(entries))
}

/// Save with a load's existing index, shared across the notes in a batch.
pub fn write_resolved(text: &str, entries: &formats::Readable) -> Result<String, String> {
    write_resolved_except(text, entries, &Default::default())
}

/// Leave the Only lines of unresolved name-only tasks exactly as the DM wrote them.
pub fn write_resolved_except(
    text: &str,
    entries: &formats::Readable,
    unresolved: &std::collections::BTreeSet<&str>,
) -> Result<String, String> {
    let entry = Entry::parse("note.md", text)?;
    let mut patches = Vec::new();
    if ["encounter", "encounter_group"].contains(&entry.kind.as_str()) {
        let group = entry.kind == "encounter_group";
        if let Some(owned) = owned_table(text, group) {
            for row in &owned.table.rows {
                let Some(cell) = owned
                    .cell(row, Column::Creature)
                    .filter(|cell| !cell.value.is_empty())
                else {
                    continue;
                };
                let reference = reference(&cell.value)?;
                let id = match resolve_reference(&reference, entries) {
                    Ok(id) => id,
                    Err(_) if reference.get("id").is_some() || reference.get("key").is_some() => {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let target = entries.entry(id).ok_or("Creature not found")?;
                let shown = if let Some(key) = &target.key {
                    // Keep a hand-written alias while refreshing its backup identity.
                    let visible = visible(&cell.value);
                    let label = visible
                        .strip_prefix('[')
                        .and_then(|link| link.split_once("](splat:"))
                        .map(|(label, _)| label)
                        .filter(|label| {
                            *label != key.rsplit('/').next().unwrap_or(key).replace('_', " ")
                        })
                        .unwrap_or(&target.name);
                    let backup = if reference.get("key").is_none() {
                        format!(" %% splat id={} %%", target.id)
                    } else {
                        String::new()
                    };
                    format!("[{label}](splat:{key}){backup}")
                } else {
                    format!(
                        "[[{}|{}]] %% splat id={} %%",
                        target.path.trim_end_matches(".md"),
                        target.name,
                        target.id
                    )
                };
                if cell.value != shown {
                    patches.push((cell.range.clone(), self::cell(&shown)));
                }
            }
        }
    }
    // Only: cells use the same catalogue labels as roster cells.
    if entry.kind == "campaign" {
        let preserved: std::collections::BTreeSet<_> = package_tasks(text)
            .into_iter()
            .filter(|task| !task.enabled || unresolved.contains(task.name.as_str()))
            .flat_map(|task| task.lines.into_iter().skip(1).map(|line| line.start))
            .collect();
        for cell in package_section_lines(text) {
            let PackageLine::Only(only) = package_line(&cell.value) else {
                continue;
            };
            let start = cell.range.start + cell.value.len() - only.len();
            let refs = only_references(only.trim())?;
            if preserved.contains(&cell.range.start) {
                continue;
            }
            let mut shown = Vec::new();
            for reference in refs {
                let target = resolve_reference(&reference, entries)
                    .ok()
                    .and_then(|id| entries.entry(id));
                shown.push(if let Some(target) = target {
                    let backup = reference
                        .get("id")
                        .map(|_| format!(" %% splat id={} %%", target.id))
                        .unwrap_or_default();
                    if let Some(key) = &target.key {
                        format!("[{}](splat:{key}){backup}", target.name)
                    } else {
                        format!(
                            "[[{}|{}]]{backup}",
                            target.path.trim_end_matches(".md"),
                            target.name
                        )
                    }
                } else {
                    show_reference(&reference)
                });
            }
            patches.push((
                start..start + only.trim_end().len(),
                format!(" {}", shown.join(", ")),
            ));
        }
    }
    patches.sort_by_key(|(range, _)| range.start);
    let mut after = text.to_owned();
    for (range, shown) in patches.into_iter().rev() {
        after.replace_range(range, &shown);
    }
    Ok(after)
}

/// Only these notes can have fields that depend on the rest of the folder.
pub(super) fn resolves_fields(entry: &Entry) -> bool {
    matches!(
        entry.kind.as_str(),
        "campaign" | "encounter" | "encounter_group"
    )
}

/// Resolve Obsidian links after all files have been read; no bytes are written.
/// `entries` is the load's one index of every note (`formats::Readable`): each link is one
/// lookup, so a load costs no read of every note per link.
pub fn resolve(entry: &mut Entry, entries: &formats::Readable, source: &str) {
    if entry
        .flags
        .iter()
        .any(|flag| flag.kind == FlagKind::CreatureNotFound)
    {
        entry
            .flags
            .retain(|flag| flag.kind != FlagKind::CreatureNotFound);
    }
    fn visit(value: &mut Value, entries: &formats::Readable, kind: Option<&str>) {
        match value {
            Value::Mapping(m) => {
                if let Some(raw) = m
                    .get("link")
                    .and_then(Value::as_str)
                    .map(|raw| raw.replace("\\|", "|"))
                    && let Ok(id) = entries.resolve(visible_target(&raw), |entry| match kind {
                        Some("encounter") => entry.kind == "encounter",
                        Some("creature") => ["creature", "world"].contains(&entry.kind.as_str()),
                        Some("package") => entry.kind == "package",
                        _ => true,
                    })
                {
                    if m.contains_key("id") {
                        m.remove("key");
                        m.insert("id".into(), id.to_string().into());
                    } else if let Some(key) = entries.entry(id).and_then(|entry| entry.key.as_ref())
                    {
                        m.remove("link");
                        m.insert("key".into(), key.clone().into());
                    } else {
                        m.remove("key");
                        m.insert("id".into(), id.to_string().into());
                    }
                }
                for (key, value) in m.iter_mut() {
                    let kind = key
                        .as_str()
                        .filter(|key| ["encounter", "creature", "package"].contains(key));
                    visit(value, entries, kind);
                }
            }
            Value::Sequence(a) => {
                for value in a {
                    visit(value, entries, None)
                }
            }
            _ => {}
        }
    }
    if ["encounter", "encounter_group"].contains(&entry.kind.as_str()) {
        let group = entry.kind == "encounter_group";
        if let Some(owned) = owned_table(source, group) {
            for row in &owned.table.rows {
                if let Some(cell) = owned.cell(row, Column::Creature)
                    && let Ok(reference) = reference(&cell.value)
                    && reference.get("id").is_none()
                    && reference.get("key").is_none()
                    && let Some(raw) = reference.get("link").and_then(Value::as_str)
                    && entries.resolve(raw, |_| true).is_err()
                    && !entry.flags.iter().any(|flag| flag.line == cell.line)
                {
                    entry.flags.push(Flag::of(
                        FlagKind::CreatureNotFound,
                        cell.line,
                        format!("Creature {raw} not found or ambiguous"),
                    ));
                }
            }
        }
    }
    if entry.kind == "campaign" {
        entry.flags.retain(|flag| flag.kind != FlagKind::RuleChoice);
        if let Some(table) = table(&entry.body, "Rule choices", RULES) {
            let rule = |entry: &Entry| entry.kind == "rule";
            let mut seen = std::collections::BTreeSet::new();
            for row in table.rows.into_iter().filter(|row| row.len() == 2) {
                let slot = rule_slot(&row[0].value, &row[1].value);
                if !super::resource_key(&slot) || !seen.insert(slot.clone()) {
                    continue;
                }
                let line = row[1].line + entry.body_line.saturating_sub(1);
                entry
                    .flags
                    .retain(|flag| flag.line != line || flag.kind != FlagKind::RuleChoiceId);
                let visible = row[1].value.split("%%").next().unwrap_or("").trim();
                let resolved = if Uuid::parse_str(visible).is_ok() {
                    Err("Use a rule name".into())
                } else {
                    entries.resolve(visible, rule)
                }
                .or_else(|error| {
                    machine(&row[1].value, "id")
                        .and_then(|id| Uuid::parse_str(&id).ok())
                        .filter(|id| entries.entry(*id).is_some_and(rule))
                        .ok_or(error)
                });
                if let Some(choices) = entry
                    .fields
                    .get_mut("splat_rule_choices")
                    .and_then(Value::as_mapping_mut)
                {
                    match resolved {
                        Ok(id) => {
                            choices.insert(slot.into(), map(&[("id", id.to_string().into())]));
                        }
                        Err(_) => {
                            choices.remove(slot.as_str());
                            let same_name = entries
                                .named(visible, rule)
                                .iter()
                                .filter(|rule| rule.name.eq_ignore_ascii_case(visible))
                                .count();
                            let message = if same_name > 1 {
                                format!(
                                    "{} choice “{visible}” matches {same_name} rules. Use a link to one of them.",
                                    row[0].value
                                )
                            } else {
                                format!(
                                    "{} choice “{visible}” is not a rule. {}",
                                    row[0].value,
                                    if slot == "dnd2024:rules/combat_initiative" {
                                        "Splat uses the D&D default (groups of identical NPCs) until you fix it."
                                    } else {
                                        "Splat uses the default until you fix it."
                                    }
                                )
                            };
                            entry
                                .flags
                                .push(Flag::of(FlagKind::RuleChoice, line, message));
                        }
                    }
                }
            }
        }
    }
    if resolves_fields(entry) {
        for value in entry.fields.values_mut() {
            visit(value, entries, None);
        }
    }
}

fn owned_ranges(body: &str, group: bool) -> Vec<std::ops::Range<usize>> {
    let section = member_section(group);
    let mut ranges = Vec::new();
    if let Some(Owned { table, .. }) = owned_table(body, group) {
        let start = table.header[0].line_range(body).start;
        let end = table.end(body);
        let heading = format!("## {section}");
        let start = body[..start]
            .rfind(&heading)
            .filter(|at| body[*at + heading.len()..start].trim().is_empty())
            .unwrap_or(start);
        ranges.push(start..end);
    }
    if let Some(at) = body.find("<!-- splat:yaml path=splat_list_data -->") {
        let start = body[..at]
            .rfind("## Splat data")
            .filter(|n| body[*n + "## Splat data".len()..at].trim().is_empty())
            .unwrap_or(at);
        if let Some(open) = body[at..].find("```yaml").map(|n| at + n + 7)
            && let Some(end) = body[open..].find("```").map(|n| open + n + 3)
        {
            ranges.push(start..end);
        }
    }
    ranges.sort_by_key(|r| r.start);
    ranges
}

/// Notes forms show the DM's prose; the owned table stays in its original bytes.
/// The note line of the first row of a group's Members or an encounter's Roster, the table the
/// reader reads, whose Creature cell links `target` as the reader reads that cell. Prose that
/// only mentions an id, and any other table, is not a member.
pub fn row_linking(entry: &Entry, target: &super::Reference) -> Option<usize> {
    let group = match entry.kind.as_str() {
        "encounter_group" => true,
        "encounter" => false,
        _ => return None,
    };
    let owned = owned_table(&entry.body, group)?;
    owned.table.rows.iter().find_map(|row| {
        let cell = owned.cell(row, Column::Creature)?;
        let Ok(Value::Mapping(found)) = reference(&cell.value) else {
            return None;
        };
        let field = |name: &str| found.get(name).and_then(Value::as_str);
        let links = match target {
            super::Reference::Id(id) => {
                field("id").and_then(|raw| Uuid::parse_str(raw).ok()) == Some(*id)
            }
            super::Reference::Key(key) => field("key") == Some(key.as_str()),
        };
        links.then(|| cell.line + entry.body_line.saturating_sub(1))
    })
}

pub fn prose(entry: &Entry) -> String {
    if !["encounter_group", "encounter"].contains(&entry.kind.as_str()) {
        return entry.body.trim().into();
    }
    let mut body = entry.body.to_string();
    for range in owned_ranges(&body, entry.kind == "encounter_group")
        .into_iter()
        .rev()
    {
        body.replace_range(range, "");
    }
    body.trim().into()
}
pub fn with_prose(text: &str, notes: &str) -> Result<String, String> {
    let entry = Entry::parse("note.md", text)?;
    let normalized = text.replace("\r\n", "\n");
    let rest = normalized
        .strip_prefix('\u{feff}')
        .unwrap_or(&normalized)
        .strip_prefix("---\n")
        .ok_or("Missing properties")?;
    let body_at =
        normalized.len() - rest.len() + rest.find("\n---\n").ok_or("Missing property end")? + 5;
    let body = &normalized[body_at..];
    let owned = owned_ranges(body, entry.kind == "encounter_group")
        .into_iter()
        .map(|r| body[r].to_owned())
        .collect::<Vec<_>>()
        .join("\n\n");
    let after = format!("{}\n{}\n\n{}", &normalized[..body_at], notes.trim(), owned);
    Ok(if text.contains("\r\n") {
        after.replace('\n', "\r\n")
    } else {
        after
    })
}

/// One line of the package list, as the reader reads it.
pub enum PackageLine<'a> {
    /// An indented `- Only: …` line: the references of the task above it.
    Only(&'a str),
    /// An empty line or a `%% … %%` comment: it neither ends nor starts a task.
    Blank,
    /// A list item (its text from the list mark on): a task when its checkbox reads.
    Item(&'a str),
    /// Anything else: it ends the task above it.
    Prose,
}

/// How the reader reads one line of the package list.
pub fn package_line(raw: &str) -> PackageLine<'_> {
    let trimmed = raw.trim_start();
    let listed = ["- ", "* ", "+ "]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix));
    if raw.len() != trimmed.len()
        && listed
        && let Some(only) = trimmed.get(2..).and_then(|s| s.strip_prefix("Only:"))
    {
        return PackageLine::Only(only);
    }
    if trimmed.is_empty() || (trimmed.starts_with("%%") && trimmed.ends_with("%%")) {
        PackageLine::Blank
    } else if listed {
        PackageLine::Item(trimmed)
    } else {
        PackageLine::Prose
    }
}

/// The task's editable parts, relative to the list mark.
struct TaskParts<'a> {
    enabled: bool,
    name: &'a str,
    id: &'a str,
    name_at: usize,
}

fn task_parts(item: &str) -> Result<TaskParts<'_>, String> {
    let enabled = match item.get(2..5) {
        Some("[x]" | "[X]") => true,
        Some("[ ]") => false,
        _ => return Err("Package task not read".to_owned()),
    };
    let tail = item
        .get(5..)
        .filter(|s| s.starts_with(char::is_whitespace))
        .ok_or("Package name not found")?;
    let (name, id) = tail.rsplit_once(" ^").unwrap_or((tail, ""));
    let name = name.trim();
    if name.is_empty() {
        return Err("Package name not found".into());
    }
    Ok(TaskParts {
        enabled,
        name,
        id,
        name_at: item.len() - tail.trim_start().len(),
    })
}

fn listed_task<'a>(
    item: &'a str,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<TaskParts<'a>, String> {
    let task = task_parts(item)?;
    let id = task.id;
    if !id.is_empty() {
        Uuid::parse_str(id).map_err(|_| "Package id not found")?;
        if !seen.insert(id.to_owned()) {
            return Err("Duplicate package".into());
        }
    }
    Ok(task)
}

/// A list item's checkbox, name and id (empty when none), as the reader splits it.
pub fn package_task(item: &str) -> Result<(bool, &str, &str), String> {
    let task = task_parts(item)?;
    Ok((task.enabled, task.name, task.id))
}

/// One task of the package list and the exact lines that belong to it: its task line and the
/// `Only:` lines the reader gives it, nothing else. A change to one task takes these ranges.
pub struct PackageTask {
    pub name: String,
    /// The id after ` ^`, as written (empty when none).
    pub id: String,
    pub lines: Vec<std::ops::Range<usize>>,
    enabled: bool,
    tick: usize,
    label: std::ops::Range<usize>,
}

/// Every task of the package list, read as the reader reads it (`package_section_lines`,
/// `package_line`, `task_parts`), each with its own lines.
pub fn package_tasks(text: &str) -> Vec<PackageTask> {
    // Registration Undo also needs lines with a malformed but recognizable id.
    task_lines(text, task_parts)
}

fn task_lines(
    text: &str,
    mut parse: impl FnMut(&str) -> Result<TaskParts<'_>, String>,
) -> Vec<PackageTask> {
    let mut tasks: Vec<PackageTask> = Vec::new();
    let mut open = false;
    for cell in package_section_lines(text) {
        match package_line(&cell.value) {
            PackageLine::Only(_) => {
                if open && let Some(task) = tasks.last_mut() {
                    task.lines.push(cell.range);
                }
            }
            PackageLine::Blank => {}
            PackageLine::Prose => open = false,
            PackageLine::Item(item) => match parse(item) {
                Ok(task) => {
                    let start = cell.range.start + cell.value.len() - item.len();
                    let name_at = start + task.name_at;
                    tasks.push(PackageTask {
                        name: task.name.to_owned(),
                        id: task.id.to_owned(),
                        lines: vec![cell.range],
                        enabled: task.enabled,
                        tick: start + "- [".len(),
                        label: name_at..name_at + task.name.len(),
                    });
                    open = true;
                }
                Err(_) => open = false,
            },
        }
    }
    tasks
}

/// Where a new package task line goes: at the end of the real `## Packages` section (the
/// newline before the next `## ` heading), read as `package_section_lines` reads it, so a code
/// block that holds those headings is never the place. With no section, before the real
/// `## Rule choices` heading, else at the end.
fn package_list_end(text: &str) -> usize {
    let headings: Vec<_> = super::layout::content_lines(text)
        .into_iter()
        .filter(|cell| cell.value.starts_with("## "))
        .collect();
    let named = |name: &str| {
        headings
            .iter()
            .position(|cell| cell.value.trim().eq_ignore_ascii_case(name))
    };
    let before = |cell: &super::layout::Cell| cell.range.start.saturating_sub(1);
    match named("## Packages") {
        Some(at) => headings.get(at + 1).map_or(text.len(), before),
        None => named("## Rule choices").map_or(text.len(), |at| before(&headings[at])),
    }
}

/// The lines of a campaign file's `## Packages` section, outside code blocks: the one reading
/// of the section, for reading the package choices and for every change to them. Each cell's
/// range is its whole line in `text`, newline included. The heading line is not in it; a
/// `## ` heading ends the section, and a second `## Packages` heading starts it again.
pub fn package_section_lines(text: &str) -> Vec<super::layout::Cell> {
    let mut in_packages = false;
    super::layout::content_lines(text)
        .into_iter()
        .filter(|cell| {
            if cell.value.starts_with("## ") {
                in_packages = cell.value.trim().eq_ignore_ascii_case("## Packages");
                return false;
            }
            in_packages
        })
        .collect()
}

#[path = "list_formats_former.rs"]
pub mod former;

#[cfg(test)]
mod iter6_b {
    #[test]
    fn unread_change_names_the_value_and_a_number_repair() {
        assert_eq!(
            super::changes("HP lots", "", "").unwrap_err(),
            "The change “HP lots” was not read. Use a number, such as HP +5."
        );
    }
}
