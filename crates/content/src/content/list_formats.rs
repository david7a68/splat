//! Schema 2 campaign lists and encounter tables. Unknown text stays in the source.
use super::{
    DataFence, Entry, Mapping, Value, formats,
    layout::{Cell, Document, Fault, Flag, FlagKind, apply, apply_table_edits},
    links::{Inside, with_edits},
    package_names::{PackageNames, Unusable},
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

    // A row with a parse fault has no member in the model. A missing
    // creature is flagged later, after the model has kept its row.
    fn rows<'a>(
        &'a self,
        flags: &'a [Flag],
    ) -> impl Iterator<Item = (&'a [Cell], Option<&'a Flag>)> {
        let faults: BTreeMap<_, _> = flags
            .iter()
            .rev()
            .filter(|flag| flag.kind != FlagKind::CreatureNotFound)
            .map(|flag| (flag.line, flag))
            .collect();
        self.table.rows.iter().filter_map(move |row| {
            let line = row.first()?.line;
            Some((row.as_slice(), faults.get(&line).copied()))
        })
    }

    fn members<'a>(&'a self, flags: &'a [Flag]) -> impl Iterator<Item = &'a [Cell]> {
        self.rows(flags)
            .filter_map(|(row, fault)| fault.is_none().then_some(row))
    }

    fn protected(&self, text: &str, flags: &[Flag]) -> Vec<std::ops::Range<usize>> {
        self.rows(flags)
            .filter_map(|(row, fault)| {
                if fault.is_some() {
                    Some(row[0].line_range(text))
                } else {
                    self.cell(row, Column::Creature)
                        .map(|cell| cell.range.clone())
                }
            })
            .collect()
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
            Column::Note if group => {
                let note = words(changes, "note");
                match member["npc_id"].as_str() {
                    Some(id) => format!("{note} %% splat npc={id} %%"),
                    None => note.into(),
                }
            }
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
            let number: i64 = amount
                .strip_prefix('=')
                .unwrap_or(amount)
                .trim_start()
                .parse()
                .map_err(|_| unread_change(term))?;
            if out.contains_key(*key) {
                return Err(format!("Changes: duplicate {stat}").into());
            }
            let op = if rest.trim().starts_with(['+', '-']) {
                "add"
            } else {
                "set"
            };
            out.insert((*key).into(), map([(op, number.into())]));
        } else if is_condition(term) {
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
/// A condition stands in `Changes` by its bare name, so it is one word.
pub fn is_condition(term: &str) -> bool {
    !term.eq_ignore_ascii_case("loot") && term.chars().all(|c| c.is_alphabetic() || c == '-')
}
fn change_text(overrides: &Value, start: Option<i64>) -> String {
    let mut terms = Vec::new();
    for (label, key) in STATS {
        let unit = if *key == "speed" { " ft." } else { "" };
        if let Some(n) = overrides[*key]["add"].as_i64() {
            terms.push(format!("{label} {n:+}{unit}"));
        }
        if let Some(n) = overrides[*key]["set"].as_i64() {
            let fixed = if n < 0 { "=" } else { "" };
            terms.push(format!("{label} {fixed}{n}{unit}"));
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
    read_reference(text, true)
}

fn read_reference(text: &str, table: bool) -> Result<Value, String> {
    let raw = visible(text);
    if let Some((_, tail)) = raw.split_once("](splat:") {
        let key = tail.strip_suffix(')').ok_or("Creature: invalid link")?;
        if !super::resource_key(key) {
            return Err("Creature: invalid key".into());
        }
        if let Some(id) = machine(text, "id") {
            return Ok(map([("id", id.into()), ("link", raw.into())]));
        }
        // Package choices carry the key alone. Their draft must not replay an old label.
        if !table {
            return Ok(map([("key", key.into())]));
        }
        return Ok(map([("key", key.into()), ("link", raw.into())]));
    }
    if raw.starts_with("[[") && raw.ends_with("]]") {
        let target = Inside::whole(&raw).map_or("", |link| link.target);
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
        for (row, fault) in owned.rows(flags) {
            if let Some(flag) = fault {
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
        return owned.members(flags).map(|row| row[0].line).collect();
    }
    Vec::new()
}

/// The links of an `Only:` line as the DM wrote them.
fn only_links(raw: &str) -> Result<Vec<&str>, String> {
    let mut square = 0usize;
    let mut round = 0usize;
    let mut start = 0;
    let mut links = Vec::new();
    for (at, ch) in raw.char_indices() {
        match ch {
            '[' => square += 1,
            ']' => square = square.saturating_sub(1),
            '(' if square == 0 => round += 1,
            ')' if square == 0 => round = round.saturating_sub(1),
            ',' if square == 0 && round == 0 => {
                links.push(raw[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    if square != 0 || round != 0 {
        return Err("Only: link not closed".into());
    }
    if !raw.trim().is_empty() {
        links.push(raw[start..].trim());
    }
    Ok(links)
}

fn only_references(raw: &str) -> Result<Vec<Value>, String> {
    only_links(raw)?
        .into_iter()
        .map(|raw| read_reference(raw, false))
        .collect()
}

fn read_packages(text: &str, flags: &mut Vec<Flag>) -> Vec<Value> {
    let tasks = task_lines(text, TaskRead::Validate(flags));
    // Also a task without a tick keeps its package: a name beside it does not choose it again.
    let own = tasks.iter().filter(|task| !task.id.is_empty());
    let own: Vec<Value> = own.map(|task| task.id.clone().into()).collect();
    tasks
        .into_iter()
        .filter(|task| task.enabled)
        .map(|task| {
            let (reference, not) = if task.id.is_empty() {
                (map([("link", task.name.clone().into())]), own.clone())
            } else {
                (map([("id", task.id.into())]), Vec::new())
            };
            map([
                ("name", task.name.into()),
                ("package", reference),
                ("selection", task.selection),
                ("not", not.into()),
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

fn encounter_defaults(model: &mut Mapping) {
    model
        .entry(Value::from("sides"))
        .or_insert_with(|| default_sides().into());
    let limits = model.entry(Value::from("limits"));
    if let Value::Mapping(limits) = limits.or_insert_with(|| map([])) {
        limits.entry(Value::from("rounds")).or_insert(20.into());
    }
}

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
        model.insert("limits".into(), limits.into());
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
        model.remove("side_rules");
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
                    if let Some(id) = machine(at(Column::Note), "npc") {
                        member["npc_id"] = id.into();
                    }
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
                        // A copied slot gets its own key. Keep the person so the
                        // editor can report both rows and the DM can remove either.
                        extra.retain(|key, _| key.as_str() == Some("npc_id"));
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
                    let keys = model
                        .field("sides")
                        .as_mapping()
                        .into_iter()
                        .flat_map(Mapping::keys)
                        .filter_map(Value::as_str);
                    let side = super::sides::key(keys, side);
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
            let parsed = parsed.and_then(|value| {
                if let Some(row) = value.as_mapping()
                    && row.contains_key("npc_id")
                    && super::encounter_group::npc_id(row).is_none()
                {
                    return Err("Invalid NPC id".into());
                }
                Ok(value)
            });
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

fn rule_row<'a>(rules: &'a super::layout::Table, slot: &str) -> Option<&'a [Cell]> {
    rules
        .rows
        .iter()
        .map(Vec::as_slice)
        .find(|row| row.len() == 2 && rule_slot(&row[0].value, &row[1].value) == slot)
}

fn rule_line(entry: &Entry, row: &[Cell]) -> usize {
    row[1].line + entry.body_line.saturating_sub(1)
}

/// An unread choice has a row too, even when its name and id do not resolve.
pub fn rule_choice_line(entry: &Entry, slot: &str) -> Option<usize> {
    let rules = table(&entry.body, "Rule choices", RULES)?;
    Some(rule_line(entry, rule_row(&rules, slot)?))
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
            if limits.is_empty() {
                model.remove("limits");
            }
        }
        if model.get("sides") == Some(&Value::Mapping(default_sides())) {
            model.remove("sides");
            front.push(("splat_sides", None));
        } else if let Some(sides) = model.field("sides").as_mapping() {
            front.push((
                "splat_sides",
                Some(Value::Sequence(sides.keys().cloned().collect())),
            ));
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
            package.remove("not");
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
            super::yaml::words(&data)?
        ));
    }
    let after = formats::folded_data(&after);
    let checked = Entry::parse(&entry.path, &after)?;
    if canonical(&entry.fields) != canonical(&checked.fields) || !checked.flags.is_empty() {
        return Err("The written note does not read back to the same values.".into());
    }
    Ok(after)
}

pub(super) fn patch_parsed(
    text: &str,
    original: Entry,
    changes: &[(&str, Option<Value>)],
) -> Result<String, String> {
    let expected = formats::changed(&original, changes);
    let setting = |key: &str| {
        original.kind == "campaign"
            && formats::campaign_setting_key(key) == Some(key)
            && original.fields.contains_key(key)
    };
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
        if *key == "splat_rule_choices" {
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
                let found = table.as_ref().and_then(|rules| rule_row(rules, slot));
                let replacement = wanted.get(slot).map(|c| rule_value(slot, c));
                match (found, replacement) {
                    (Some(row), Some(value)) => {
                        after.replace_range(row[1].range.clone(), &cell(&value))
                    }
                    (Some(row), None) => after.replace_range(row[0].line_range(&after), ""),
                    (None, Some(value)) => {
                        let new = row(&[slot.into(), value]);
                        if let Some(t) = table {
                            let at = t.end(&after);
                            apply_table_edits(&mut after, vec![(at..at, new)]);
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
                for member in added {
                    lines.push_str(&row(&member_cells(member, group)));
                }
                patches.push((at..at, lines));
            }
            apply_table_edits(&mut after, patches);
            after = patch_fields(
                &after,
                &front
                    .into_iter()
                    .filter(|(key, _)| *key != model_key(group))
                    .collect::<Vec<_>>(),
            )?;
            after = patch_data(&after, &data)?;
        } else if setting(key) {
            formats::patch_campaign_setting(&mut after, key, value.as_ref())?;
        } else {
            after = patch_fields(&after, &[(*key, value.clone())])?;
        }
    }
    let checked = Entry::parse("note.md", &after)?;
    if canonical(&checked.fields) != canonical(&expected) {
        // A removed property can expose a second copy in the payload.
        let repeats: Vec<_> = changes
            .iter()
            .filter(|(key, value)| {
                value.is_none() && setting(key) && checked.fields.contains_key(*key)
            })
            .map(|(key, _)| format!("“{key}”"))
            .collect();
        if let Some((last, others)) = repeats.split_last() {
            return Err(if others.is_empty() {
                format!("{last} appears twice. Keep one copy and try again.")
            } else {
                format!(
                    "{} and {last} appear twice. Keep one copy of each.",
                    others.join(", ")
                )
            });
        }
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

/// A generated label follows a rename. Compare it with the old path, before
/// the target supplies a new path or changes the link to a package key.
fn custom_label<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    if let Some(link) = Inside::whole(raw) {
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
    let label = if table {
        custom_label(words(reference, "link"), &target.name).unwrap_or(&target.name)
    } else {
        &target.name
    };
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

pub struct RedirectedRoster {
    pub text: String,
    /// Ranges in the returned note where a prose redirect must leave links alone.
    pub protected: Vec<std::ops::Range<usize>>,
}

/// A folder copy can see fewer names than the reader that saved the roster.
pub enum RosterSource<'a> {
    Folder(&'a formats::Readable),
    Catalogue(&'a formats::Readable),
}

/// Redirect just the creature cells. Resolving a clone keeps the reader's
/// choice (including a backup ID) separate from the DM's exact link text.
/// A source switch must not fill in slot keys, HP or other untouched cells.
pub fn redirect_creatures(
    text: &str,
    source: RosterSource<'_>,
    mut redirect: impl FnMut(Option<&str>, Option<&str>) -> Result<Option<Value>, String>,
) -> Result<RedirectedRoster, String> {
    let mut expected = Entry::parse("note.md", text)?;
    let group = expected.kind == "encounter_group";
    let Some(owned) = owned_table(text, group) else {
        return Ok(RedirectedRoster {
            text: text.into(),
            protected: Vec::new(),
        });
    };
    let (entries, folder_only) = match source {
        RosterSource::Folder(entries) => (entries, true),
        RosterSource::Catalogue(entries) => (entries, false),
    };
    let mut resolved = expected.clone();
    resolve(&mut resolved, entries, text);
    let key = model_key(group);
    let list = if group { "members" } else { "roster" };
    let members = super::sequence(&resolved.fields[key], list);
    let rows: Vec<_> = owned.members(&resolved.flags).collect();
    if members.len() != rows.len() {
        return Err("Repair flagged table rows before saving this list.".into());
    }
    let mut edits = Vec::new();
    for (at, (row, member)) in rows.into_iter().zip(members).enumerate() {
        if member.get("party_slot").is_some() || member.get("creature").is_none() {
            continue;
        }
        let target = &member["creature"];
        let old = target["id"].as_str().or_else(|| target["key"].as_str());
        let value = &mut expected.fields[key][list][at]["creature"];
        // A name unique in this folder can also belong to a package creature.
        // Check the saved identity before the resolved name can replace it.
        if folder_only
            && ["id", "key"].into_iter().any(|field| {
                value[field]
                    .as_str()
                    .is_some_and(|saved| entries.identity(saved).is_none())
            })
        {
            continue;
        }
        if let Some(next) = redirect(old, value["link"].as_str())? {
            let place = owned
                .cell(row, Column::Creature)
                .ok_or("Creature cell not found")?;
            edits.push((place.range.clone(), cell(&show_reference(&next))));
            *value = next;
        }
    }
    if edits.is_empty() {
        return Ok(RedirectedRoster {
            text: text.into(),
            protected: owned.protected(text, &expected.flags),
        });
    }
    let mut after = text.to_owned();
    apply(&mut after, edits);
    let checked = Entry::parse("note.md", &after)?;
    if *checked.fields != *expected.fields || checked.flags != expected.flags {
        return Err("Edit changed another value. The file was kept.".into());
    }
    let table = owned_table(&after, group).ok_or("Member table not found")?;
    Ok(RedirectedRoster {
        protected: table.protected(&after, &checked.flags),
        text: after,
    })
}

pub fn write_resolved(text: &str, entries: &formats::Readable) -> Result<String, String> {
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
                        if kind != Some("creature")
                            || !raw.starts_with("[[") && package_label(&raw).is_none()
                        {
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
                let line = rule_line(entry, &row);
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
    let owned = owned_ranges(&entry.body, entry.kind == "encounter_group").into_iter();
    let edits: Vec<_> = owned.map(|range| (range, String::new())).collect();
    with_edits(&entry.body, &edits).trim().into()
}
pub fn with_prose(text: &str, notes: &str) -> Result<String, String> {
    let normalized = crate::normalise_line_endings(text);
    let notes = crate::normalise_line_endings(notes);
    let entry = Entry::parse("note.md", &normalized)?;
    let (front, body) = crate::split_note(&normalized).ok_or("Missing properties")?;
    let owned = owned_ranges(body, entry.kind == "encounter_group")
        .into_iter()
        .map(|r| body[r].to_owned())
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(format!("{front}\n{}\n\n{owned}", notes.trim()))
}

pub enum PackageLine<'a> {
    Only(&'a str),
    Blank,
    Item(&'a str),
    Prose,
}

pub fn package_line(raw: &str) -> PackageLine<'_> {
    let trimmed = raw.trim_start();
    let listed = super::written::bullet(trimmed);
    if raw.len() != trimmed.len()
        && let Some(only) = listed.and_then(|words| words.strip_prefix("Only:"))
    {
        return PackageLine::Only(only);
    }
    if trimmed.is_empty() || (trimmed.starts_with("%%") && trimmed.ends_with("%%")) {
        PackageLine::Blank
    } else if listed.is_some() {
        PackageLine::Item(trimmed)
    } else {
        PackageLine::Prose
    }
}

pub struct TaskParts<'a> {
    enabled: bool,
    pub name: &'a str,
    pub id: &'a str,
}

fn split_task(tail: &str) -> (&str, &str) {
    tail.rsplit_once(" ^").unwrap_or((tail, ""))
}

fn task_name(tail: &str) -> (&str, &str) {
    let (name, id) = split_task(tail);
    (name.trim(), id)
}

pub fn task_parts(item: &str) -> Result<TaskParts<'_>, String> {
    let enabled = match item.get(2..5) {
        Some("[x]" | "[X]") => true,
        Some("[ ]") => false,
        _ => return Err("Package task not read".to_owned()),
    };
    let tail = item
        .get(5..)
        .filter(|s| s.starts_with(char::is_whitespace))
        .ok_or("Package name not found")?;
    let (name, id) = task_name(tail);
    if name.is_empty() {
        return Err("Package name not found".into());
    }
    Ok(TaskParts { enabled, name, id })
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

struct PackageTask {
    name: String,
    id: String,
    lines: Vec<std::ops::Range<usize>>,
    only_line: Option<usize>,
    enabled: bool,
    selection: Value,
    tick: usize,
}

const MARKS: [char; 5] = ['*', '_', '~', '=', '`'];

/// Nested marks close in reverse order, as in `**_Guide_**`.
fn strip_closing<'a>(words: &'a str, marks: &str) -> Option<&'a str> {
    marks
        .chars()
        .try_fold(words, |text, ch| text.strip_suffix(ch))
}

/// Keep marks that belong to the title inside a pasted line.
fn inside_marks(words: &str) -> impl Iterator<Item = &str> {
    // Try the outer marks first. In _**[x]** **P**_ the two pairs of
    // bold marks belong to separate parts of the paste.
    (1..=3).filter_map(move |len| {
        let (open, body) = words.split_at_checked(len)?;
        if !open.chars().all(|c| MARKS.contains(&c)) {
            return None;
        }
        strip_closing(body, open).map(str::trim)
    })
}

/// A box and a name can each have marks inside another pair around the paste.
fn label_layers(name: &str) -> impl Iterator<Item = &str> {
    std::iter::once(name).chain(inside_marks(name))
}

/// Even an unfinished pair of marks can hide the name in a hand edit.
fn unmarked(words: &str) -> Option<&str> {
    let plain = words.trim_matches(MARKS);
    (plain.len() != words.len()).then_some(plain)
}

/// A known name can touch a box or a stray character, even with formatting.
fn name_follows(tail: &str, known: &impl Fn(&str) -> bool) -> bool {
    let (name, _) = task_name(tail);
    tail.starts_with(char::is_whitespace)
        || known(name)
        || unmarked(name).is_some_and(known)
        || title_hint(name, known).is_some()
}

/// A box can follow a list mark, a Markdown escape or a stray character,
/// but not the words of a sentence. Return whether it is clear and what follows.
fn misplaced_box<'a>(line: &'a str, known: &impl Fn(&str) -> bool) -> Option<(bool, &'a str)> {
    // Only peel the outer marks here if they include the list mark.
    // The tick and name can each have their own pair of marks.
    let line = inside_marks(line)
        .find_map(super::written::bullet)
        .unwrap_or(line);
    let (at, _) = line.match_indices('[').find(|&(at, _)| {
        line[at + 1..]
            .trim_start()
            .starts_with(['x', 'X', ']', '\\'])
    })?;
    let (prefix, task) = line.split_at(at);
    let (tick, name) = task[1..].split_once(']')?;
    let tick = tick.strip_suffix('\\').unwrap_or(tick);
    if !matches!(tick.trim(), "" | "x" | "X") {
        return None;
    }
    let emphasis = &prefix[prefix.trim_end_matches(MARKS).len()..];
    let name = emphasis
        .chars()
        .rev()
        .try_fold(name, |text, ch| text.strip_prefix(ch))
        .or_else(|| strip_closing(name, emphasis))
        .unwrap_or(name);
    // In [ ]Xanathar the X belongs to the name, even after a second box.
    let separated = name_follows(name, known);
    let without_tick = name
        .strip_prefix(['x', 'X'])
        .filter(|_| tick == " " && !separated);
    let outside = without_tick.is_some() || tick == " " && prefix.ends_with(['x', 'X']);
    let name = without_tick.unwrap_or(name);
    if !outside && !separated && !matches!(prefix, "-" | "+" | "*") {
        return None;
    }
    let mark = prefix.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '+' | '>' | '\\') || MARKS.contains(&c)
    });
    let numbered = mark
        .strip_suffix(['.', ')'])
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    (numbered || mark.chars().count() <= 1).then_some((tick == " " && !outside, name))
}

/// In a list item without a tick, a link can be part of a sentence.
/// A doubled tick or two adjacent links can still be a damaged choice.
fn link_in_prose(label: &str) -> bool {
    if !label.starts_with("[[") {
        return label.contains('[');
    }
    let Some((link, _)) = super::uses::link_spans(label, "[[").next() else {
        return false;
    };
    let (first, after) = label.split_at(link.end);
    !first.eq_ignore_ascii_case("[[x]]")
        && !after.is_empty()
        && !after.trim_start().starts_with("[[")
}

/// Try literal names first. If the words form a title, keep them together
/// for the return check, even when the first word looks like a tick.
fn past_mark<'a>(name: &'a str, rest: Option<&'a str>, known: &impl Fn(&str) -> bool) -> &'a str {
    let Some(rest) = rest else { return name };
    label_layers(name)
        .find(|inner| known(inner))
        .or_else(|| title_hint(name, known).map(|_| name))
        .unwrap_or(rest.trim())
}

fn pasted_tick<'a>(name: &'a str, known: &impl Fn(&str) -> bool) -> Option<&'a str> {
    if let Some((_, words)) = misplaced_box(name, known) {
        return Some(words);
    }
    if let Some((first, rest)) = name.split_once(char::is_whitespace)
        && inside_marks(first).any(|token| matches!(token, "x" | "X" | "-" | "+" | "*"))
    {
        return Some(rest);
    }
    name.strip_prefix(['x', 'X'])
        .filter(|rest| rest.starts_with(char::is_whitespace) || rest.starts_with('['))
}

/// Look for the tick and the bullet before removing marks from the title.
fn marked_label<'a>(name: &'a str, known: &impl Fn(&str) -> bool) -> Option<&'a str> {
    let tick = label_layers(name).find_map(|layer| pasted_tick(layer, known));
    let label = past_mark(name, tick, known);
    let bullet = label_layers(label).find_map(super::written::bullet);
    let label = past_mark(label, bullet, known);
    let plain = past_mark(label, unmarked(label), known);
    (plain != name).then_some(plain)
}

/// Emphasis on one word can be the only sign of a damaged choice.
/// A literal title or a link to a known package still takes priority.
fn title_hint(name: &str, known: &impl Fn(&str) -> bool) -> Option<String> {
    // A stray mark beside a link must come off before we read its target.
    if !name.contains(MARKS) || known(name) || !clear_label(name, known) {
        return None;
    }
    // Keep punctuation after a marked word and underscores inside a word.
    let boundary = |c: char| !c.is_alphanumeric() && !MARKS.contains(&c);
    let mut title = String::with_capacity(name.len());
    let mut start = 0;
    for (at, separator) in name.match_indices(boundary) {
        title.push_str(name[start..at].trim_matches(MARKS));
        title.push_str(separator);
        start = at + separator.len();
    }
    title.push_str(name[start..].trim_matches(MARKS));
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    known(&title).then_some(title)
}

/// Only a character touching the box can be stray. Leave brackets for the link check.
fn after_tick(tail: &str, known: impl Fn(&str) -> bool) -> &str {
    let stray = |c: char| !c.is_whitespace() && !matches!(c, '[' | ']');
    let rest = tail.strip_prefix(stray).filter(|s| name_follows(s, &known));
    let name = past_mark(tail.trim(), rest, &known);
    marked_label(name, &known).unwrap_or(name)
}

/// A rejected task can still name its package. A clear box never chooses it.
fn damaged_task(line: &str, known: impl Fn(&str) -> bool) -> Option<(&str, &str)> {
    let listed = super::written::bullet(line);
    let task = listed.unwrap_or(line).trim();
    let (label, id) = task_name(task);
    let id = id.trim();
    if let Some((clear, name)) = label_layers(task).find_map(|layer| misplaced_box(layer, &known)) {
        if clear {
            return None;
        }
        if known(label) {
            return Some((label, id));
        }
        // Keep the space after the tick for the stray-character check, but
        // compare names without the ID. Formatting can enclose the ID too.
        let (name, id) = split_task(name);
        let name = after_tick(name, known);
        return Some((name, id.trim_end_matches(MARKS).trim()));
    }
    if listed.is_none() || task.starts_with("[ ]") {
        return None;
    }
    if Uuid::parse_str(id).is_ok() || known(label) {
        return Some((label, id));
    }
    if let Some(("(x)" | "(X)" | "{x}" | "{X}", name)) = label.split_once(char::is_whitespace) {
        return Some((name.trim_start(), id));
    }
    // A space can be inside the tick. Do not borrow the closing bracket of a link.
    let mark = label.strip_prefix('[').unwrap_or(label);
    let name = if let Some((tick, name)) = mark.split_once(']')
        && !tick.contains('[')
    {
        after_tick(name, known)
    } else if label.starts_with('[') && !mark.starts_with('[') {
        mark.trim_start()
            .split_once(char::is_whitespace)
            .map_or("", |(_, name)| name.trim())
    } else if link_in_prose(label) {
        return None;
    } else {
        label
    };
    Some((name, id))
}

#[derive(Default)]
pub struct PackageFaults {
    /// An accepted task with an ID decides the choice even when unticked. A damaged task
    /// with the same ID puts that choice in doubt.
    pub ids: BTreeMap<Uuid, Option<String>>,
    /// A damaged name can be an alias. A missing name can mean any package.
    pub names: Vec<(Option<String>, String)>,
    /// The active Only line by task ID or, for a named task, its exact label.
    pub only_lines: BTreeMap<String, usize>,
}

/// A title can include bracketed words anywhere. A bare pair of brackets,
/// nesting or an unmatched bracket can still be a damaged package link.
fn clear_label(name: &str, known: &impl Fn(&str) -> bool) -> bool {
    let target = Inside::whole(name).map_or(name, |link| link.target).trim();
    if !target.contains(['[', ']']) || known(name) {
        return !target.is_empty();
    }
    let mut group = false;
    let mut title = false;
    for (at, c) in target.char_indices() {
        match c {
            '[' if !group => group = true,
            // Tags and separators can precede a link. Title words end the search.
            ']' if group && !title && starts_destination(&target[at + 1..]) => return false,
            ']' if group => group = false,
            '[' | ']' => return false,
            _ if !group && c.is_alphanumeric() => title = true,
            _ => {}
        }
    }
    title && !group
}

/// A space can split a link. If the destination still touches its label,
/// either parenthesis can be missing.
fn starts_destination(after: &str) -> bool {
    after.trim_start().starts_with('(')
        || !after.starts_with(char::is_whitespace)
            && after.chars().find(|&c| matches!(c, '(' | ')' | '[' | ']')) == Some(')')
}

/// Hints for a return never choose a package, change its warnings or make a task editable.
pub fn package_faults(text: &str, path: &str, known: impl Fn(&str) -> bool) -> PackageFaults {
    const CHECK_MARKS: &str = "Check the marks around the package name.";
    let mut result = PackageFaults::default();
    let mut inspect = |line, message: Option<&str>, (name, id): (&str, &str)| {
        // An extra mark or an ID without its separator becomes part of the name.
        let (name, id, message) = if message.is_none()
            && let Some((label, suffix)) = name.rsplit_once(char::is_whitespace)
            && Uuid::parse_str(suffix).is_ok()
            && !known(name)
        {
            (
                label.trim_end(),
                suffix,
                Some("Add ^ before the package ID."),
            )
        } else if message.is_none()
            && let Some((label, suffix)) = name.rsplit_once('^')
            && !suffix.contains(['[', ']'])
            && !known(name)
        {
            (
                label.trim_end(),
                suffix.trim(),
                Some("Check the space before the package ID."),
            )
        } else if message.is_none()
            && let Some(label) = marked_label(name, &known)
        {
            (label, id, Some(CHECK_MARKS))
        } else {
            (name, id, message)
        };
        let id = Uuid::parse_str(id).ok();
        let clear = id.is_some() || clear_label(name, &known);
        let title = if id.is_none() && clear {
            title_hint(name, &known)
        } else {
            None
        };
        let message = message.or(title.as_ref().map(|_| CHECK_MARKS));
        if clear && message.is_none() {
            return;
        }
        let words = super::layout::cause_words(message.unwrap_or("Check the package link."));
        let why = format!("{path}, line {line}. {words}");
        if let Some(id) = id {
            result.ids.insert(id, Some(why));
        } else {
            let name = clear.then(|| title.unwrap_or_else(|| name.to_owned()));
            result.names.push((name, why));
        }
    };
    let tasks = task_lines(text, TaskRead::Review(&mut inspect, &known));
    for task in tasks {
        let id = Uuid::parse_str(&task.id).ok();
        if let Some(id) = id {
            result.ids.entry(id).or_default();
        }
        if task.enabled
            && let Some(line) = task.only_line
        {
            let key = id.map_or(task.name, |id| id.to_string());
            result.only_lines.insert(key, line);
        }
    }
    result
}

/// A checked name or a damaged choice, with its line and any warning from the reader.
type TaskReview<'a> = dyn FnMut(usize, Option<&str>, (&str, &str)) + 'a;

enum TaskRead<'a> {
    Edit,
    Validate(&'a mut Vec<Flag>),
    Review(&'a mut TaskReview<'a>, &'a dyn Fn(&str) -> bool),
}

fn task_lines(text: &str, mut read: TaskRead<'_>) -> Vec<PackageTask> {
    let mut tasks: Vec<PackageTask> = Vec::new();
    let strict = !matches!(read, TaskRead::Edit);
    let review = match &read {
        TaskRead::Review(_, known) => Some(*known),
        _ => None,
    };
    let mut seen = BTreeSet::new();
    let mut open = false;
    for cell in package_section_lines(text) {
        let mut warn = |message, owner: Option<(&str, &str)>| match &mut read {
            TaskRead::Edit => {}
            TaskRead::Validate(flags) => flags.push(Flag::new(cell.line, message)),
            TaskRead::Review(inspect, _) => {
                if let Some(owner) = owner {
                    inspect(cell.line, Some(&message), owner);
                }
            }
        };
        match package_line(&cell.value) {
            PackageLine::Only(only) => {
                if !open {
                    warn("Only: needs a package task first.".into(), None);
                    continue;
                }
                let task = tasks.last_mut().unwrap();
                task.lines.push(cell.range);
                task.only_line = Some(cell.line);
                if strict {
                    let entries = only_references(only.trim()).unwrap_or_else(|message| {
                        let owner = task
                            .enabled
                            .then_some((task.name.as_str(), task.id.as_str()));
                        warn(message, owner);
                        Vec::new()
                    });
                    task.selection =
                        map([("mode", "selected".into()), ("entries", entries.into())]);
                }
            }
            PackageLine::Blank => {}
            PackageLine::Prose => {
                open = false;
                let Some(known) = review else { continue };
                if let Some(owner) = damaged_task(cell.value.trim(), known) {
                    warn(
                        "Check the list mark and the space before the package tick.".into(),
                        Some(owner),
                    );
                }
            }
            PackageLine::Item(item) => {
                let parsed = if strict {
                    listed_task(item, &mut seen)
                } else {
                    task_parts(item)
                };
                open = parsed.is_ok();
                match parsed {
                    Ok(task) => {
                        if let TaskRead::Review(inspect, _) = &mut read
                            && task.enabled
                            && task.id.is_empty()
                        {
                            inspect(cell.line, None, (task.name, task.id));
                        }
                        let start = cell.range.start + cell.value.len() - item.len();
                        tasks.push(PackageTask {
                            name: task.name.into(),
                            id: task.id.into(),
                            enabled: task.enabled,
                            lines: vec![cell.range],
                            only_line: None,
                            tick: start + 3,
                            selection: map([("mode", "all".into())]),
                        });
                    }
                    Err(message) => {
                        let owner = review.and_then(|known| damaged_task(item, known));
                        warn(message, owner);
                    }
                }
            }
        }
    }
    tasks
}

/// What an act does to the task of one package.
#[derive(Clone, Copy)]
pub enum Take<'a> {
    Nothing,
    All,
    /// These entries, and one more.
    Also(Uuid),
    /// These entries of the package. A link that is not to an entry of the package stays.
    Only {
        entries: &'a [Uuid],
        own: &'a dyn Fn(Uuid) -> bool,
    },
}

/// The campaign's text after an act on one package, and the words of its task before and after.
pub struct Taken {
    pub text: String,
    pub row: [String; 2],
}

pub fn two_tasks(name: &str) -> String {
    format!("Campaign.md has two tasks for “{name}”. Keep one.")
}

fn whole_lines(text: &str) -> String {
    let mut text = crate::normalise_line_endings(text).into_owned();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

impl PackageTask {
    /// The task from its first line to its last, with the lines of the DM between them.
    fn span(&self) -> std::ops::Range<usize> {
        self.lines[0].start..self.lines[self.lines.len() - 1].end
    }
}

/// The tasks that have the ID of the package. Without one: those with no ID and a name that can mean it.
fn tasks_of(
    text: &str,
    (id, name): (Option<Uuid>, &str),
    entries: &formats::Readable,
) -> Vec<PackageTask> {
    let mut tasks = task_lines(text, TaskRead::Edit);
    tasks.retain(|task| match (task.id.as_str(), id) {
        ("", Some(id)) => entries.can_mean(&task.name, id),
        ("", None) => task.name == name,
        (known, id) => id.is_some() && Uuid::parse_str(known).ok() == id,
    });
    if tasks.iter().any(|task| !task.id.is_empty()) {
        tasks.retain(|task| !task.id.is_empty());
    }
    tasks
}

/// The one task of a package, for an act on it. Two of them are for the DM to sort out. A package
/// that Splat cannot use can have other names in its file than the one in Settings. So a task without
/// an ID has no known owner while another package can have its name too.
fn task_of(
    text: &str,
    package: (Option<Uuid>, &str),
    names: &PackageNames,
) -> Result<Option<PackageTask>, String> {
    let mut tasks = tasks_of(text, package, &names.known);
    let named = |task: &PackageTask| task.id.is_empty();
    let mut unknown = task_lines(text, TaskRead::Edit);
    unknown.retain(|task| tasks.is_empty() && !names.known.is_package(&task.name));
    for unusable in &names.unusable {
        let own = package.0 == Some(unusable.id);
        let mut unclear = if own { &unknown } else { &tasks }.iter();
        let lost = unclear.find(|task| named(task));
        if let Some(task) = lost {
            return Err(no_owner(&task.name, unusable));
        }
    }
    tasks.retain(|task| {
        !named(task) || package.0.is_none() || names.known.package(&task.name) == package.0
    });
    if let [task] = tasks.as_slice()
        && named(task)
        && let Some(id) = package.0
    {
        names
            .check_alias(id, &task.name)
            .map_err(|fault| no_owner(&task.name, &fault))?;
    }
    match tasks.len() {
        0 | 1 => Ok(tasks.pop()),
        _ => Err(two_tasks(package.1)),
    }
}

fn no_owner(task: &str, Unusable { name, repair, .. }: &Unusable) -> String {
    let task = formats::Readable::bare(task);
    format!(
        "Splat cannot read “{name}”, so it does not know which package “{task}” in Campaign.md means. {repair}, or add the ID in Campaign.md."
    )
}

/// The words of every task that can be the one of a package.
pub fn package_words(
    text: &str,
    package: (Option<Uuid>, &str),
    entries: &formats::Readable,
) -> String {
    let text = whole_lines(text);
    let tasks = tasks_of(&text, package, entries);
    tasks.iter().map(|task| &text[task.span()]).collect()
}

/// Change the task of one package and no other word. `name` has the words of a task without
/// a package that Splat knows, and the label of a new task.
pub fn take_package(
    text: &str,
    (id, name): (Option<Uuid>, &str),
    take: Take,
    entries: &formats::Readable,
    names: &PackageNames,
) -> Result<Taken, String> {
    let text = whole_lines(text);
    let task = task_of(&text, (id, name), names)?;
    let link = |id: &Uuid| {
        let reference = map([("id", id.to_string().into())]);
        match entries.entry(*id) {
            Some(entry) => resolved_link(entry, &reference, false),
            None => show_reference(&reference),
        }
    };
    let new = match &take {
        Take::Also(entry) => std::slice::from_ref(entry),
        Take::Only { entries, .. } => entries,
        Take::Nothing | Take::All => &[],
    };
    let Some(task) = task else {
        if matches!(take, Take::Nothing | Take::Only { entries: [], .. }) {
            let row = Default::default();
            return Ok(Taken { text, row });
        }
        let id = id.ok_or("Package needs an id")?;
        let mut row = format!("- [x] {} ^{id}\n", cell(name));
        if !new.is_empty() {
            let links: Vec<_> = new.iter().map(link).collect();
            row.push_str(&format!("  - Only: {}\n", links.join(", ")));
        }
        let text = with_new_row(text, &row);
        return Ok(Taken {
            text,
            row: [String::new(), row],
        });
    };
    let (children, all) = (&task.lines[1..], task.enabled && task.lines.len() == 1);
    let mut patches = Vec::new();
    let mut on = true;
    match take {
        Take::Nothing => on = false,
        Take::Also(_) if all => {}
        Take::All => patches.extend(children.iter().map(|line| (line.clone(), String::new()))),
        Take::Also(_) | Take::Only { .. } => {
            // The last line counts. An unchecked task has no choice that an act can add to.
            let line = children.last().map(|line| {
                let words = text[line.clone()].trim_end_matches('\n');
                let only = match package_line(words) {
                    PackageLine::Only(only) => only,
                    _ => "",
                };
                let at = line.start + words.len() - only.len();
                (at..at + only.trim_end().len(), only.trim())
            });
            let unchecked = |_: Uuid| !task.enabled;
            let own = match take {
                Take::Only { own, .. } => own,
                _ => &unchecked,
            };
            let wanted: BTreeSet<_> = new.iter().copied().collect();
            let mut there = BTreeSet::new();
            let mut links = Vec::new();
            let mut changed = false;
            for link in only_links(line.as_ref().map_or("", |line| line.1))? {
                let reference = read_reference(link, false)?;
                let known = ["id", "key", "link"].map(|key| reference[key].as_str());
                let known = known.into_iter().flatten().next();
                let known = known.and_then(|known| {
                    let found = entries.resolve(known, |_| true).ok();
                    found.or_else(|| Uuid::parse_str(known).ok())
                });
                there.extend(known);
                match known.is_some_and(|id| own(id) && !wanted.contains(&id)) {
                    true => changed = true,
                    false => links.push(link.to_owned()),
                }
            }
            for id in new.iter().filter(|id| !there.contains(*id)) {
                changed = true;
                links.push(link(id));
            }
            on = !links.is_empty();
            match line {
                Some((range, _)) if on && changed => {
                    patches.push((range, format!(" {}", links.join(", "))));
                }
                None if on => {
                    let at = task.lines[0].end;
                    patches.push((at..at, format!("  - Only: {}\n", links.join(", "))));
                }
                _ => {}
            }
        }
    }
    if task.enabled != on {
        let tick = if on { "x" } else { " " };
        patches.push((task.tick..task.tick + 1, tick.to_owned()));
    }
    let span = task.span();
    let (before, tail) = (text[span.clone()].to_owned(), text.len() - span.end);
    let mut after = text;
    apply(&mut after, patches);
    let row = [before, after[span.start..after.len() - tail].to_owned()];
    Ok(Taken { text: after, row })
}

fn with_new_row(mut text: String, row: &str) -> String {
    if !super::layout::content_lines(&text)
        .iter()
        .any(|line| line.value.trim().eq_ignore_ascii_case("## Packages"))
    {
        let at = package_list_end(&text);
        text.insert_str(at, "\n## Packages\n");
    }
    text.insert_str(package_list_end(&text), row);
    text
}

/// Exchange the words of the one task of a package, for an Undo or a Redo. None: the task does
/// not have the words that the act left.
pub fn swap_package_row(
    now: &str,
    package: (Option<Uuid>, &str),
    [from, to]: [&str; 2],
    names: &PackageNames,
) -> Result<Option<String>, String> {
    let mut now = whole_lines(now);
    let Some(span) = task_of(&now, package, names)?.map(|task| task.span()) else {
        return Ok(from.is_empty().then(|| with_new_row(now, to)));
    };
    let same = now[span.start..].starts_with(from) && span.len() <= from.len();
    if from.is_empty() || !same {
        return Ok(None);
    }
    now.replace_range(span.start..span.start + from.len(), to);
    Ok(Some(now))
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
    // A blank line before the heading stays between the list and the heading.
    let before = |cell: &super::layout::Cell| {
        let at = cell.range.start;
        at - usize::from(text[..at].ends_with("\n\n"))
    };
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
            String::from(super::read_changes("HP lots", "", "", None).unwrap_err()),
            "The change “HP lots” was not read. Use a number, such as HP +5."
        );
    }
}
