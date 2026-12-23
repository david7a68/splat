//! Schema 2 campaign lists and encounter tables. Unknown text stays in the source.
use super::{
    DataFence, Entry, Mapping, Value, formats,
    layout::{Cell, Document, Fault, Flag, FlagKind, apply},
    patch_fields,
};
use super::{Yaml, map};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Side,
    Count,
    Creature,
    Name,
    Changes,
    Note,
}

const ROSTER: &[(Column, &str)] = &[
    (Column::Side, "Side"),
    (Column::Count, "Count"),
    (Column::Creature, "Creature"),
    (Column::Name, "Name"),
    (Column::Changes, "Changes"),
    (Column::Note, "Note"),
];
fn columns(group: bool) -> &'static [(Column, &'static str)] {
    &ROSTER[usize::from(group)..]
}
pub struct Owned {
    pub table: super::layout::Table,
    columns: &'static [(Column, &'static str)],
}

impl Owned {
    pub fn cell<'r>(&self, row: &'r [Cell], column: Column) -> Option<&'r Cell> {
        row.get(self.columns.iter().position(|c| c.0 == column)?)
    }

    pub fn value<'r>(&self, row: &'r [Cell], column: Column) -> &'r str {
        self.cell(row, column)
            .map_or("", |cell| cell.value.as_str())
    }

    fn needs_slot(&self, row: &[Cell], slot: &Value) -> bool {
        machine(self.value(row, Column::Note), "slot").as_deref() != slot["key"].as_str()
    }

    fn needs_hp(&self, row: &[Cell], slot: &Value) -> bool {
        slot["initial"].get("hp").is_some()
            && !self
                .value(row, Column::Changes)
                .to_ascii_lowercase()
                .contains("start hp ")
    }

    pub fn whole(&self, row: &[Cell]) -> bool {
        row.len() == self.columns.len()
    }
}

pub fn owned_header(group: bool) -> Vec<&'static str> {
    columns(group).iter().map(|c| c.1).collect()
}

pub fn owned_table(text: &str, group: bool) -> Option<Owned> {
    let headers = owned_header(group);
    table(text, member_section(group), &headers)
        .or_else(|| group.then(|| Document::new(text).table(&headers)).flatten())
        .map(|table| Owned {
            table,
            columns: columns(group),
        })
}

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

fn member_cells(member: &Value, group: bool) -> Vec<String> {
    let changes = &member["overrides"];
    let side = words(member, "side");
    let role = words(&member["controller"], "role");
    let hp = if group {
        None
    } else {
        member["initial"]["hp"].as_i64()
    };
    columns(group)
        .iter()
        .map(|&(column, _)| match column {
            Column::Side if ["player", "gm"].contains(&role) && role != default_role(side) => {
                format!(
                    "{side} ({})",
                    if role == "player" { "player" } else { "GM" }
                )
            }
            Column::Side => side.into(),
            Column::Count => member["count"].as_u64().unwrap_or(1).to_string(),
            Column::Creature if member["creature"].is_null() => String::new(),
            Column::Creature => show_reference(&member["creature"]),
            Column::Name => words(changes, "name").into(),
            Column::Changes => change_text(changes, hp),
            Column::Note if group => words(changes, "note").into(),
            Column::Note => format!(
                "{} %% splat slot={} %%",
                words(changes, "note"),
                words(member, "key")
            ),
        })
        .collect()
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

fn words<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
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
    read_changes(text, name, note, None).map_err(String::from)
}

fn read_changes(
    text: &str,
    name: &str,
    note: &str,
    start: Option<&mut Option<i64>>,
) -> Result<Mapping, Fault> {
    let mut out = Mapping::new();
    if !name.is_empty() {
        out.insert("name".into(), name.into());
    }
    if !note.is_empty() {
        out.insert("note".into(), note.into());
    }
    let (text, loot) = super::loot::split_changes(text);
    let terms = text.split(',').map(str::trim).filter(|s| !s.is_empty());
    let is_hp = |term: &str| {
        term.get(..9)
            .is_some_and(|s| s.eq_ignore_ascii_case("start hp "))
    };
    let mut start = start;
    if let Some(loot) = loot {
        if loot.is_empty() {
            return Err("Changes: Loot needs what the creature carries".into());
        }
        out.insert("loot".into(), loot.into());
    }
    let mut conditions = Vec::new();
    for term in terms {
        if term.eq_ignore_ascii_case("loot") {
            return Err("Changes: Loot needs what the creature carries".into());
        }
        if is_hp(term) {
            let slot = start
                .as_deref_mut()
                .ok_or("Start HP is set on an encounter’s roster")?;
            let hp = term[9..]
                .trim()
                .parse()
                .ok()
                .filter(|hp| *hp >= 0)
                .ok_or_else(|| unread_change(term))?;
            if slot.replace(hp).is_some() {
                return Err("Changes: duplicate Start HP".into());
            }
            continue;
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
            let op = if rest.trim().starts_with(['+', '-']) {
                "add"
            } else {
                "set"
            };
            out.insert((*key).into(), map([(op, number.into())]));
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
    change_text(overrides, None)
}
fn change_text(overrides: &Value, start: Option<i64>) -> String {
    let mut terms = Vec::new();
    for (label, key) in STATS {
        let unit = if *key == "speed" { " ft." } else { "" };
        if let Some(n) = overrides[*key]["add"].as_i64() {
            terms.push(format!("{label} {n:+}{unit}"));
        }
        if let Some(n) = overrides[*key]["set"].as_i64() {
            terms.push(format!("{label} {n}{unit}"));
        }
    }
    if let Some(side) = overrides["side"].as_str() {
        terms.push(format!("Side {side}"));
    }
    terms.extend(super::overrides::condition_names(&overrides["conditions"]));
    if let Some(hp) = start {
        terms.push(format!("Start HP {hp}"));
    }
    if let Some(loot) = overrides["loot"].as_str() {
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
            return Ok(map([("id", id.into()), ("link", raw.into())]));
        }
        return Ok(map([("key", key.into()), ("link", raw.into())]));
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
        Ok(map([("link", raw.into())]))
    } else {
        Err("Creature: enter a name or one link".into())
    }
}
fn show_reference(value: &Value) -> String {
    if let Some(link) = value["link"].as_str() {
        if value["key"].as_str() == Some(visible_target(link)) {
            return link.to_owned();
        }
        let mut shown = link.to_owned();
        for key in ["id", "key"] {
            if let Some(v) = value[key].as_str() {
                shown.push_str(&format!(" %% splat {key}={v} %%"));
            }
        }
        return shown;
    }
    if let Some(key) = value["key"].as_str() {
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

fn read_packages(text: &str, flags: &mut Vec<Flag>) -> Vec<Value> {
    task_lines(text, Some(flags))
        .into_iter()
        .filter(|task| task.enabled)
        .map(|task| {
            let reference = if task.id.is_empty() {
                map([("link", task.name.clone().into())])
            } else {
                map([("id", task.id.into())])
            };
            map([
                ("name", task.name.into()),
                ("package", reference),
                ("selection", task.selection),
            ])
        })
        .collect()
}

pub fn default_sides() -> Mapping {
    let hostile = |target: &str| map([("hostile_to", Value::Sequence(vec![target.into()]))]);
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
        .or_insert_with(|| map([("mode", "manual".into())]));
}

const FOLDERS: [(&str, &str); 2] = [
    ("splat_run_storage", "splat_run_folder"),
    ("splat_session_storage", "splat_session_folder"),
];
fn take_map(fields: &mut Mapping, key: &str) -> Mapping {
    match fields.remove(key) {
        Some(Value::Mapping(data)) => data,
        _ => Mapping::new(),
    }
}
pub fn read(text: &str, fields: &mut Mapping, flags: &mut Vec<Flag>) {
    let kind = fields.field("splat_kind").as_str().unwrap_or("").to_owned();
    if !["campaign", "encounter", "encounter_group"].contains(&kind.as_str()) {
        return;
    }
    let mut data = take_map(fields, "splat_list_data");
    if kind == "campaign" {
        for (old, flat) in FOLDERS {
            if let Some(value) = fields.remove(flat) {
                fields.insert(old.into(), map([("directory", value)]));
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
                    choices.insert(slot.into(), map([("id", id.into())]));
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
    let mut model = take_map(&mut data, key);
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
                let saved = take_map(&mut model, "sides");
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
        if model
            .remove("side_rules")
            .is_some_and(|version| version.as_u64() != Some(1))
        {
            flags.push(Flag::new(
                1,
                "Unknown side rules. Check the encounter data.".into(),
            ));
        }
    }
    let mut rows = Vec::new();
    let mut keys = BTreeSet::new();
    let mut party_slots = BTreeSet::new();
    if let Some(owned) = owned_table(text, group) {
        for (index, row) in owned.table.rows.iter().enumerate() {
            let parsed = (|| {
                if !owned.whole(row) {
                    return Err("Missing or extra cells".into());
                }
                let at = |column| owned.value(row, column);
                let line = row[0].line;
                let mut start_hp = None;
                let mut overrides = read_changes(
                    at(Column::Changes),
                    at(Column::Name),
                    &visible(at(Column::Note)),
                    (!group).then_some(&mut start_hp),
                )?;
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
                    let mut member = map([("creature", creature), ("count", count.into())]);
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
                    if let Some(party) = extra.field("party_slot").as_str()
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
                    let raw = at(Column::Side);
                    let (side, explicit) = if let Some(name) = raw.strip_suffix(" (player)") {
                        (name, Some("player"))
                    } else if let Some(name) = raw.strip_suffix(" (GM)") {
                        (name, Some("gm"))
                    } else {
                        (raw, None)
                    };
                    let role = explicit.unwrap_or_else(|| default_role(side));
                    let side = model
                        .field("sides")
                        .as_mapping()
                        .into_iter()
                        .flat_map(Mapping::keys)
                        .filter_map(Value::as_str)
                        .find(|k| k.eq_ignore_ascii_case(side))
                        .unwrap_or(side);
                    if side.is_empty() {
                        return Err("Side not set".into());
                    }
                    if let Some(hp) = start_hp {
                        let initial = extra
                            .entry(Value::from("initial"))
                            .or_insert_with(|| map([]));
                        initial
                            .as_mapping_mut()
                            .ok_or("Invalid starting values")?
                            .insert("hp".into(), hp.into());
                    }
                    extra.insert("key".into(), slot.into());
                    extra.insert("side".into(), side.into());
                    let controller = extra
                        .entry(Value::from("controller"))
                        .or_insert_with(|| map([("kind", "manual".into()), ("role", role.into())]))
                        .as_mapping_mut()
                        .ok_or("Invalid controller")?;
                    if explicit.is_some() {
                        controller.insert("role".into(), role.into());
                    }
                    let mut merged = take_map(&mut extra, "overrides");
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
    } else {
        flags.push(Flag::new(
            1,
            format!("{} table not found", member_section(group)),
        ));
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

fn rule_value(slot: &str, choice: &Value) -> String {
    let name = choice["link"]
        .as_str()
        .filter(|name| !name.trim().is_empty() && Uuid::parse_str(name).is_err())
        .unwrap_or("Campaign initiative");
    format!(
        "{} %% splat rule={slot} id={} %%",
        name,
        words(choice, "id")
    )
}

fn only_line(package: &Value) -> String {
    if words(&package["selection"], "mode") != "selected" {
        return String::new();
    }
    let entries = super::sequence(&package["selection"], "entries");
    let links = entries.iter().map(show_reference).collect::<Vec<_>>();
    format!("  - Only: {}\n", links.join(", "))
}

fn package_markdown(package: &Value) -> Result<String, String> {
    let id = words(&package["package"], "id");
    if id.is_empty() {
        return Err("Package needs an id".into());
    }
    let name = package["name"].as_str().unwrap_or(id);
    Ok(format!(
        "- [x] {} ^{id}\n{}",
        cell(name),
        only_line(package)
    ))
}

type Rendered = (Vec<(&'static str, Option<Value>)>, String, Mapping);
fn default_role(side: &str) -> &'static str {
    if side.eq_ignore_ascii_case("party") {
        "player"
    } else {
        "gm"
    }
}
fn render(fields: &Mapping) -> Result<Rendered, String> {
    let kind = fields.field("splat_kind").as_str().unwrap_or("");
    let mut front = Vec::new();
    let mut body = String::new();
    let mut data = Mapping::new();
    if kind == "campaign" {
        body.push_str("\n## Packages\n\n");
        for package in fields
            .field("splat_packages")
            .as_sequence()
            .into_iter()
            .flatten()
        {
            body.push_str(&package_markdown(package)?);
        }
        front.push(("splat_packages", None));
        body.push_str("\n## Rule choices\n");
        body.push_str(&header(RULES));
        if let Some(choices) = fields.field("splat_rule_choices").as_mapping() {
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
                    rule_value(slot, choice),
                ]));
            }
        }
        front.push(("splat_rule_choices", None));
        for (old, flat) in FOLDERS {
            if let Some(value) = fields.get(old) {
                if value.as_mapping().is_none_or(|m| m.len() != 1)
                    || value["directory"].as_str().is_none()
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
        .field(key)
        .as_mapping()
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
            if let Some(link) = owner["link"].as_str() {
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
        body.push_str(&row(&member_cells(member, group)));
        let mut overrides_left = match member.get("overrides") {
            None => Mapping::new(),
            Some(value) => value.as_mapping().cloned().ok_or("Invalid overrides")?,
        };
        for (_, key) in STATS {
            overrides_left.remove(*key);
        }
        for key in ["name", "note", "conditions", "side", "loot"] {
            overrides_left.remove(key);
        }
        if group {
            members_data.push(Value::Mapping(overrides_left));
        } else {
            let key = words(member, "key");
            let mut extra = member.as_mapping().cloned().ok_or("Invalid roster slot")?;
            for key in ["key", "creature", "side", "count", "overrides"] {
                extra.remove(key);
            }
            if !overrides_left.is_empty() {
                extra.insert("overrides".into(), overrides_left.into());
            }
            if words(&member["controller"], "kind") == "manual"
                && member["controller"]
                    .as_mapping()
                    .is_some_and(|m| m.len() == 2)
            {
                extra.remove("controller");
            }
            if let Some(initial) = extra.mapping_mut("initial") {
                initial.remove("hp");
                if initial.is_empty() {
                    extra.remove("initial");
                }
            }
            if !extra.is_empty() {
                slots.insert(key.into(), extra.into());
            }
        }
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
        if let Some(limits) = model.mapping_mut("limits") {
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
        if model.get("completion") == Some(&map([("mode", "manual".into())])) {
            model.remove("completion");
        }
        if model
            .field("assumptions")
            .as_sequence()
            .is_some_and(Vec::is_empty)
        {
            model.remove("assumptions");
        }
        if model.get("sides") == Some(&Value::Mapping(default_sides())) {
            model.remove("sides");
            front.push(("splat_sides", None));
        } else if let Some(sides) = model.field("sides").as_mapping() {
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
    if let Some(model) = fields.mapping_mut("splat_encounter") {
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
    if fields.field("splat_kind").as_str() == Some("campaign")
        && let Some(packages) = fields.sequence_mut("splat_packages")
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
                    if m.field(key).as_mapping().is_some_and(Mapping::is_empty) {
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

pub(super) fn write(entry: &Entry, fields: &Mapping, body: &str) -> Result<String, String> {
    let (changes, lists, data) = render(&entry.fields)?;
    let mut after = formats::note(fields, changes, body)?;
    after.push_str(&lists);
    if !data.is_empty() {
        after.push_str(&format!(
            "\n## Splat data\n\n<!-- splat:yaml path=splat_list_data -->\n\n```yaml\n{}```\n",
            serde_yaml_ng::to_string(&data).map_err(|e| e.to_string())?
        ));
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

pub fn patch_packages(
    text: &str,
    mut packages: Vec<Value>,
) -> Result<(String, Vec<usize>), String> {
    // A parsed UUID need not have the spelling the DM gave it.
    let spellings: BTreeMap<_, _> = package_tasks(text)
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
    package_order: Option<&mut [usize]>,
) -> Result<String, String> {
    let text = &*crate::normalise_line_endings(text);
    patch_parsed(text, Entry::parse("note.md", text)?, changes, package_order)
}

pub(super) fn patch_parsed(
    text: &str,
    original: Entry,
    changes: &[(&str, Option<Value>)],
    mut package_order: Option<&mut [usize]>,
) -> Result<String, String> {
    let mut expected = formats::changed(&original, changes);
    let mut after = text.to_owned();
    for (key, value) in changes {
        let needs_slot_keys = *key == "splat_encounter"
            && owned_table(text, false).is_some_and(|owned| {
                let slots = super::sequence(&original.fields[*key], "roster");
                owned
                    .table
                    .rows
                    .iter()
                    .zip(slots)
                    .any(|(row, slot)| owned.needs_slot(row, slot) || owned.needs_hp(row, slot))
            });
        if original.fields.get(*key) == value.as_ref() && !needs_slot_keys {
            continue;
        }
        if *key == "splat_packages" {
            let wanted = value
                .as_ref()
                .and_then(Value::as_sequence)
                .into_iter()
                .flatten();
            let mut positions = Vec::new();
            let mut tasks = PackageChoices::read(&after);
            let mut patches = Vec::new();
            let mut added = String::new();
            for package in wanted {
                let id = Uuid::parse_str(words(&package["package"], "id")).ok();
                let name = package["package"]["link"]
                    .as_str()
                    .unwrap_or_else(|| words(package, "name"));
                let Some(task) = tasks.take(id, name) else {
                    positions.push(usize::MAX);
                    added.push_str(&package_markdown(package)?);
                    continue;
                };
                if !task.enabled {
                    patches.push((task.tick..task.tick + 1, "x".to_owned()));
                }
                positions.push(task.tick);
                let id = words(&package["package"], "id");
                if task.id.is_empty() && !id.is_empty() {
                    let at = task.label.end;
                    patches.push((at..at, format!(" ^{id}")));
                }
                if let Some(name) = package["name"].as_str()
                    && task.enabled
                    && task.name != name
                {
                    patches.push((task.label, name.to_owned()));
                }
                if task.enabled.then_some(&task.selection) != package.get("selection")
                    && let Some((line, children)) = task.lines.split_first()
                {
                    let range = children.last().cloned().unwrap_or(line.end..line.end);
                    patches.push((range, only_line(package)));
                }
            }
            for task in tasks.0.into_iter().filter(|task| task.enabled) {
                patches.push((task.tick..task.tick + 1, " ".to_owned()));
            }
            apply(&mut after, patches);
            if !added.is_empty() {
                after.insert_str(package_list_end(&after), &added);
            }
            if let Some(order) = package_order.as_deref_mut()
                && let Some(packages) = expected.sequence_mut(key)
            {
                order.sort_by_key(|&index| positions[index]);
                *packages = order
                    .iter()
                    .map(|&index| std::mem::take(&mut packages[index]))
                    .collect();
            }
        } else if let Some((_, flat)) = FOLDERS.iter().find(|(name, _)| name == key) {
            let folder = value.as_ref().and_then(|v| v.get("directory")).cloned();
            after = patch_fields(&after, &[(flat, folder)])?;
        } else if *key == "splat_rule_choices" {
            let empty = Mapping::new();
            let wanted = value.as_ref().and_then(Value::as_mapping).unwrap_or(&empty);
            let old = original.fields.field(key).as_mapping().unwrap_or(&empty);
            let keys: BTreeSet<_> = old
                .keys()
                .chain(wanted.keys())
                .filter_map(Value::as_str)
                .collect();
            for slot in keys {
                if old.get(slot) == wanted.get(slot) {
                    continue;
                }
                let table = table(&after, "Rule choices", RULES);
                let found = table.as_ref().and_then(|t| {
                    t.rows
                        .iter()
                        .find(|r| r.len() == 2 && rule_slot(&r[0].value, &r[1].value) == slot)
                });
                let replacement = wanted.get(slot).map(|c| rule_value(slot, c));
                match (found, replacement) {
                    (Some(row), Some(value)) => {
                        after.replace_range(row[1].range.clone(), &cell(&value))
                    }
                    (Some(row), None) => after.replace_range(row[0].line_range(&after), ""),
                    (None, Some(value)) => {
                        let new = row(&[slot.into(), value]);
                        if let Some(t) = table {
                            after.insert_str(t.end(&after), &new);
                        } else {
                            after.push_str(&format!("\n## Rule choices\n{}{new}", header(RULES)));
                        }
                    }
                    _ => {}
                }
            }
        } else if ["splat_encounter_group", "splat_encounter"].contains(key) {
            let group = original.kind == "encounter_group";
            let (front, _, data) = render(&expected)?;
            if !original.flags.is_empty() {
                return Err("Repair flagged table rows before saving this list.".into());
            }
            let old = owned_table(&after, group).ok_or("Member table not found")?;
            let members = if group { "members" } else { "roster" };
            let [old_model, new_model] = [&original.fields[*key], &expected[*key]]
                .map(|model| model[members].as_sequence().map_or(&[][..], Vec::as_slice));
            let mut patches = Vec::new();
            for (index, was) in old.table.rows.iter().enumerate() {
                let Some(b) = new_model.get(index) else {
                    patches.push((was[0].line_range(&after), String::new()));
                    continue;
                };
                let a = old_model.get(index).ok_or("Member not found")?;
                let before = member_cells(a, group);
                let after = member_cells(b, group);
                for (i, &(column, _)) in old.columns.iter().enumerate() {
                    let changed = match column {
                        Column::Changes if !group && old.needs_hp(was, b) => true,
                        Column::Note if !group && old.needs_slot(was, b) => true,
                        _ => before[i] != after[i],
                    };
                    if changed && was[i].value != after[i].trim() {
                        patches.push((was[i].range.clone(), cell(after[i].trim())));
                    }
                }
            }
            if let Some(added) = new_model
                .get(old.table.rows.len()..)
                .filter(|v| !v.is_empty())
            {
                let at = old.table.end(&after);
                let mut lines = String::new();
                if !after[..at].ends_with('\n') {
                    lines.push('\n');
                }
                for member in added {
                    lines.push_str(&row(&member_cells(member, group)));
                }
                patches.push((at..at, lines));
            }
            apply(&mut after, patches);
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
    Ok(after)
}
fn patch_data(text: &str, data: &Mapping) -> Result<String, String> {
    let mut existing = Mapping::new();
    super::markdown::read(text, &mut existing)?;
    if existing.field("splat_list_data").as_mapping() == Some(data)
        || (data.is_empty() && !existing.contains_key("splat_list_data"))
    {
        return Ok(text.into());
    }
    formats::patch_fence(text, "splat_list_data", &Value::Mapping(data.clone()))
}

fn visible_target(raw: &str) -> &str {
    raw.split_once("](splat:")
        .and_then(|(_, tail)| tail.strip_suffix(')'))
        .unwrap_or(raw)
}

/// The DM can edit the visible destination without updating its ID comment.
pub fn only_target(raw: &str) -> &str {
    match raw.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
        Some(inside) => super::links::Inside::of(inside).target,
        None => visible_target(raw),
    }
}

fn resolve_reference(reference: &Value, entries: &formats::Readable) -> Result<Uuid, String> {
    if let Some(link) = reference["link"].as_str()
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

pub fn write_references<'a>(
    text: &str,
    entries: impl IntoIterator<Item = &'a Entry>,
) -> Result<String, String> {
    write_resolved(text, &formats::Readable::new(entries))
}

pub fn write_resolved(text: &str, entries: &formats::Readable) -> Result<String, String> {
    write_resolved_except(text, entries, &Default::default())
}

/// A generated label follows a rename. Compare it with the old path, before
/// the target supplies a new path or changes the link to a package key.
fn custom_label<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    if let Some(inside) = raw.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
        let link = super::links::Inside::of(inside);
        let label = link.label?;
        let path = super::links::LinkText::of(link.target).name;
        let stem = path.trim_end_matches(".md").rsplit('/').next()?;
        let unsafe_char = |c: char| c.is_control() || "<>:\"/\\|?*#[]^".contains(c);
        let file = label.trim().replace(unsafe_char, "-");
        return (!label.is_empty() && file.trim_matches([' ', '.']) != stem).then_some(label);
    }
    package_label(raw).filter(|label| !super::links::same_name(label, name))
}

pub fn package_label(raw: &str) -> Option<&str> {
    let (label, _) = raw
        .strip_prefix('[')?
        .strip_suffix(')')?
        .split_once("](splat:")?;
    Some(label)
}

fn resolved_link(target: &Entry, reference: &Value, table: bool) -> String {
    let label = custom_label(words(reference, "link"), &target.name).unwrap_or(&target.name);
    let mut shown = if let Some(key) = &target.key {
        format!("[{label}](splat:{key})")
    } else {
        format!("[[{}|{label}]]", target.path.trim_end_matches(".md"))
    };
    let backup = if table {
        target.key.is_none() || reference.get("key").is_none()
    } else {
        reference.get("id").is_some()
    };
    if backup {
        shown.push_str(&format!(" %% splat id={} %%", target.id));
    }
    shown
}

pub fn write_resolved_except(
    text: &str,
    entries: &formats::Readable,
    unresolved: &BTreeSet<&str>,
) -> Result<String, String> {
    let text = &*crate::normalise_line_endings(text);
    let entry = Entry::parse("note.md", text)?;
    let mut patches = Vec::new();
    if ["encounter", "encounter_group"].contains(&entry.kind.as_str()) {
        let group = entry.kind == "encounter_group";
        if let Some(owned) = owned_table(text, group) {
            for cell in owned
                .table
                .rows
                .iter()
                .filter_map(|row| owned.cell(row, Column::Creature))
                .filter(|cell| !cell.value.is_empty())
            {
                let reference = reference(&cell.value)?;
                let id = match resolve_reference(&reference, entries) {
                    Ok(id) => id,
                    Err(_) if reference.get("id").is_some() || reference.get("key").is_some() => {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let target = entries.entry(id).ok_or("Creature not found")?;
                let shown = resolved_link(target, &reference, true);
                if cell.value != shown {
                    patches.push((cell.range.clone(), self::cell(&shown)));
                }
            }
        }
    }
    // Only: cells use the same catalogue labels as roster cells.
    if entry.kind == "campaign" {
        let preserved: BTreeSet<_> = package_tasks(text)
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
                    resolved_link(target, &reference, false)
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
    let mut after = text.to_owned();
    apply(&mut after, patches);
    Ok(after)
}

pub(super) fn resolves_fields(entry: &Entry) -> bool {
    matches!(
        entry.kind.as_str(),
        "campaign" | "encounter" | "encounter_group"
    )
}

pub fn resolve(entry: &mut Entry, entries: &formats::Readable, source: &str) {
    if !entry.flags.is_empty() {
        entry
            .flags
            .retain(|flag| flag.kind != FlagKind::CreatureNotFound);
    }
    fn visit(value: &mut Value, entries: &formats::Readable, kind: Option<&str>) {
        match value {
            Value::Mapping(m) => {
                if let Some(raw) = m.field("link").as_str().map(|raw| raw.replace("\\|", "|"))
                    && let Ok(id) = entries.resolve(visible_target(&raw), |entry| match kind {
                        Some("encounter") => entry.kind == "encounter",
                        Some("creature") => ["creature", "world"].contains(&entry.kind.as_str()),
                        Some("package") => entry.kind == "package",
                        _ => true,
                    })
                {
                    if !m.contains_key("id")
                        && let Some(key) = entries.entry(id).and_then(|entry| entry.key.as_ref())
                    {
                        if !raw.starts_with("[[") && package_label(&raw).is_none() {
                            m.remove("link");
                        }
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
                    && let Some(raw) = reference["link"].as_str()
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
            let mut seen = BTreeSet::new();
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
                if let Some(choices) = entry.fields.mapping_mut("splat_rule_choices") {
                    match resolved {
                        Ok(id) => {
                            choices.insert(slot.into(), map([("id", id.to_string().into())]));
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
    if let Ok(Some(fence)) = DataFence::find(body, "splat_list_data") {
        let before = &body[..fence.block.start];
        let mark = before.rfind("<!-- splat:yaml").unwrap_or(before.len());
        let line = before[..mark].rfind('\n').map_or(0, |at| at + 1);
        // The heading or the call-out that holds only this data goes with it.
        let holder = ["## Splat data", "> [!note]- Splat data"].into_iter();
        let mut holder = holder.filter_map(|title| {
            let start = before[..line].rfind(title)?;
            let mut inside = before[start..line].lines().skip(1);
            let empty = |line: &str| line.trim_matches(['>', ' ', '\t']).is_empty();
            inside.all(empty).then_some(start)
        });
        ranges.push(holder.next().unwrap_or(line)..fence.block.end);
    }
    ranges.sort_by_key(|r| r.start);
    ranges
}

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
        let field = |name: &str| found.field(name).as_str();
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
    let normalized = crate::normalise_line_endings(text);
    let notes = crate::normalise_line_endings(notes);
    let entry = Entry::parse("note.md", &normalized)?;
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
    Ok(format!(
        "{}\n{}\n\n{}",
        &normalized[..body_at],
        notes.trim(),
        owned
    ))
}

pub enum PackageLine<'a> {
    Only(&'a str),
    Blank,
    Item(&'a str),
    Prose,
}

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

fn listed_task<'a>(item: &'a str, seen: &mut BTreeSet<String>) -> Result<TaskParts<'a>, String> {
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

pub fn package_task(item: &str) -> Result<(bool, &str, &str), String> {
    let task = task_parts(item)?;
    Ok((task.enabled, task.name, task.id))
}

pub struct PackageTask {
    pub name: String,
    pub id: String,
    pub lines: Vec<std::ops::Range<usize>>,
    enabled: bool,
    selection: Value,
    tick: usize,
    label: std::ops::Range<usize>,
}

/// Exact task and Only lines. An earlier draft has an empty object here.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RetainedTasks {
    unchecked: Option<Vec<String>>,
    enabled: Option<Vec<String>>,
}

impl RetainedTasks {
    pub fn read(text: &str) -> Self {
        let mut unchecked = Vec::new();
        let mut enabled = Vec::new();
        for task in package_tasks(text) {
            let words = task.lines.into_iter().map(|line| &text[line]).collect();
            if task.enabled {
                enabled.push(words);
            } else {
                unchecked.push(words);
            }
        }
        Self {
            unchecked: Some(unchecked),
            enabled: Some(enabled),
        }
    }

    pub fn changed(&self, now: &Self) -> bool {
        self.unchecked.is_some() && self.unchecked != now.unchecked
    }

    pub fn changed_task(&self, now: &Self, id: Option<Uuid>, name: &str) -> bool {
        self.enabled.is_some() && self.matching(id, name).ne(now.matching(id, name))
    }

    fn matching<'a>(&'a self, id: Option<Uuid>, name: &'a str) -> impl Iterator<Item = &'a str> {
        let lines = self.enabled.iter().chain(&self.unchecked).flatten();
        lines.filter_map(move |words| {
            let (_, label, key) = package_task(words.lines().next()?.trim_start()).ok()?;
            same_package(key, label, id, name).then_some(words.as_str())
        })
    }

    /// Undo may not choose between a task with an ID and another with its name.
    pub fn task(&self, id: Option<Uuid>, name: &str) -> Result<Option<String>, String> {
        let mut matches = self.matching(id, name);
        let first = matches.next();
        if matches.next().is_some() {
            return Err(format!("Campaign.md has two tasks for “{name}”. Keep one."));
        }
        Ok(first.map(str::to_owned))
    }
}

fn same_package(key: &str, label: &str, id: Option<Uuid>, name: &str) -> bool {
    if key.is_empty() {
        label == name
    } else {
        id.is_some() && Uuid::parse_str(key).ok() == id
    }
}

/// Match a choice to one task, including the Only line left behind by Clear.
pub struct PackageChoices(Vec<PackageTask>);

impl PackageChoices {
    pub fn read(text: &str) -> Self {
        Self(task_lines(text, Some(&mut Vec::new())))
    }

    fn take(&mut self, id: Option<Uuid>, name: &str) -> Option<PackageTask> {
        let matches = |task: &PackageTask| same_package(&task.id, &task.name, id, name);
        let (index, _) = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, task)| matches(task))
            .min_by_key(|(_, task)| (task.id.is_empty(), !task.enabled))?;
        Some(self.0.remove(index))
    }

    pub fn selection(&mut self, id: Option<Uuid>, name: &str) -> Option<Value> {
        Some(self.take(id, name)?.selection)
    }
}

pub fn package_tasks(text: &str) -> Vec<PackageTask> {
    // Registration Undo also needs lines with a malformed but recognizable id.
    task_lines(text, None)
}

fn task_lines(text: &str, mut flags: Option<&mut Vec<Flag>>) -> Vec<PackageTask> {
    let mut tasks: Vec<PackageTask> = Vec::new();
    let strict = flags.is_some();
    let mut seen = BTreeSet::new();
    let mut open = false;
    for cell in package_section_lines(text) {
        let mut warn = |message| {
            if let Some(flags) = flags.as_deref_mut() {
                flags.push(Flag::new(cell.line, message));
            }
        };
        match package_line(&cell.value) {
            PackageLine::Only(only) => {
                if !open {
                    warn("Only: needs a package task first.".into());
                    continue;
                }
                let task = tasks.last_mut().unwrap();
                task.lines.push(cell.range);
                if strict {
                    let entries = only_references(only.trim()).unwrap_or_else(|message| {
                        warn(message);
                        Vec::new()
                    });
                    task.selection =
                        map([("mode", "selected".into()), ("entries", entries.into())]);
                }
            }
            PackageLine::Blank => {}
            PackageLine::Prose => open = false,
            PackageLine::Item(item) => {
                let parsed = if strict {
                    listed_task(item, &mut seen)
                } else {
                    task_parts(item)
                };
                open = parsed.is_ok();
                match parsed {
                    Ok(task) => {
                        let start = cell.range.start + cell.value.len() - item.len();
                        let name_at = start + task.name_at;
                        tasks.push(PackageTask {
                            name: task.name.into(),
                            id: task.id.into(),
                            enabled: task.enabled,
                            lines: vec![cell.range],
                            tick: start + 3,
                            label: name_at..name_at + task.name.len(),
                            selection: map([("mode", "all".into())]),
                        });
                    }
                    Err(message) => warn(message),
                }
            }
        }
    }
    tasks
}

/// `now` with the package's row as it was `before` an act, or without a row that the act
/// added. None: the row is not as the act left it.
pub fn undo_package_row(now: &str, [before, after]: &[String; 2], package: Uuid) -> Option<String> {
    let whole = |text| {
        let mut text = crate::normalise_line_endings(text).into_owned();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    };
    let [before, after, now] = &[before, after, now].map(whole);
    let place = |text: &str| {
        let mut tasks = package_tasks(text).into_iter();
        tasks.position(|task| Uuid::parse_str(&task.id) == Ok(package))
    };
    // The lines of a row from its first to its last, and how many between them are the DM's own.
    let row = |text: &str, at: usize| {
        let lines = package_tasks(text).into_iter().nth(at)?.lines;
        let (first, last) = (lines.first()?.start, lines.last()?.end);
        Some((
            first,
            lines.len(),
            text[first..last].lines().count() - lines.len(),
        ))
    };
    // A new row goes under the others, so a row that was there has the same place in both.
    let at = place(after)?;
    let (left, old) = (row(after, at)?, row(before, at));
    // The act can add or remove the last line of a row, but no line of the DM's own.
    let between = left.2.max(old.map_or(0, |old| old.2));
    let part = |text: &str, (start, own, _): (usize, usize, usize)| {
        let lines = text[start..].split_inclusive('\n').take(own + between);
        start..start + lines.map(str::len).sum::<usize>()
    };
    let mine = part(now, row(now, place(now)?)?);
    let old = old.map_or("", |old| &before[part(before, old)]);
    let same = now[mine.clone()] == after[part(after, left)];
    same.then(|| [&now[..mine.start], old, &now[mine.end..]].concat())
}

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
