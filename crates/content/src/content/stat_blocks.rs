//! Human-readable stat tables. The table is the sole source of printed values.
use super::{
    Entry, Mapping, Value,
    layout::{self, Document, Flag, FlagKind, Section, Table},
};
use super::{
    Yaml,
    creature_filter::{RARITIES, SIZES, TYPES},
};
use crate::markdown_events::offset_events;
use pulldown_cmark::{Event, HeadingLevel, Options, Tag, TagEnd};
use std::ops::Range;

const ABILITY_HEADERS: &[&str] = &["Ability", "Score", "Mod", "Save"];
const ABILITIES: &[(&str, &str, &str)] = &[
    ("Str", "strength", "save_strength"),
    ("Dex", "dexterity", "save_dexterity"),
    ("Con", "constitution", "save_constitution"),
    ("Int", "intelligence", "save_intelligence"),
    ("Wis", "wisdom", "save_wisdom"),
    ("Cha", "charisma", "save_charisma"),
];

// The printed name and aliases, the stat key, and the key for any prose.
type Vital = (&'static [&'static str], &'static str, &'static str);
const NUMBER_ROWS: &[Vital] = &[
    (&["Armor Class", "AC"], "armor_class", "armor_class_text"),
    (&["Hit Points", "HP"], "max_hp", "hit_points_text"),
    (&["Initiative"], "initiative", ""),
];
const SPEED_ROW: Vital = (&["Speed"], "speed", "movement_text");
const CHALLENGE_NAMES: &[&str] = &["Challenge", "CR"];

fn vitals() -> impl Iterator<Item = Vital> {
    NUMBER_ROWS.iter().copied().chain([SPEED_ROW])
}

fn aliases() -> impl Iterator<Item = (&'static str, &'static str)> {
    NUMBER_ROWS
        .iter()
        .map(|(names, _, _)| *names)
        .chain([CHALLENGE_NAMES])
        .filter_map(|names| Some((names[0], *names.get(1)?)))
}

const DETAILS: &[(&str, &str)] = &[
    ("Skills", "skills_text"),
    ("Saving Throws", "saving_throws_text"),
    ("Senses", "senses_text"),
    ("Languages", "languages_text"),
    ("Gear", "gear_text"),
    ("Resistances", "resistances_text"),
    ("Immunities", "immunities_text"),
    ("Vulnerabilities", "vulnerabilities_text"),
    // The 2024 Monster Manual prints this under the stat block; the SRD does not.
    ("Habitat", "habitat_text"),
];
fn creature_rows() -> impl Iterator<Item = &'static str> {
    ["Size", "Type", "Alignment"]
        .into_iter()
        .chain(vitals().map(|(names, _, _)| names[0]))
        .chain([CHALLENGE_NAMES[0]])
}

const SPELL_ROWS: &[(&str, &str)] = &[
    ("Level", "level"),
    ("School", "school"),
    ("Classes", "classes"),
    ("Casting Time", "casting_time"),
    ("Range", "range"),
    ("Components", "components"),
    ("Duration", "duration"),
];
const ITEM_ROWS: &[(&str, &str)] = &[
    ("Type", "category"),
    ("Rarity", "rarity"),
    ("Attunement", "equipment"),
];
fn row_names(kind: &str) -> Vec<&'static str> {
    match kind {
        "creature" => creature_rows().chain(DETAILS.iter().map(|r| r.0)).collect(),
        "spell" => SPELL_ROWS.iter().map(|r| r.0).collect(),
        _ => ITEM_ROWS.iter().map(|r| r.0).collect(),
    }
}
pub fn owns(kind: &str, character: bool) -> bool {
    !character && ["creature", "spell", "item"].contains(&kind)
}
fn roots(kind: &str) -> &'static [&'static str] {
    match kind {
        "creature" => &["splat_creature", "splat_stats"],
        "spell" => &["splat_spell"],
        "item" => &["splat_item"],
        _ => &[],
    }
}
fn section(kind: &str) -> &'static str {
    match kind {
        "creature" => "Stat block",
        "spell" => "Spell",
        _ => "Item",
    }
}
fn headers(kind: &str) -> &'static [&'static str] {
    if kind == "creature" {
        &["Stat", "Value"]
    } else {
        &["Field", "Value"]
    }
}
fn stat_section<'a>(source: &'a str, kind: &str) -> Option<Section<'a>> {
    Document::new(source).section_at_level(section(kind), Some(HeadingLevel::H2))
}
fn stat_table(source: &str, kind: &str, head: &[&str]) -> Option<Table> {
    stat_section(source, kind)?.table(head)
}

fn stat(map: &mut Mapping, key: &str, value: i64) {
    map.insert(key.into(), super::map([("value", value.into())]));
}
fn number(raw: &str, signed: bool) -> Result<i64, String> {
    let token = raw.split_whitespace().next().unwrap_or("");
    if signed && !token.starts_with(['+', '-', '−']) {
        return Err("needs a signed number".into());
    }
    token
        .replace('−', "-")
        .parse::<i64>()
        .map_err(|_| "needs a number first".into())
}
fn read(table: &Table, names: &[&str], flags: &mut Vec<Flag>) -> Option<String> {
    // Treat aliases as the same row, so the first occurrence always wins.
    table
        .read_any(names, 1, flags, |v| Ok(v.replace("\\|", "|")))
        .filter(|v| !v.is_empty())
}
fn printed_row<'a>(table: &'a Table, name: &str) -> Option<&'a [layout::Cell]> {
    let alias = aliases()
        .chain(ABILITIES.iter().map(|r| (r.0, r.1)))
        .find_map(|(label, alias)| (label == name).then_some(alias));
    table.row_any(&[name, alias.unwrap_or(name)])
}

fn checked<T>(
    raw: Option<String>,
    name: &str,
    table: &Table,
    flags: &mut Vec<Flag>,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Option<T> {
    let raw = raw?;
    match parse(&raw) {
        Ok(v) => Some(v),
        Err(message) => {
            let line = printed_row(table, name).map_or(table.header[0].line, |r| r[0].line);
            let fix = match (name, message.as_str()) {
                // Hit Points often holds a note after the number, so the hint shows that shape.
                ("Hit Points", "needs a number first") => {
                    "Start with a number, such as 22 (4d8 + 4).".to_owned()
                }
                (_, "needs a number first") => "Use a number first.".to_owned(),
                (_, message) => format!(
                    "Use {}.",
                    message
                        .strip_prefix("needs ")
                        .unwrap_or(message)
                        .trim_end_matches('.')
                ),
            };
            let field = match name {
                "Hit Points" => layout::Field::HitPoints,
                "Rarity" => layout::Field::Rarity,
                _ => layout::Field::Other,
            };
            flags.push(Flag::unread(field, line, name, &raw, &fix));
            None
        }
    }
}
fn text(map: &mut Mapping, key: &str, value: Option<String>) {
    if let Some(v) = value {
        map.insert(key.into(), v.into());
    }
}
fn signed(n: i64) -> String {
    format!("{n:+}")
}
fn val<'a>(fields: &'a Mapping, root: &str, key: &str) -> Option<&'a Value> {
    fields.get(root)?.get(key)
}
fn string(fields: &Mapping, root: &str, key: &str) -> String {
    val(fields, root, key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .into()
}

pub fn stat_value<'a>(fields: &'a Mapping, key: &str) -> Option<&'a Value> {
    val(fields, "splat_stats", key)?.get("value")
}

pub(super) fn numeric(fields: &Mapping, key: &str) -> Option<i64> {
    stat_value(fields, key)?.as_i64()
}

pub(super) fn without_marked_stats(text: &str, kind: &str) -> String {
    // Only a marker naming one of these roots changes the text. Most notes have none,
    // and two full Markdown parses would find nothing.
    if !roots(kind).iter().any(|root| {
        text.contains(format!("path={root} ").as_str())
            || text.contains(format!("path={root}/").as_str())
    }) {
        return text.to_owned();
    }
    let mut ranges = Vec::new();
    let mut pending = None;
    let mut heading = None;
    let mut touched = std::collections::HashSet::new();
    for (event, range) in offset_events(text, Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                heading = Some(text[range].trim().trim_start_matches('#').trim().to_owned());
            }
            Event::Html(ref raw)
                if raw.starts_with("<!-- splat:")
                    && roots(kind).iter().any(|root| {
                        raw.contains(&format!("path={root} "))
                            || raw.contains(&format!("path={root}/"))
                    }) =>
            {
                pending = Some(range.start);
                if let Some(heading) = &heading {
                    touched.insert(heading.clone());
                }
            }
            Event::End(TagEnd::Table) | Event::End(TagEnd::CodeBlock) => {
                if let Some(start) = pending.take() {
                    ranges.push(start..range.end);
                }
            }
            _ => {}
        }
    }
    let mut out = text.to_owned();
    for range in ranges.into_iter().rev() {
        out.replace_range(range, "");
    }
    let headings: Vec<_> = offset_events(&out, Options::empty())
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::Heading { .. })).then_some(range)
        })
        .collect();
    for (index, range) in headings.iter().enumerate().rev() {
        let end = headings.get(index + 1).map_or(out.len(), |next| next.start);
        let name = out[range.clone()].trim().trim_start_matches('#').trim();
        if touched.contains(name) && out[range.end..end].trim().is_empty() {
            out.replace_range(range.clone(), "");
        }
    }
    out
}

const PRINTED_BLOCK: &str = "> [!quote]- Printed stat block (not read; edit the table above)";

pub(super) fn fold_printed_stats(text: &str) -> String {
    let Some(source) =
        Document::new(text).section_at_level("Source text", Some(pulldown_cmark::HeadingLevel::H2))
    else {
        return text.into();
    };
    let source = source.range();
    let mut ranges = Vec::new();
    let mut offset = source.start;
    for raw in text[source].split_inclusive('\n') {
        let line = raw.trim().trim_end_matches('\\').trim();
        if line.starts_with('#') {
            break;
        }
        let plain = line.replace('*', "");
        let identity = plain.split_once(' ').is_some_and(|(size, rest)| {
            identity_value("size", size).is_some()
                && identity_value(
                    "type",
                    rest.split_whitespace()
                        .next()
                        .unwrap_or(rest)
                        .trim_end_matches(','),
                )
                .is_some()
        });
        let stat = plain.starts_with("MOD SAVE")
            || vitals()
                .flat_map(|(names, _, _)| names.iter().copied())
                .chain(CHALLENGE_NAMES.iter().copied())
                .chain(ABILITIES.iter().map(|&(short, ..)| short))
                .chain(
                    DETAILS
                        .iter()
                        .filter_map(|&(name, _)| (name != "Habitat").then_some(name)),
                )
                .any(|name| {
                    plain
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with(' '))
                });
        if identity || stat {
            if let Some(last) = ranges
                .last_mut()
                .filter(|last: &&mut Range<usize>| last.end == offset)
            {
                last.end += raw.len();
            } else {
                ranges.push(offset..offset + raw.len());
            }
        }
        offset += raw.len();
    }
    let mut out = text.to_owned();
    for range in ranges.into_iter().rev() {
        let quote = text[range.clone()]
            .lines()
            .map(|line| format!("> {line}\n"))
            .collect::<String>();
        out.replace_range(range, &format!("{PRINTED_BLOCK}\n{quote}\n"));
    }
    out
}

pub fn read_tables(kind: &str, source: &str, fields: &mut Mapping, flags: &mut Vec<Flag>) {
    let mut parsed = Mapping::new();
    let block = stat_section(source, kind);
    let markers: Vec<_> = block
        .as_ref()
        .filter(|_| source.contains("%% splat "))
        .into_iter()
        .flat_map(|s| metadata(source, s))
        .map(|(_, k, v)| (k, v))
        .collect();
    for root in roots(kind) {
        if fields.remove(*root).is_some()
            || (source.contains(&format!("path={root} "))
                || source.contains(&format!("path={root}/")))
        {
            let line = source
                .lines()
                .position(|l| l.contains(root))
                .map_or(1, |i| i + 1);
            flags.push(Flag::new(line, "Unused data ignored".into()));
        }
        parsed.insert((*root).into(), Value::Mapping(Mapping::new()));
    }
    if let Some(block) = block
        && let Some(ref table) = block.table(headers(kind))
    {
        let has = |key: &str| {
            markers
                .iter()
                .any(|&(k, v)| k == "shape" && v.split(',').any(|word| word == key))
        };
        match kind {
            "creature" => creature(
                table,
                block.table(ABILITY_HEADERS),
                markers.contains(&("reward", "printed")),
                &mut parsed,
                flags,
                has,
            ),
            "spell" => spell(table, &mut parsed, flags, has),
            _ => item(table, &mut parsed, flags, has),
        }
    } else {
        flags.push(Flag::new(
            source
                .lines()
                .position(|l| l.eq_ignore_ascii_case(&format!("## {}", section(kind))))
                .map_or(1, |i| i + 1),
            format!("{} table not found; values not set", section(kind)),
        ));
    }
    // Extras hold only mechanics the printed tables cannot express. A stale
    // copy of a table-owned key is flagged, never used as a fallback.
    for root in roots(kind) {
        let extra_key = format!("{root}_extras");
        if let Some(Value::Mapping(mut extra)) = fields.remove(extra_key.as_str()) {
            reject_owned(&mut extra, root, flags);
            let target = parsed.get_mut(*root).unwrap().as_mapping_mut().unwrap();
            merge_extra(target, extra);
        }
    }
    for (k, paths) in markers {
        if k == "omit" {
            for path in paths.split(',').filter(|p| OPTIONAL_PATHS.contains(p)) {
                remove_optional(&mut parsed, path);
            }
        }
    }
    fields.extend(parsed);
}

fn metadata<'a>(
    source: &'a str,
    block: &Section<'_>,
) -> impl Iterator<Item = (Range<usize>, &'a str, &'a str)> + use<'a> {
    let range = block.range();
    offset_events(&source[range.clone()], Options::empty()).filter_map(move |(event, span)| {
        if !matches!(event, Event::Start(Tag::Paragraph)) {
            return None;
        }
        let at = range.start + span.start..range.start + span.end;
        let (key, value) = source[at.clone()]
            .trim()
            .strip_prefix("%% splat ")?
            .strip_suffix(" %%")?
            .split_once('=')
            // Without its blank line, a hint is one paragraph with the table.
            .filter(|(_, value)| value.lines().skip(1).all(|line| line.starts_with("%% ")))?;
        Some((at, key, value))
    })
}

const IDENTITY: &[(&str, &str)] = &[("Size", "size"), ("Type", "type")];
const TYPE_EXTRAS: &[(&str, &str)] = &[
    ("Type Tags", "tags_text"),
    ("Type Options", "type_options_text"),
];
pub(super) fn identity_value(key: &str, raw: &str) -> Option<Mapping> {
    let allowed: &[&str] = match key {
        "size" => &SIZES,
        "type" => &TYPES,
        _ => return None,
    };
    let known = |s: &str| allowed.iter().any(|item| item.eq_ignore_ascii_case(s));
    let lower = raw.to_lowercase();
    let valid = if key == "size" {
        let lower = lower
            .replace(" swarm of ", " or ")
            .replace(" or smaller", "");
        lower.split(" or ").all(known)
    } else {
        let head = lower.split(" (").next().unwrap_or("");
        head.replace(", or ", ", ")
            .replace(" or ", ", ")
            .split(", ")
            .all(known)
    };
    if !valid {
        return None;
    }
    let mut creature = Mapping::new();
    let first = lower
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(',');
    if (key == "size" && lower != first) || (key == "type" && lower.contains(" or ")) {
        creature.insert(key.into(), first.into());
        creature.insert(format!("{key}_options_text").into(), raw.into());
    } else if key == "type"
        && let Some((kind, tags)) = raw.split_once(" (")
    {
        creature.insert("type".into(), kind.to_lowercase().into());
        creature.insert("tags_text".into(), format!("({tags}").into());
    } else {
        creature.insert(key.into(), lower.into());
    }
    Some(creature)
}

fn speed(raw: &str) -> Result<(i64, &str), String> {
    let raw = raw.trim();
    let end = raw.find(|c: char| !c.is_ascii_digit()).unwrap_or(raw.len());
    let n = raw[..end]
        .parse()
        .map_err(|_| "needs a number followed by ft.".to_owned())?;
    let units = raw[end..].trim_start();
    if units.is_empty() {
        return Ok((n, ""));
    }
    let tail = ["feet", "ft.", "ft"]
        .iter()
        .find_map(|unit| {
            units
                .strip_prefix(unit)
                .filter(|tail| tail.is_empty() || tail.starts_with([',', ' ']))
        })
        .ok_or("needs a number followed by ft.")?;
    Ok((n, tail))
}

fn challenge_defaults(raw: &str) -> Option<(&str, u64, i64)> {
    const XP: &[u64] = &[
        10, 200, 450, 700, 1100, 1800, 2300, 2900, 3900, 5000, 5900, 7200, 8400, 10000, 11500,
        13000, 15000, 18000, 20000, 22000, 25000, 33000, 41000, 50000, 62000, 75000, 90000, 105000,
        120000, 135000, 155000,
    ];
    let cr = raw.split_whitespace().next()?;
    let (xp, pb) = match cr {
        "1/8" => (25, 2),
        "1/4" => (50, 2),
        "1/2" => (100, 2),
        _ => {
            let cr = cr.parse::<usize>().ok()?;
            (*XP.get(cr)?, 2 + cr.saturating_sub(1) as i64 / 4)
        }
    };
    Some((cr, xp, pb))
}

/// The XP that a rating cell prints, as `XP 450` or `450 XP`.
fn xp_range(raw: &str) -> Option<Range<usize>> {
    let upper = raw.to_ascii_uppercase();
    let number = |c: char| c.is_ascii_digit() || c == ',';
    let after = upper.match_indices("XP ").map(|(at, label)| {
        let from = at + label.len();
        let end = raw[from..].find(|c| !number(c));
        from..end.map_or(raw.len(), |end| from + end)
    });
    let before = upper.match_indices(" XP");
    let before = before.map(|(at, _)| raw[..at].trim_end_matches(number).len()..at);
    let digits = |range: &Range<usize>| raw[range.clone()].contains(|c: char| c.is_ascii_digit());
    let found = after.chain(before).find(digits)?;
    let digits = raw[found.clone()].trim_end_matches(',');
    Some(found.start..found.start + digits.len())
}

/// The proficiency bonus that a rating cell prints, as `PB +2`.
fn pb_range(raw: &str) -> Option<Range<usize>> {
    let from = raw.to_ascii_uppercase().find("PB ")? + "PB ".len();
    let sign = raw[from..].chars().next()?;
    let digits = &raw[from + sign.len_utf8()..];
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let end = end.unwrap_or(digits.len());
    (['+', '-', '−'].contains(&sign) && end > 0).then(|| from..from + sign.len_utf8() + end)
}

fn printed_xp(raw: &str) -> Option<u64> {
    raw[xp_range(raw)?].replace(',', "").parse().ok()
}

fn printed_pb(raw: &str) -> Option<i64> {
    number(&raw[pb_range(raw)?], true).ok()
}

pub fn challenge_xp(raw: &str) -> Option<u64> {
    printed_xp(raw).or_else(|| challenge_defaults(raw).map(|(_, xp, _)| xp))
}

pub fn complete_challenge(raw: &str) -> String {
    let Some((_, xp, pb)) = challenge_defaults(raw) else {
        return raw.into();
    };
    let mut missing = Vec::new();
    if printed_xp(raw).is_none() {
        missing.push(format!("XP {xp}"));
    }
    if printed_pb(raw).is_none() {
        missing.push(format!("PB {pb:+}"));
    }
    if missing.is_empty() {
        return raw.into();
    }
    if let Some(prefix) = raw.trim_end().strip_suffix(')') {
        format!("{prefix}; {})", missing.join("; "))
    } else {
        format!("{raw} ({})", missing.join("; "))
    }
}

/// The rating cell with a new rating, its XP and its proficiency bonus. With no new rating these
/// go, unless the DM has words between them. The DM's words always stay.
pub fn with_challenge(old: &str, cr: &str) -> String {
    let (old, cr) = (old.trim(), cr.trim());
    let end = old.find(|c: char| !(c.is_ascii_alphanumeric() || c == '/'));
    let (rating, rest) = old.split_at(end.unwrap_or(old.len()));
    let known = rating.eq_ignore_ascii_case("none") || challenge_defaults(rating).is_some();
    let mut words = match known && !rest.starts_with(['-', '–', '−', '+']) {
        true => after_separator(rest).trim().to_owned(),
        false if is_blank(old) => String::new(),
        false => old.to_owned(),
    };
    let new = challenge_defaults(cr);
    let mut own = words.clone();
    let numbers = new.map_or_else(Default::default, |(_, xp, pb)| {
        [xp.to_string(), format!("{pb:+}")]
    });
    for (range, number) in [xp_range, pb_range].into_iter().zip(numbers) {
        if let Some(range) = range(&own) {
            own.replace_range(range, &number);
        }
    }
    if new.is_some() {
        return complete_challenge(format!("{cr} {own}").trim());
    }
    let own = own.to_ascii_uppercase();
    let own = own.replacen("XP", "", 1).replacen("PB", "", 1);
    if own.chars().all(|c| c.is_whitespace() || "();,".contains(c)) {
        words.clear();
    }
    words
}

pub(crate) fn complete_challenge_fields(fields: &mut Mapping) {
    if let Some(creature) = fields.mapping_mut("splat_creature")
        && let Some(raw) = creature.field("cr_text").as_str()
    {
        let completed = complete_challenge(raw);
        creature.insert("cr_text".into(), completed.into());
    }
}

fn formula(value: &Value) -> Option<serde_json::Value> {
    use serde_json::Value as Json;
    fn operand(value: &Value) -> Option<Json> {
        match value {
            Value::Mapping(_) => formula(value),
            Value::Sequence(items) => items
                .iter()
                .map(operand)
                .collect::<Option<_>>()
                .map(Json::Array),
            Value::Tagged(_) => None,
            Value::Number(n) if !n.is_finite() => None,
            scalar => serde_json::to_value(scalar).ok(),
        }
    }

    let Value::Mapping(fields) = value else {
        return None;
    };
    fields
        .iter()
        .map(|(key, value)| {
            let Value::String(key) = key else { return None };
            Some((key.clone(), operand(value)?))
        })
        .collect::<Option<_>>()
        .map(Json::Object)
}

fn creature(
    table: &Table,
    abilities: Option<Table>,
    reward_printed: bool,
    fields: &mut Mapping,
    flags: &mut Vec<Flag>,
    has: impl Fn(&str) -> bool,
) {
    let mut creature = Mapping::new();
    let mut stats = Mapping::new();
    for &(name, key) in IDENTITY {
        let raw = read(table, &[name], flags);
        if let Some(identity) = checked(raw, name, table, flags, |s| {
            identity_value(key, s).ok_or_else(|| "needs a known size or creature type".into())
        }) {
            creature.extend(identity);
            if key == "size"
                && has("size_literal")
                && let Some(Value::String(raw)) = creature.remove("size_options_text")
            {
                creature.insert("size".into(), raw.to_lowercase().into());
            }
        }
        if key == "type" && has("type_literal") {
            creature.remove("type_options_text");
            creature.remove("tags_text");
            text(&mut creature, key, read(table, &[name], &mut vec![]));
            for &(row, key) in TYPE_EXTRAS {
                text(&mut creature, key, read(table, &[row], &mut vec![]));
            }
        }
    }
    text(
        &mut creature,
        "alignment",
        read(table, &["Alignment"], flags),
    );
    for &(names, key, prose) in NUMBER_ROWS {
        let raw = read(table, names, flags);
        if let Some(expression) = raw.as_deref().and_then(|raw| raw.strip_prefix("= ")) {
            // Let the YAML reader reject duplicate keys before building the formula.
            let parsed = serde_yaml_ng::from_str(expression)
                .ok()
                .and_then(|value| formula(&value));
            if let Some(expression) = checked(raw, names[0], table, flags, |_| {
                parsed
                    .and_then(|object| serde_yaml_ng::to_value(object).ok())
                    .ok_or_else(|| "a formula with unique text keys and finite numbers".into())
            }) {
                stats.insert(key.into(), super::map([("derive", expression)]));
            }
            continue;
        }
        if (key == "max_hp" && has("hp_text")) || (key == "armor_class" && has("ac_text")) {
            text(&mut creature, prose, raw);
            continue;
        }
        if let Some((n, raw)) = checked(raw, names[0], table, flags, |s| {
            let n = number(s, key == "initiative")?;
            if key != "initiative" && n < 0 {
                return Err("needs a nonnegative number".into());
            }
            Ok((n, s.to_owned()))
        }) {
            stat(&mut stats, key, n);
            if !prose.is_empty() && raw.trim().parse::<i64>().is_err() {
                creature.insert(prose.into(), raw.clone().into());
            }
        }
    }
    let (speed_names, speed_key, speed_prose) = SPEED_ROW;
    let raw = read(table, speed_names, flags);
    if let Some(raw) = checked(raw, speed_names[0], table, flags, |s| {
        let (n, tail) = speed(s)?;
        if has("speed_text") {
            return Ok(s.to_owned());
        }
        let n = if has("speed_max") {
            s.split(',')
                .filter_map(|part| {
                    speed(
                        part.trim()
                            .trim_start_matches(|c: char| !c.is_ascii_digit()),
                    )
                    .ok()
                    .map(|(n, _)| n)
                })
                .max()
                .unwrap_or(n)
        } else {
            n
        };
        let speed = super::map([("value", n.into()), ("unit", "ft".into())]);
        stats.insert(speed_key.into(), speed);
        Ok(if has("speed_max") {
            s.to_owned()
        } else if s.parse::<i64>().is_ok() {
            n.to_string()
        } else {
            format!("{n} ft.{tail}")
        })
    }) && raw.parse::<i64>().is_err()
    {
        creature.insert(speed_prose.into(), raw.into());
    }
    let raw = read(table, CHALLENGE_NAMES, flags);
    if let Some(raw) = checked(raw, CHALLENGE_NAMES[0], table, flags, |s| {
        let cr = s.split_whitespace().next().unwrap_or("");
        let valid = cr.eq_ignore_ascii_case("none") || challenge_defaults(s).is_some();
        valid
            .then(|| s.to_owned())
            .ok_or_else(|| "needs a challenge rating first".into())
    }) {
        if !raw.to_lowercase().contains("lair")
            && let Some((cr, xp, pb)) = challenge_defaults(&raw)
            && let Some(row) = table.row_any(CHALLENGE_NAMES)
        {
            let line = row[0].line;
            if let Some(printed) = printed_xp(&raw)
                && printed != xp
                && !reward_printed
                // CR 0 can award either 0 or 10 XP in the books.
                && !(cr == "0" && printed == 0)
            {
                flags.push(Flag::of(
                    FlagKind::PrintedValueUsed,
                    line,
                    format!("CR {cr} is XP {xp}; XP {printed} is used"),
                ));
            }
            if let Some(printed) = printed_pb(&raw)
                && printed != pb
            {
                flags.push(Flag::of(
                    FlagKind::PrintedValueUsed,
                    line,
                    format!("CR {cr} is PB {pb:+}; PB {printed:+} is used"),
                ));
            }
        }
        creature.insert("cr_text".into(), complete_challenge(&raw).into());
    }
    for (name, key) in DETAILS {
        text(&mut creature, key, read(table, &[*name], flags));
    }
    if let Some(table) = abilities {
        for &(short, key, save) in ABILITIES {
            let names = &[short, key];
            let score = table
                .read_any(names, 1, flags, |raw| {
                    if raw.is_empty() {
                        return Ok(None);
                    }
                    raw.parse::<i64>()
                        .ok()
                        .filter(|n| (1..=30).contains(n))
                        .map(Some)
                        .ok_or_else(|| format!("{short} Score needs a number from 1 to 30"))
                })
                .flatten();
            if let Some(score) = score {
                stat(&mut stats, key, score);
                let row = table.row_any(names).unwrap();
                if !row[3].value.is_empty() {
                    match number(&row[3].value, true) {
                        Ok(n) if row[3].value.split_whitespace().count() == 1 => {
                            stat(&mut stats, save, n)
                        }
                        _ => flags.push(Flag::new(
                            row[3].line,
                            format!("{short} Save needs a signed number"),
                        )),
                    }
                }
            }
        }
    }
    fields.insert("splat_creature".into(), creature.into());
    fields.insert("splat_stats".into(), stats.into());
}
const SPELL_FLAGS: &[(&str, &str)] = &[("Ritual", "ritual"), ("Concentration", "concentration")];
const COMPONENTS: &[(&str, &str)] = &[("V", "verbal"), ("S", "somatic"), ("M", "material")];
fn spell(table: &Table, fields: &mut Mapping, flags: &mut Vec<Flag>, has: impl Fn(&str) -> bool) {
    let mut spell = Mapping::new();
    for &(name, key) in SPELL_ROWS.iter().chain(SPELL_FLAGS) {
        let Some(raw) = read(table, &[name], flags) else {
            continue;
        };
        let mut material_value = None;
        let value = checked(Some(raw), name, table, flags, |s| {
            let lower = s.to_lowercase();
            Ok(match key {
                "level" if lower == "cantrip" => 0.into(),
                "level" => s
                    .parse::<u8>()
                    .ok()
                    .filter(|n| *n <= 9)
                    .ok_or("needs a number from 0 to 9")?
                    .into(),
                "school" => match lower.as_str() {
                    "abjuration" | "conjuration" | "divination" | "enchantment" | "evocation"
                    | "illusion" | "necromancy" | "transmutation" => lower.into(),
                    _ => return Err("needs a known school".into()),
                },
                "classes" => Value::Sequence(lower.split(',').map(|s| s.trim().into()).collect()),
                "casting_time" => {
                    spell.insert("ritual".into(), lower.contains("ritual").into());
                    let time = s.trim_end_matches(" (Ritual)");
                    time.into()
                }
                "range" => {
                    let feet = s
                        .strip_suffix(" feet")
                        .or_else(|| s.strip_suffix(" ft."))
                        .and_then(|s| s.parse::<u64>().ok());
                    if let Some(n) = feet {
                        super::map([("feet", n.into())])
                    } else {
                        spell.insert("range_text".into(), s.into());
                        return Ok(None);
                    }
                }
                "components" => {
                    let head = if let Some((head, tail)) = s.split_once('(') {
                        let material = tail
                            .strip_suffix(')')
                            .ok_or("needs a closing parenthesis")?;
                        material_value = Some(super::map([("description", material.into())]));
                        head.trim_end_matches([' ', ','])
                    } else {
                        s
                    };
                    let mut parts = vec![];
                    for token in head.split(',') {
                        let (_, word) = COMPONENTS
                            .iter()
                            .find(|(code, _)| token.trim().eq_ignore_ascii_case(code))
                            .ok_or("needs V, S, or M, with optional material in parentheses")?;
                        parts.push((*word).into());
                    }
                    Value::Sequence(parts)
                }
                "duration" => {
                    spell.insert(
                        "concentration".into(),
                        lower.starts_with("concentration").into(),
                    );
                    if has("duration_plain") {
                        s.strip_prefix("Concentration,")
                            .unwrap_or(s)
                            .trim_start()
                            .into()
                    } else {
                        s.into()
                    }
                }
                _ => match lower.as_str() {
                    "yes" | "true" => true.into(),
                    "no" | "false" => false.into(),
                    _ => return Err("needs Yes or No".into()),
                },
            }
            .into())
        });
        if let Some(Some(value)) = value {
            spell.insert(key.into(), value);
            if let Some(material) = material_value {
                spell.insert("material".into(), material);
            }
        }
    }
    if let Some(raw) = read(table, &["Range Text"], flags) {
        spell.insert("range_text".into(), raw.into());
    }
    // Removing a YAML key swaps the last field into its place. Preserve the saved order.
    if has("range_text")
        && let Some(raw) = read(table, &["Range"], &mut vec![])
    {
        spell.remove("range");
        spell.insert("range_text".into(), raw.into());
    }
    if has("range_mode")
        && let Some(Value::String(raw)) = spell.remove("range_text")
    {
        spell.insert(
            "range".into(),
            super::map([("mode", raw.to_lowercase().into())]),
        );
    }
    if has("casting_time")
        && let Some(Value::String(raw)) = spell.remove("casting_time")
    {
        let (n, unit) = raw
            .split_once(' ')
            .and_then(|(a, u)| Some((Value::from(a.parse::<u64>().ok()?), u)))
            .unwrap_or((Value::Null, &raw));
        spell.insert(
            "casting_time".into(),
            super::map([("amount", n), ("unit", unit.into())]),
        );
    }
    if has("material_text")
        && let Some(raw) = spell.remove("material")
    {
        spell.insert("material".into(), raw["description"].clone());
    }
    fields.insert("splat_spell".into(), spell.into());
}

fn rarity(raw: &str) -> bool {
    raw == "rarity_varies"
        || RARITIES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(&raw.replace('_', " ")))
}
fn item(table: &Table, fields: &mut Mapping, flags: &mut Vec<Flag>, has: impl Fn(&str) -> bool) {
    let mut item = Mapping::new();
    for &(name, key) in ITEM_ROWS {
        let raw = read(table, &[name], flags);
        if let Some(value) = checked(raw, name, table, flags, |s| {
            let word = s.to_lowercase().replace(' ', "_");
            match key {
                "equipment" => {
                    let attune = match word.as_str() {
                        "no" | "none" => "none",
                        "yes" | "required" => "required",
                        _ => s,
                    };
                    Ok(super::map([("attunement", attune.into())]))
                }
                "rarity" if !has("rarity_text") && !rarity(&word) => {
                    Err("needs a known rarity".into())
                }
                _ => Ok(word.into()),
            }
        }) {
            item.insert(key.into(), value);
        }
    }
    fields.insert("splat_item".into(), item.into());
}
fn owned_keys(root: &str) -> Vec<&'static str> {
    match root {
        "splat_creature" => [
            "size",
            "size_options_text",
            "type_options_text",
            "tags_text",
            "type",
            "alignment",
            "armor_class_text",
            "hit_points_text",
            "movement_text",
            "cr_text",
        ]
        .into_iter()
        .chain(DETAILS.iter().map(|(_, key)| *key))
        .collect(),
        "splat_stats" => vitals()
            .map(|(_, key, _)| key)
            .chain(ABILITIES.iter().flat_map(|&(_, key, save)| [key, save]))
            .collect(),
        "splat_spell" => SPELL_ROWS
            .iter()
            .chain(SPELL_FLAGS)
            .map(|r| r.1)
            .chain(["range_text", "material"])
            .collect(),
        _ => ITEM_ROWS.iter().map(|r| r.1).collect(),
    }
}

fn printed_identity(value: String) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn title_words(raw: String) -> String {
    raw.replace('_', " ")
        .split_whitespace()
        .map(|word| printed_identity(word.into()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn literal_type(fields: &Mapping) -> bool {
    let raw = string(fields, "splat_creature", "type");
    identity_value("type", &raw).is_some_and(|m| m.field("type").as_str() != Some(raw.as_str()))
}

pub(super) fn spell_rows(spell: &Value) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    let word = |name: &str| spell[name].as_str().unwrap_or_default().to_owned();
    let list = |key: &str| super::sequence(spell, key).iter().filter_map(Value::as_str);
    for &(name, key) in SPELL_ROWS {
        let value = match key {
            "level" => spell["level"].as_u64().map_or_else(String::new, |n| {
                if n == 0 {
                    "Cantrip".into()
                } else {
                    n.to_string()
                }
            }),
            "school" => title_words(word("school")),
            "classes" => list("classes")
                .map(|value| title_words(value.into()))
                .collect::<Vec<_>>()
                .join(", "),
            "casting_time" => {
                let mut s = word("casting_time");
                if let Some(time) = spell["casting_time"].as_mapping() {
                    let amount = time
                        .field("amount")
                        .as_u64()
                        .map(|n| format!("{n} "))
                        .unwrap_or_default();
                    s = format!("{amount}{}", time.field("unit").as_str().unwrap_or(""));
                }
                if spell["ritual"].as_bool() == Some(true) && !s.to_lowercase().contains("ritual") {
                    s.push_str(" (Ritual)");
                }
                s
            }
            "range" => {
                let range = &spell["range"];
                if let Some(n) = range["feet"].as_u64() {
                    format!("{n} feet")
                } else if let Some(text) = spell["range_text"].as_str().or_else(|| range.as_str()) {
                    text.to_owned()
                } else {
                    let mode = range["mode"].as_str();
                    printed_identity(mode.unwrap_or_default().to_owned())
                }
            }
            "components" => {
                let mut s = list("components")
                    .map(|s| COMPONENTS.iter().find(|c| c.1 == s).map_or(s, |c| c.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                if let Some(description) = spell
                    .get("material")
                    .and_then(|m| m.as_str().or_else(|| m["description"].as_str()))
                    .filter(|s| !s.is_empty())
                {
                    s.push_str(&format!(" ({description})"));
                }
                s
            }
            _ => {
                let raw = word("duration");
                if spell["concentration"].as_bool() == Some(true)
                    && !raw.to_lowercase().starts_with("concentration")
                {
                    format!("Concentration, {raw}")
                } else {
                    raw
                }
            }
        };
        rows.push((name, value));
    }
    for &(name, key) in SPELL_FLAGS {
        if let Some(value) = spell[key].as_bool() {
            rows.push((name, if value { "Yes" } else { "No" }.into()));
        }
    }
    if spell["range"]["feet"].as_u64().is_some()
        && let Some(raw) = spell["range_text"].as_str()
    {
        rows.push(("Range Text", raw.into()));
    }
    rows
}

pub fn render(fields: &Mapping, kind: &str) -> Result<String, String> {
    let mut rows: Vec<(&str, String)> = Vec::new();
    match kind {
        "creature" => {
            let c = fields.field("splat_creature");
            for &(name, key) in IDENTITY {
                let mut value = c[format!("{key}_options_text").as_str()]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| printed_identity(string(fields, "splat_creature", key)));
                if key == "type" {
                    if literal_type(fields) {
                        value = string(fields, "splat_creature", key)
                    } else if let Some(tags) = c["tags_text"].as_str().filter(|s| !s.is_empty()) {
                        value.push(' ');
                        value.push_str(tags);
                    }
                }
                rows.push((name, value));
            }
            if let Some(raw) = c["alignment"].as_str().filter(|s| !s.is_empty()) {
                rows.push(("Alignment", raw.into()));
            }
            if literal_type(fields) {
                for &(row, key) in TYPE_EXTRAS {
                    if let Some(raw) = c[key].as_str() {
                        rows.push((row, raw.into()));
                    }
                }
            }
            for (names, key, prose) in vitals() {
                let value = if let Some(n) = numeric(fields, key) {
                    let printed = string(fields, "splat_creature", prose);
                    if !printed.is_empty() {
                        printed
                    } else if key == "initiative" {
                        n.checked_add(10)
                            .map_or_else(|| signed(n), |passive| format!("{n:+} ({passive})"))
                    } else {
                        n.to_string()
                    }
                } else if let Some(expression) =
                    val(fields, "splat_stats", key).and_then(|s| s.get("derive"))
                {
                    // A model edit can supply a formula without going through the table reader.
                    let formula = formula(expression).ok_or_else(|| {
                        format!(
                            "Cannot write the {} formula. Use text keys and finite numbers.",
                            names[0]
                        )
                    })?;
                    format!("= {formula}")
                } else {
                    string(fields, "splat_creature", prose)
                };
                rows.push((names[0], value));
            }
            rows.push((
                CHALLENGE_NAMES[0],
                string(fields, "splat_creature", "cr_text"),
            ));
            for (name, key) in DETAILS {
                let value = string(fields, "splat_creature", key);
                if !value.is_empty() {
                    rows.push((name, value));
                }
            }
        }
        "spell" => rows = spell_rows(fields.get("splat_spell").unwrap_or(&Value::Null)),
        _ => {
            let item = fields.field("splat_item");
            for &(name, key) in ITEM_ROWS {
                let value = if key == "equipment" {
                    match item[key]["attunement"].as_str().unwrap_or("") {
                        "none" => "No",
                        "required" => "Yes",
                        s => s,
                    }
                    .into()
                } else {
                    title_words(string(fields, "splat_item", key))
                };
                rows.push((name, value));
            }
        }
    }
    let head = headers(kind);
    let mut out = format!(
        "## {}\n\n| {} | {} |\n| --- | --- |\n",
        section(kind),
        head[0],
        head[1]
    );
    for (name, value) in rows {
        out.push_str(&format!("| {name} | {} |\n", value.replace('|', "\\|")));
    }
    if kind == "creature" {
        out.push_str("\n| Ability | Score | Mod | Save |\n| --- | --- | --- | --- |\n");
        for &(short, key, save) in ABILITIES {
            let score = numeric(fields, key);
            let modifier = score
                .map(|n| signed((n - 10).div_euclid(2)))
                .unwrap_or_default();
            let save = numeric(fields, save).map(signed).unwrap_or_default();
            out.push_str(&format!(
                "| {short} | {} | {modifier} | {save} |\n",
                score.map(|n| n.to_string()).unwrap_or_default()
            ));
        }
    }
    out.push('\n');
    Ok(out)
}

// Presence hints preserve optional fields of the model, without storing a
// second value. A new non-default value always comes from its visible cell.
const OPTIONAL_PATHS: &[&str] = &[
    "splat_creature/armor_class_text",
    "splat_creature/hit_points_text",
    "splat_creature/movement_text",
    "splat_stats/speed/unit",
    "splat_spell/ritual",
    "splat_spell/concentration",
    "splat_stats",
];
fn at_path<'a>(fields: &'a Mapping, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('/');
    let mut value = fields.get(parts.next()?)?;
    for part in parts {
        value = value.get(part)?;
    }
    Some(value)
}
fn remove_path(fields: &mut Mapping, path: &str) {
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() == 1 {
        fields.remove(parts[0]);
        return;
    }
    let mut value = fields.get_mut(parts[0]);
    for part in &parts[1..parts.len() - 1] {
        value = value.and_then(|v| v.get_mut(*part));
    }
    if let Some(map) = value.and_then(Value::as_mapping_mut) {
        map.remove(parts[parts.len() - 1]);
    }
}
pub(super) fn normalize_plain_stats(fields: &mut Mapping) {
    for (path, stat) in OPTIONAL_PATHS[..3]
        .iter()
        .zip(["armor_class", "max_hp", "speed"])
    {
        if at_path(fields, path)
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<i64>().ok())
            .is_some_and(|n| numeric(fields, stat) == Some(n))
        {
            remove_path(fields, path);
        }
    }
}
fn remove_optional(fields: &mut Mapping, path: &str) {
    let Some(value) = at_path(fields, path) else {
        return;
    };
    let default = match path {
        "splat_creature/armor_class_text" | "splat_creature/hit_points_text" => {
            value.as_str().is_some_and(|s| s.parse::<i64>().is_ok())
        }
        "splat_creature/movement_text" => value.as_str().is_some_and(|s| {
            s.parse::<i64>().is_ok() || number(s, false).is_ok_and(|n| s == format!("{n} ft."))
        }),
        "splat_stats/speed/unit" => value.as_str() == Some("ft"),
        "splat_stats" => value.as_mapping().is_some_and(Mapping::is_empty),
        _ => value.as_bool() == Some(false),
    };
    if default {
        remove_path(fields, path);
    }
}

pub(super) fn section_and_extras(
    fields: &Mapping,
    kind: &str,
) -> Result<(String, Vec<(String, Value)>), String> {
    let mut rendered = render(fields, kind)?;
    let mut shapes = Vec::new();
    if literal_type(fields) {
        shapes.push("type_literal");
    }
    if fields.field("splat_item")["rarity"]
        .as_str()
        .is_some_and(|s| !rarity(s) || s != s.to_lowercase().replace(' ', "_"))
    {
        shapes.push("rarity_text");
    }
    if string(fields, "splat_creature", "size").contains(' ')
        && val(fields, "splat_creature", "size_options_text").is_none()
    {
        shapes.push("size_literal");
    }
    let spell = fields.field("splat_spell");
    if spell["range"]["feet"].as_u64().is_none() {
        if spell.get("range_text").is_some() {
            shapes.push("range_text");
        } else if spell["range"]["mode"].is_string() {
            shapes.push("range_mode");
        }
    }
    if kind == "creature" {
        if numeric(fields, "max_hp").is_none()
            && val(fields, "splat_creature", "hit_points_text").is_some()
        {
            shapes.push("hp_text");
        }
        if numeric(fields, "armor_class").is_none()
            && val(fields, "splat_creature", "armor_class_text").is_some()
        {
            shapes.push("ac_text");
        }
        let movement = string(fields, "splat_creature", "movement_text");
        if numeric(fields, "speed").is_none() && !movement.is_empty() {
            shapes.push("speed_text");
        }

        if numeric(fields, "speed")
            .is_some_and(|n| speed(&movement).is_ok_and(|(first, _)| n != first))
        {
            shapes.push("speed_max");
        }
    }
    if spell["casting_time"].is_mapping() {
        shapes.push("casting_time");
    }
    if spell["material"].is_string() {
        shapes.push("material_text");
    }
    if spell["concentration"].as_bool() == Some(true)
        && !string(fields, "splat_spell", "duration")
            .to_lowercase()
            .starts_with("concentration")
    {
        shapes.push("duration_plain");
    }
    if !shapes.is_empty() {
        rendered.push_str(&format!("%% splat shape={} %%\n\n", shapes.join(",")));
    }
    let mut parsed = Mapping::new();
    let mut flags = Vec::new();
    read_tables(kind, &rendered, &mut parsed, &mut flags);
    let mut omit = Vec::new();
    for path in OPTIONAL_PATHS {
        if at_path(fields, path).is_none() && at_path(&parsed, path).is_some() {
            let before = at_path(&parsed, path).cloned();
            remove_optional(&mut parsed, path);
            if at_path(&parsed, path).cloned() != before {
                omit.push(*path);
            }
        }
    }
    if !omit.is_empty() {
        rendered.push_str(&format!("%% splat omit={} %%\n\n", omit.join(",")));
    }
    let mut extras = Vec::new();
    for root in roots(kind) {
        let mut extra = fields.field(root).as_mapping().cloned().unwrap_or_default();
        if let Some(map) = parsed.field(root).as_mapping() {
            subtract(&mut extra, map, root)?;
        }
        let mut invalid = Vec::new();
        reject_owned(&mut extra.clone(), root, &mut invalid);
        if !invalid.is_empty() {
            return Err(format!(
                "Review unsupported {root} values before writing: {}",
                invalid
                    .iter()
                    // The words without the line; a read-back flag has only its sentence.
                    .map(|f| f.words().unwrap_or_else(|| f.message.clone()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !extra.is_empty() {
            extras.push((format!("{root}_extras"), extra.into()));
        }
    }
    Ok((rendered, extras))
}

fn subtract(extra: &mut Mapping, printed: &Mapping, path: &str) -> Result<(), String> {
    for (key, value) in printed {
        if let Some(old) = extra.get_mut(key) {
            if let (Some(old), Some(new)) = (old.as_mapping_mut(), value.as_mapping()) {
                subtract(
                    old,
                    new,
                    &format!("{path}/{}", key.as_str().unwrap_or("field")),
                )?;
                if old.is_empty() {
                    extra.remove(key);
                }
            } else if old == value {
                extra.remove(key);
            } else {
                return Err(format!(
                    "The printed stats and saved stats disagree: {path}/{}",
                    key.as_str().unwrap_or("field")
                ));
            }
        }
    }
    Ok(())
}
fn merge_extra(target: &mut Mapping, extra: Mapping) {
    for (key, value) in extra {
        if let Some(old) = target.get_mut(&key) {
            if let (Some(old), Value::Mapping(new)) = (old.as_mapping_mut(), value) {
                merge_extra(old, new);
            }
        } else {
            target.insert(key, value);
        }
    }
}
fn reject_owned(extra: &mut Mapping, root: &str, flags: &mut Vec<Flag>) {
    for key in owned_keys(root) {
        if extra.get(key).is_some_and(empty_value) {
            continue;
        }
        let nested = match (root, key) {
            ("splat_spell", "material") => &["description"][..],
            ("splat_spell", "range") => &["feet"][..],
            ("splat_item", "equipment") => &["attunement"][..],
            ("splat_stats", _) => &["value", "derive"][..],
            _ => &[][..],
        };
        if !nested.is_empty()
            && let Some(map) = extra.mapping_mut(key)
        {
            for part in nested {
                if !map.get(*part).is_some_and(empty_value) && map.remove(*part).is_some() {
                    flags.push(Flag::new(
                        1,
                        format!("Unused data ignored: {root}/{key}/{part}"),
                    ));
                }
            }
            if map.is_empty() {
                extra.remove(key);
            }
        } else if extra.remove(key).is_some() {
            flags.push(Flag::new(1, format!("Unused data ignored: {root}/{key}")));
        }
    }
}

pub fn data_roots(kind: &str) -> &'static [&'static str] {
    roots(kind)
}

pub(super) fn insert_section(text: &str, body: &str, kind: &str) -> String {
    let at = offset_events(text, Options::empty())
        .find_map(|(event, range)| {
            matches!(
                event,
                Event::Start(Tag::Heading {
                    level: pulldown_cmark::HeadingLevel::H1,
                    ..
                })
            )
            .then_some(range.end)
        })
        .unwrap_or(if kind == "spell" { 0 } else { text.len() });
    let mut out = text.to_owned();
    // An authored spell, like a sheet import, can supply prose directly below
    // its name. A generator or a rewrite can already supply the named section.
    if kind == "spell" && super::spell::description_section(text).is_none() {
        let start = text.len() - text[at..].trim_start_matches('\n').len();
        out.insert_str(start, &format!("## {}\n\n", super::spell::DESCRIPTION));
    }
    out.insert_str(at, &format!("\n\n{body}"));
    out
}

/// Whether a cell says only that it has no value.
fn is_blank(cell: &str) -> bool {
    let blank = |c: char| c.is_whitespace() || "-–—−?….".contains(c);
    cell.chars().all(blank)
}

/// The words after a number, without the comma that closes it.
fn after_separator(words: &str) -> &str {
    let spaced = words.strip_prefix([',', ';', ':', '.']);
    let spaced = spaced.filter(|it| it.is_empty() || it.starts_with(char::is_whitespace));
    spaced.unwrap_or(words)
}

/// The words after a formula, such as its comment.
fn after_formula(cell: &str) -> Option<&str> {
    let formula = cell.strip_prefix("= ")?.trim_start();
    let mut open = 0;
    let end = formula.char_indices().find_map(|(at, c)| {
        open += i32::from(c == '{') - i32::from(c == '}');
        (open == 0).then_some(at)
    })?;
    Some(formula[end..].strip_prefix('}')?.trim_start())
}

/// The cell with a new number. Only the old number goes, with the passive score of an initiative,
/// or a formula. All other words are the DM's.
fn with_number(cell: &str, new: &str, passive: bool) -> String {
    let unsigned = cell.strip_prefix(['+', '-', '−']).unwrap_or(cell);
    let words = unsigned.trim_start_matches(|c: char| c.is_ascii_digit());
    if words.len() == unsigned.len() {
        let words = match after_formula(cell) {
            Some(words) => after_separator(words),
            None if is_blank(cell) => "",
            None => cell,
        };
        return format!("{new} {words}").trim().to_owned();
    }
    let words = after_separator(words);
    let score = words.trim_start().strip_prefix('(').filter(|_| passive);
    let score = score.and_then(|it| it.split_once(')'));
    let score = score.filter(|(score, _)| score.trim().parse::<i64>().is_ok());
    let words = score.map_or(words, |(_, words)| words);
    format!("{new}{words}").trim().to_owned()
}

pub(super) fn patch(
    entry: &Entry,
    mut after: String,
    expected: &mut Mapping,
) -> Result<String, String> {
    let kind = &entry.kind;
    if kind == "creature" {
        for (_, key, prose) in vitals().filter(|(_, _, prose)| !prose.is_empty()) {
            let Some(n) =
                numeric(expected, key).filter(|n| numeric(&entry.fields, key) != Some(*n))
            else {
                continue;
            };
            let raw = string(expected, "splat_creature", prose);
            let raw = if raw.is_empty() {
                invalid_vital(entry, key)
            } else {
                Some(raw)
            };
            let text = with_number(&raw.unwrap_or_default(), &n.to_string(), false);
            if text != n.to_string()
                && let Some(Value::Mapping(creature)) = expected.get_mut("splat_creature")
            {
                creature.insert(prose.into(), text.into());
            }
        }
        let challenge = string(expected, "splat_creature", "cr_text");
        if !challenge.is_empty()
            && val(&entry.fields, "splat_creature", "cr_text").is_none()
            && let Some(raw) = raw_cell(entry, CHALLENGE_NAMES)
            && let Some(Value::Mapping(creature)) = expected.get_mut("splat_creature")
        {
            let cr = challenge.split_whitespace().next().unwrap_or("");
            creature.insert("cr_text".into(), with_challenge(&raw, cr).into());
        }
    }
    let (rendered, new_extras) = section_and_extras(expected, kind)?;
    let (old_rendered, old_extras) = section_and_extras(&entry.fields, kind)?;
    let mut edits = Vec::new();
    let section = stat_section(&after, kind);
    let desired = stat_section(&rendered, kind).ok_or("Missing stat table")?;
    let old = stat_section(&old_rendered, kind).ok_or("Missing stat table")?;
    for head in [headers(kind)]
        .into_iter()
        .chain((kind == "creature").then_some(ABILITY_HEADERS))
    {
        let desired = desired.table(head).ok_or("Missing stat table")?;
        let old = old.table(head).ok_or("Missing stat table")?;
        let actual = section.as_ref().and_then(|s| s.table(head));
        let mut additions = String::new();
        let abilities = head == ABILITY_HEADERS;
        let order = if abilities {
            ABILITIES.iter().map(|r| r.0).collect()
        } else {
            row_names(kind)
        };
        let rank = |s: &str| {
            order
                .iter()
                .position(|n| layout::same_label(n, s))
                .unwrap_or(order.len())
        };
        for row in desired.rows.iter().chain(old.rows.iter().filter(|r| {
            kind == "creature"
                && DETAILS.iter().any(|d| d.0 == r[0].value)
                && desired.row(&r[0].value).is_none()
        })) {
            let name = &row[0].value;
            let before = old.row(name);
            let next = desired.row(name);
            let current = actual.as_ref().and_then(|table| printed_row(table, name));
            let mut added = vec![String::new(); head.len()];
            added[0] = name.clone();
            let mut missing = false;
            for (column, slot) in added.iter_mut().enumerate().skip(1) {
                let cell = current.and_then(|r| r.get(column));
                let value = match next {
                    Some(r) => r
                        .get(column)
                        .ok_or("Missing field in written row")?
                        .value
                        .as_str(),
                    None => "",
                };
                let changed =
                    before.and_then(|r| r.get(column)).map(|c| c.value.as_str()) != Some(value);
                if !changed || cell.is_some_and(|c| c.value == value) {
                    continue;
                }
                if let Some(cell) = cell {
                    let passive = name == "Initiative";
                    let words = if passive || abilities {
                        Some(with_number(&cell.value, value, passive))
                    } else {
                        let cleared = name == CHALLENGE_NAMES[0] && value.is_empty();
                        cleared.then(|| with_challenge(&cell.value, ""))
                    };
                    let value = words.as_deref().unwrap_or(value);
                    edits.push((cell.range.clone(), layout::replacement(value)?));
                } else if current.is_some() {
                    return Err("Cell not found".into());
                } else {
                    *slot = layout::replacement(value)?;
                    missing = true;
                }
            }
            if !missing {
                continue;
            }
            let line = format!("| {} |\n", added.join(" | "));
            if let Some(table) = &actual {
                let at = table
                    .rows
                    .iter()
                    .find(|r| r.first().is_some_and(|c| rank(&c.value) > rank(name)))
                    .map_or_else(|| table.end(&after), |r| r[0].line_range(&after).start);
                edits.push((at..at, line));
            } else {
                additions.push_str(&line);
            }
        }
        if !additions.is_empty() {
            let at = section
                .as_ref()
                .ok_or("Stat section not found")?
                .range()
                .end;
            let header = head.join(" | ");
            let separator = vec!["---"; head.len()].join(" | ");
            edits.push((
                at..at,
                format!("\n| {header} |\n| {separator} |\n{additions}\n"),
            ));
        }
    }
    layout::apply(&mut after, edits);
    for root in roots(kind) {
        let key = format!("{root}_extras");
        let empty = Value::Mapping(Mapping::new());
        let before = old_extras
            .iter()
            .find(|(k, _)| k == &key)
            .map_or(&empty, |(_, v)| v);
        let desired = new_extras
            .iter()
            .find(|(k, _)| k == &key)
            .map_or(&empty, |(_, v)| v);
        if desired != before {
            after = super::formats::patch_fence(&after, &key, desired)?;
        }
    }
    Ok(after)
}

pub fn invalid_vital(entry: &Entry, key: &str) -> Option<String> {
    if entry.kind != "creature" || entry.stat(key).is_some() {
        return None;
    }
    let (names, _, _) = NUMBER_ROWS.iter().find(|(_, stat, _)| *stat == key)?;
    raw_cell(entry, names)
}

fn raw_cell(entry: &Entry, names: &[&str]) -> Option<String> {
    let table = stat_table(&entry.body, "creature", headers("creature"))?;
    let row = table.row_any(names)?;
    row.get(1)
        .map(|cell| cell.value.replace("\\|", "|"))
        .filter(|raw| !raw.is_empty())
}

fn without_printed_record(body: &str) -> String {
    let mut out = body.to_owned();
    let ranges: Vec<_> = offset_events(body, Options::empty())
        .filter_map(|(event, range)| {
            (matches!(event, Event::Start(Tag::BlockQuote(_)))
                && body[range.clone()].starts_with(PRINTED_BLOCK))
            .then_some(range)
        })
        .collect();
    for range in ranges.into_iter().rev() {
        out.replace_range(range, "");
    }
    out
}

pub fn comparison_body(entry: &Entry) -> String {
    let mut body = entry.body.to_string();
    for root in roots(&entry.kind) {
        body = body.replace(&format!("path={root}_extras "), &format!("path={root} "));
    }
    body = without_marked_stats(&body, &entry.kind);
    if entry.kind == "creature" {
        body = fold_printed_stats(&body);
    }
    reading_body(entry, &body)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn reading_vitals(entry: &Entry) -> impl Iterator<Item = Option<i64>> {
    vitals().map(|(_, key, _)| entry.stat(key))
}

pub fn reading_body(entry: &Entry, body: &str) -> String {
    let clean_body = without_printed_record(body);
    let body = clean_body.as_str();
    let kind = entry.kind.as_str();
    let Some(stat_section) = stat_section(body, kind) else {
        return body.into();
    };
    let mut ranges: Vec<_> = metadata(body, &stat_section)
        .filter_map(|(r, key, _)| matches!(key, "omit" | "shape").then_some(r))
        .collect();
    let mut names = row_names(kind);
    match kind {
        "spell" => names.extend(SPELL_FLAGS.iter().map(|r| r.0).chain(["Range Text"])),
        "creature" => names.extend(TYPE_EXTRAS.iter().map(|r| r.0)),
        _ => (),
    }
    names.extend(aliases().map(|r| r.1));
    names.extend(DETAILS.iter().map(|r| r.0));
    names.extend(ABILITIES.iter().flat_map(|&(short, key, _)| [short, key]));
    if layout::label(body[stat_section.heading.clone()].trim_start_matches('#'))
        == layout::label(section(kind))
    {
        ranges.push(stat_section.heading.clone());
    }
    for head in [headers(kind)]
        .into_iter()
        .chain((kind == "creature").then_some(ABILITY_HEADERS))
    {
        let Some(table) = stat_section.table(head) else {
            continue;
        };
        ranges.push(table.header_range(body));
        for row in &table.rows {
            let matches = |name: &&str| layout::same_label(name, &row[0].value);
            if row.len() != head.len() || !names.iter().any(matches) {
                continue;
            }
            let raw = &row[1].value;
            if let Some((_, key, _)) = vitals().find(|(names, ..)| names.iter().any(matches))
                && !raw.is_empty()
                && invalid_vital(entry, key).as_ref() != Some(raw)
            {
                let parsed = if key == "speed" {
                    speed(raw).map(|v| v.0)
                } else {
                    number(raw, key == "initiative")
                };
                if parsed.is_err() || parsed.ok() != entry.stat(key) {
                    continue;
                }
            }
            ranges.push(row[0].line_range(body));
        }
    }
    let mut out = body.to_owned();
    ranges.sort_by_key(|range| range.start);
    for range in ranges.into_iter().rev() {
        out.replace_range(range, "");
    }
    out
}

fn empty_value(value: &Value) -> bool {
    value.is_null()
        || value.as_str() == Some("")
        || value.as_sequence().is_some_and(Vec::is_empty)
        || value.as_bool() == Some(false)
        || value
            .as_mapping()
            .is_some_and(|m| m.values().all(empty_value))
}
