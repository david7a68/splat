//! Markdown parser profiles and the reader for explicitly marked body data.
use super::Yaml;
use super::{InventoryRow, local_key, reference};
use pulldown_cmark::{CodeBlockKind, Event, Options, Tag, TagEnd};
use serde_yaml_ng::{Mapping, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

const SOURCE_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_WIKILINKS);

use crate::markdown_events::{OffsetEvents, offset_events as events};

pub fn source_events(words: &str) -> OffsetEvents<'_> {
    events(words, SOURCE_OPTIONS)
}

pub fn note_events(words: &str) -> OffsetEvents<'_> {
    events(words, SOURCE_OPTIONS.union(Options::ENABLE_TASKLISTS))
}

#[derive(Default)]
struct Node {
    value: Option<Value>,
    children: BTreeMap<String, Node>,
}
// An empty order means numbered rows. Mapped tables always declare at least one key.
type Orders = BTreeMap<String, Vec<String>>;

impl Node {
    fn record(&mut self, path: &str) -> Option<&mut Self> {
        let mut node = self;
        for key in path.split('/') {
            if node.value.is_some() {
                return None;
            }
            node = node.children.entry(key.into()).or_default();
        }
        node.value.is_none().then_some(node)
    }

    fn finish(self, path: &str, orders: &Orders) -> Result<Value, String> {
        if let Some(value) = self.value {
            return Ok(value);
        }
        let mut fields = Mapping::with_capacity(self.children.len());
        let order = orders.get(path);
        let mapped = order.is_some_and(|keys| !keys.is_empty());
        for (key, child) in self.children {
            if key.starts_with('@') && !mapped {
                return Err("Stable row address has no mapped table".into());
            }
            let subpath = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}/{key}")
            };
            fields.insert(key.into(), child.finish(&subpath, orders)?);
        }
        let Some(order) = order else {
            return Ok(fields.into());
        };
        if mapped && fields.keys().any(|k| !k.as_str().unwrap().starts_with('@')) {
            return Err("Mapped tables require stable @row addresses".into());
        }
        if mapped && fields.len() != order.len() {
            return Err("Block names unknown table row".into());
        }
        let mut rows = Vec::with_capacity(fields.len());
        let mut ids = order.iter();
        for i in 0..fields.len() {
            let key = ids
                .next()
                .map_or_else(|| i.to_string(), |id| format!("@{id}"));
            rows.push(
                fields
                    .remove(key.as_str())
                    .ok_or("Row numbers must be contiguous from zero")?,
            );
        }
        Ok(rows.into())
    }
}

#[derive(Clone)]
struct Marker {
    mode: String,
    path: String,
    mapping: Option<super::table_mapping::Table>,
}

fn marker(raw: &str) -> Result<Option<Marker>, String> {
    let raw = raw.trim();
    if !raw.starts_with("<!-- splat:") || raw.starts_with(super::ROLLS_MARKER) {
        return Ok(None);
    }
    if raw.starts_with("<!-- splat:inventory") {
        let path = if raw == "<!-- splat:inventory -->" {
            ""
        } else {
            raw.strip_prefix("<!-- splat:inventory container=")
                .and_then(|s| s.strip_suffix(" -->"))
                .filter(|s| local_key(s))
                .ok_or("Invalid inventory marker")?
        };
        return Ok(Some(Marker {
            mode: "inventory".into(),
            path: path.into(),
            mapping: None,
        }));
    }
    if let Some(config) = raw
        .strip_prefix("<!-- splat:table\n")
        .and_then(|s| s.strip_suffix("-->"))
    {
        let mapping: super::table_mapping::Table = serde_yaml_ng::from_value(yaml(config)?)
            .map_err(|e| format!("Invalid table mapping: {e}"))?;
        mapping.validate()?;
        // Share the root and identity restrictions with existing data markers.
        marker(&format!("<!-- splat:rows path={} -->", mapping.path))?;
        return Ok(Some(Marker {
            mode: "table".into(),
            path: mapping.path.clone(),
            mapping: Some(mapping),
        }));
    }
    let (mode, path) = raw
        .strip_prefix("<!-- splat:")
        .and_then(|s| s.strip_suffix(" -->"))
        .and_then(|s| s.split_once(" path="))
        .ok_or_else(|| {
            format!(
                "Invalid Splat data marker: {}",
                raw.chars().take(100).collect::<String>()
            )
        })?;
    if !["values", "map", "rows", "abilities", "yaml"].contains(&mode) {
        return Err("Unknown Splat data marker".into());
    }
    let parts: Vec<_> = path.split('/').collect();
    if !parts[0].starts_with("splat_")
        || parts.iter().any(|p| {
            !local_key(p)
                && !p.strip_prefix('@').is_some_and(local_key)
                && !(p.parse::<usize>().is_ok_and(|i| i.to_string() == *p))
        })
    {
        return Err("Invalid Markdown data path".into());
    }
    if super::IDENTITY_FIELDS.contains(&parts[0]) {
        return Err("Identity and provenance belong in frontmatter".into());
    }
    Ok(Some(Marker {
        mode: mode.into(),
        path: path.into(),
        mapping: None,
    }))
}

fn yaml(raw: &str) -> Result<Value, String> {
    serde_yaml_ng::from_str(raw).map_err(|e| format!("Invalid Markdown data YAML: {e}"))
}

fn insert(root: &mut Node, path: &str, value: Value) -> Result<(), String> {
    let node = root
        .record(path)
        .filter(|n| n.children.is_empty())
        .ok_or_else(|| format!("{path}: Duplicate or overlapping Markdown data field"))?;
    node.value = Some(value);
    Ok(())
}

fn add_table(
    root: &mut Node,
    marker: &Marker,
    headers: &[String],
    rows: &[Vec<String>],
    orders: &mut Orders,
) -> Result<(), String> {
    if headers.iter().collect::<BTreeSet<_>>().len() != headers.len() {
        return Err("Duplicate data column".into());
    }
    if marker.mode == "abilities" {
        if marker.path != "splat_stats" || headers != ["Ability", "Score", "Save override"] {
            return Err(
                "Abilities table requires Ability, Score and Save override columns at splat_stats"
                    .into(),
            );
        }
        for row in rows {
            let key = yaml(&row[0])?
                .as_str()
                .ok_or("Ability must be a string")?
                .to_lowercase();
            if !crate::combat::ABILITIES.contains(&key.as_str()) {
                return Err("Unknown ability".into());
            }
            let score = yaml(&row[1])?;
            if score.as_u64().is_none() {
                return Err("Ability score must be a nonnegative integer".into());
            }
            insert(root, &format!("splat_stats/{key}/value"), score)?;
            if !row[2].is_empty() {
                let save = yaml(&row[2])?;
                if save.as_i64().is_none() {
                    return Err("Save override must be an integer".into());
                }
                insert(root, &format!("splat_stats/save_{key}/value"), save)?;
            }
        }
    } else if marker.mode == "values" {
        if headers != ["Field", "Value"] {
            return Err("Values table requires Field and Value columns".into());
        }
        for row in rows {
            let key = yaml(&row[0])?
                .as_str()
                .ok_or("Field must be a string")?
                .to_owned();
            if !local_key(&key) {
                return Err("Invalid field name".into());
            }
            if row[1].is_empty() {
                return Err("Data value cannot be blank; use null explicitly".into());
            }
            insert(root, &format!("{}/{}", marker.path, key), yaml(&row[1])?)?;
        }
    } else {
        let first = if marker.mode == "rows" { "Row" } else { "Key" };
        if headers.first().map(String::as_str) != Some(first)
            || headers.len() < 2
            || headers[1..].iter().any(|h| !local_key(h))
        {
            return Err(format!(
                "Data table requires {first} then schema field columns"
            ));
        }
        if marker.mode == "rows" && orders.insert(marker.path.clone(), Vec::new()).is_some() {
            return Err("Duplicate rows table".into());
        }
        let mut seen = BTreeSet::new();
        for row in rows {
            let key = if marker.mode == "rows" {
                yaml(&row[0])?
                    .as_u64()
                    .ok_or("Row must be a nonnegative integer")?
                    .to_string()
            } else {
                let key = yaml(&row[0])?
                    .as_str()
                    .ok_or("Key must be a string")?
                    .to_owned();
                if !local_key(&key) {
                    return Err("Invalid row key".into());
                }
                key
            };
            if !seen.insert(key.clone()) {
                return Err("Duplicate data row".into());
            }
            let mut count = 0;
            for (column, raw) in headers[1..].iter().zip(&row[1..]) {
                if !raw.is_empty() {
                    insert(root, &format!("{}/{key}/{column}", marker.path), yaml(raw)?)?;
                    count += 1;
                }
            }
            if count == 0 {
                return Err("Empty data row".into());
            }
        }
        if marker.mode == "rows" && !(0..rows.len()).all(|i| seen.contains(&i.to_string())) {
            return Err("Row numbers must be contiguous from zero".into());
        }
    }
    if rows.is_empty() {
        return Err("Empty data table; use a YAML block for empty values".into());
    }
    Ok(())
}

fn add_mapped_table(
    root: &mut Node,
    table: &super::table_mapping::Table,
    headers: &[String],
    rows: &[Vec<String>],
    links: &[Vec<Option<String>>],
    orders: &mut Orders,
) -> Result<(), String> {
    if headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
        || headers.iter().collect::<BTreeSet<_>>() != table.columns.keys().collect()
    {
        return Err("Table columns differ from their mapping".into());
    }
    if orders
        .insert(table.path.clone(), table.order.clone())
        .is_some()
    {
        return Err("Duplicate table target".into());
    }
    let declared = table.order.iter().collect::<BTreeSet<_>>();
    let identity = headers.iter().position(|h| h == &table.key).unwrap();
    let mut seen = BTreeSet::new();
    for (row, links) in rows.iter().zip(links) {
        let key_value =
            table.columns[&table.key].decode(&row[identity], links[identity].as_deref())?;
        let key = if table.columns[&table.key].kind == super::table_mapping::Kind::Reference {
            key_value
                .as_mapping()
                .and_then(|m| m.values().next())
                .and_then(Value::as_str)
                .ok_or("Invalid reference key")?
                .rsplit('/')
                .next()
                .unwrap()
                .to_owned()
        } else {
            key_value.as_str().ok_or("Invalid row key")?.to_owned()
        };
        if !local_key(&key) || !declared.contains(&key) || !seen.insert(key.clone()) {
            return Err("Unknown or duplicate stable row key".into());
        }
        let prefix = format!("{}/@{key}", table.path);
        root.record(&prefix)
            .ok_or("Table row overlaps a block or frontmatter value")?;
        for ((header, raw), link) in headers.iter().zip(row).zip(links) {
            let column = &table.columns[header];
            if raw.is_empty() {
                if !column.optional {
                    return Err(format!("{key}/{header}: required cell is blank"));
                }
                continue;
            }
            if link.is_some()
                && ![
                    super::table_mapping::Kind::Reference,
                    super::table_mapping::Kind::Section,
                ]
                .contains(&column.kind)
            {
                return Err("Only reference and section columns accept links".into());
            }
            if column.kind == super::table_mapping::Kind::Section
                && link.as_deref() != Some(&format!("section:{key}"))
            {
                return Err("Section link must name its stable row key".into());
            }
            let value = column
                .decode(raw, link.as_deref())
                .map_err(|e| format!("{key}/{header}: {e}"))?;
            if let Some(path) = &column.path {
                if path.is_empty() {
                    for (field, value) in value
                        .as_mapping()
                        .ok_or("Compound column must be a mapping")?
                    {
                        let name = field.as_str().ok_or("Invalid compound field")?;
                        insert(root, &format!("{prefix}/{name}"), value.clone())?;
                    }
                } else {
                    insert(root, &format!("{prefix}/{path}"), value)?;
                }
            }
        }
    }
    if seen.len() != table.order.len() {
        return Err("Table order names missing rows".into());
    }
    Ok(())
}

fn check_table_width(raw: &str) -> Result<(), String> {
    let widths: Vec<_> = raw
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let line = line.trim();
            let mut separators = 0;
            let mut escaped = false;
            for c in line.chars() {
                if c == '|' && !escaped {
                    separators += 1;
                }
                escaped = c == '\\' && !escaped;
            }
            separators + 1 - usize::from(line.starts_with('|')) - usize::from(line.ends_with('|'))
        })
        .collect();
    if widths
        .first()
        .is_some_and(|width| widths.iter().any(|n| n != width))
    {
        return Err("Data table row has missing or extra cells".into());
    }
    Ok(())
}

fn check_fence(raw: &str) -> Result<(), String> {
    let lines: Vec<_> = raw.trim_end().lines().collect();
    let first = lines.first().ok_or("Missing YAML fence")?.trim_start();
    let delimiter = first.chars().next().ok_or("Missing YAML fence")?;
    let width = first.chars().take_while(|c| *c == delimiter).count();
    let last = lines
        .last()
        .ok_or("Missing closing YAML fence")?
        .trim()
        .trim_start_matches('>')
        .trim();
    if lines.len() < 2 || last.len() < width || !last.chars().all(|c| c == delimiter) {
        return Err("Unclosed marked YAML fence".into());
    }
    Ok(())
}

/// A marked YAML fence where the parser found it. An edit replaces `lines` and nothing else.
pub struct DataFence {
    pub block: Range<usize>,
    pub lines: Range<usize>,
    pub code: String,
    prefix: String,
}

impl DataFence {
    /// `None` when the note has no such data. Data that the parser does not see is an error, so
    /// that no caller writes a second copy.
    pub fn find(text: &str, path: &str) -> Result<Option<Self>, String> {
        let mark = format!("<!-- splat:yaml path={path} -->");
        if !text.contains(&mark) {
            return Ok(None);
        }
        Self::parse(text, &mark).map(Some).ok_or_else(|| {
            "Splat cannot find its data block. Look for a code block that has no end.".into()
        })
    }

    fn parse(text: &str, mark: &str) -> Option<Self> {
        let front = text.trim_start_matches('\u{feff}').strip_prefix("---\n");
        let body = front
            .and_then(|rest| Some(text.len() - rest.len() + rest.find("\n---\n")? + 5))
            .unwrap_or(0);
        let mut stream = events(&text[body..], Options::ENABLE_TABLES);
        stream.find(|(event, _)| {
            matches!(event, Event::Html(raw) | Event::InlineHtml(raw) if raw.trim() == mark)
        })?;
        let (_, found) = stream.find(|(event, _)| {
            matches!(
                event,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
            )
        })?;
        let code = stream
            .take_while(|(event, _)| !matches!(event, Event::End(TagEnd::CodeBlock)))
            .filter_map(|(event, _)| match event {
                Event::Text(words) => Some(words.into_string()),
                _ => None,
            })
            .collect();
        let start = body + found.start;
        let raw = text[start..body + found.end].trim_end();
        let line = &text[text[..start].rfind('\n').map_or(0, |at| at + 1)..start];
        Some(Self {
            block: start..start + raw.len(),
            lines: start + raw.find('\n')? + 1..start + raw.rfind('\n')? + 1,
            code,
            prefix: if line.trim() == ">" {
                "> ".into()
            } else {
                line.replace(|c| !matches!(c, '>' | ' ' | '\t'), " ")
            },
        })
    }

    /// Writes a value over the data. Each comment in it stays, or nothing is written.
    pub(super) fn edit(&self, text: &mut String, key: &str, value: &Value) -> Result<(), String> {
        use super::yaml::{Line, edit, words};
        let line = |line: &str| format!("{}{line}\n", self.prefix);
        let new: String = match edit(key, &self.code, value)? {
            None => words(value)?.lines().map(line).collect(),
            Some(lines) => {
                let raw: Vec<_> = text[self.lines.clone()].split_inclusive('\n').collect();
                let code: Vec<_> = self.code.lines().collect();
                let lines = lines.iter().map(|new| match new {
                    Line::Kept(at) if raw.len() == code.len() => raw[*at].to_owned(),
                    Line::Kept(at) => line(code[*at]),
                    Line::New(words) => line(words),
                });
                lines.collect()
            }
        };
        text.replace_range(self.lines.clone(), &new);
        Ok(())
    }
}

fn inventory(
    container: &str,
    headers: &[String],
    rows: Vec<Vec<String>>,
    items: &mut Vec<InventoryRow>,
) -> Result<(), String> {
    let columns: BTreeMap<_, _> = headers
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    if columns.len() != headers.len() {
        return Err("Duplicate inventory column".into());
    }
    for required in ["Key", "Item", "Quantity", "Equipment"] {
        if !columns.contains_key(required) {
            return Err(format!("Missing inventory column {required}"));
        }
    }
    if columns.keys().any(|k| {
        !matches!(
            *k,
            "Key" | "Item" | "Quantity" | "Equipment" | "Attuned" | "Link"
        )
    }) {
        return Err("Unknown inventory column".into());
    }
    for cells in rows {
        let get = |name: &str| {
            columns
                .get(name)
                .and_then(|&i| cells.get(i))
                .map_or("", String::as_str)
        };
        let equipment = get("Equipment");
        if !matches!(equipment, "carried" | "worn" | "wielded" | "stored") {
            return Err("Invalid equipment state".into());
        }
        items.push(InventoryRow {
            key: get("Key").into(),
            item: reference(get("Item"))?,
            quantity: get("Quantity")
                .parse()
                .ok()
                .filter(|q| *q > 0)
                .ok_or("Quantity must be a positive integer")?,
            equipment: equipment.into(),
            attuned: match get("Attuned") {
                "" | "false" => false,
                "true" => true,
                _ => return Err("Attuned must be true or false".into()),
            },
            container: (!container.is_empty()).then(|| container.to_owned()),
        });
    }
    Ok(())
}

pub fn read(body: &str, fields: &mut Mapping) -> Result<(Vec<InventoryRow>, Vec<String>), String> {
    let mut items = vec![];
    let mut containers = vec![];

    let mut root = Node::default();
    for (key, value) in std::mem::take(fields) {
        root.children.insert(
            key.as_str().ok_or("Field name must be a string")?.into(),
            Node {
                value: Some(value),
                ..Node::default()
            },
        );
    }
    let mut orders = Orders::new();
    let mut seen = BTreeSet::new();
    let mut stream = events(body, Options::ENABLE_TABLES);
    let incomplete = "Incomplete marked Markdown data";
    while let Some((event, range)) = stream.next() {
        let active = match event {
            Event::Start(Tag::HtmlBlock) => {
                let mark = marker(&body[range])?;
                stream
                    .by_ref()
                    .find(|(event, _)| matches!(event, Event::End(TagEnd::HtmlBlock)));
                mark
            }
            Event::Html(raw) | Event::InlineHtml(raw) => marker(&raw)?,
            _ => continue,
        };
        let Some(mark) = active else { continue };
        if !seen.insert((mark.mode.clone(), mark.path.clone())) {
            return Err("Duplicate Markdown data block".into());
        }
        let (event, range) = stream
            .find(|(event, _)| !matches!(event, Event::End(TagEnd::HtmlBlock)))
            .ok_or(incomplete)?;
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if mark.mode == "yaml" && info.as_ref() == "yaml" =>
            {
                check_fence(&body[range])?;
                let mut code = String::new();
                for (event, _) in stream.by_ref() {
                    match event {
                        Event::Text(words) => code.push_str(&words),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => (),
                    }
                }
                insert(&mut root, &mark.path, yaml(&code)?)?;
            }
            Event::Start(Tag::Table(_)) if mark.mode != "yaml" => {
                let is_inventory = mark.mode == "inventory";
                if !is_inventory {
                    check_table_width(&body[range])?;
                }
                let mut headers = Vec::new();
                let mut rows = Vec::new();
                let mut links = Vec::new();
                let mut cells = Vec::new();
                let mut titles = Vec::new();
                while let Some((event, _)) = stream.next() {
                    match event {
                        Event::Start(Tag::TableCell) => {
                            let mut cell = String::new();
                            let mut link = None;
                            for (part, _) in stream.by_ref() {
                                match part {
                                    Event::End(TagEnd::TableCell) => break,
                                    Event::Text(s) | Event::Code(s) => cell.push_str(&s),
                                    _ if is_inventory => (),
                                    Event::Start(Tag::Link { title, .. })
                                        if mark.mapping.is_some() =>
                                    {
                                        if link.is_some() || !cell.is_empty() || title.is_empty() {
                                            return Err("Reference cell requires one link with an identity title".into());
                                        }
                                        link = Some(title.into_string());
                                    }
                                    Event::Start(_)
                                    | Event::Html(_)
                                    | Event::InlineHtml(_)
                                    | Event::SoftBreak
                                    | Event::HardBreak => {
                                        return Err(
                                            "Data cells must be plain text or inline code".into()
                                        );
                                    }
                                    _ => (),
                                }
                            }
                            cells.push(cell.trim().to_owned());
                            titles.push(link);
                        }
                        Event::End(TagEnd::TableHead) => {
                            headers = std::mem::take(&mut cells);
                            titles.clear();
                        }
                        Event::End(TagEnd::TableRow) => {
                            rows.push(std::mem::take(&mut cells));
                            links.push(std::mem::take(&mut titles));
                        }
                        Event::End(TagEnd::Table) => break,
                        _ => (),
                    }
                }
                if is_inventory {
                    inventory(&mark.path, &headers, rows, &mut items)?;
                    if !mark.path.is_empty() {
                        containers.push(mark.path);
                    }
                } else if let Some(mapping) = &mark.mapping {
                    add_mapped_table(&mut root, mapping, &headers, &rows, &links, &mut orders)?;
                } else {
                    add_table(&mut root, &mark, &headers, &rows, &mut orders)?;
                }
            }
            _ => {
                return Err("Splat marker must immediately precede its table or YAML fence".into());
            }
        }
    }
    let Value::Mapping(resolved) = root.finish("", &orders)? else {
        return Err("Invalid data root".into());
    };
    *fields = resolved;
    // A normal note does not need a package report to declare its adapter.
    if fields.get("splat_requires_mechanics").is_none()
        && let Some(id) = fields.field("splat_rule")["implementation"].as_str()
    {
        let id = id.to_owned();
        fields.insert(
            "splat_requires_mechanics".into(),
            Value::Sequence(vec![Value::String(id)]),
        );
    }
    containers.sort();
    let mut parents = BTreeMap::new();
    for item in &items {
        if !local_key(&item.key) || parents.insert(&item.key, item.container.as_ref()).is_some() {
            return Err(format!("Invalid or duplicate inventory key {}", item.key));
        }
    }
    let mut done = BTreeSet::new();
    for key in &containers {
        let mut at = Some(key);
        let mut path = BTreeSet::new();
        while let Some(id) = at {
            if done.contains(id) {
                break;
            }
            if !path.insert(id) {
                return Err("Inventory containment cycle".into());
            }
            at = *parents
                .get(id)
                .ok_or_else(|| format!("Missing container row {id}"))?;
        }
        done.extend(path);
    }
    Ok((items, containers))
}

pub fn body_text(text: &str) -> String {
    text.lines()
        .map(literal_line)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn inline_text(text: &str) -> String {
    literal_line(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn literal_line(line: &str) -> String {
    let line = line.trim_start().replace("<!--", "&lt;!--");
    match line.chars().next() {
        Some(first) if first.is_ascii_punctuation() => format!("\\{line}"),
        _ => line,
    }
}
