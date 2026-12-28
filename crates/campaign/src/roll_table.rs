use crate::content::ROLLS_MARKER;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use splat_content::{
    content::uses::plain_links,
    dice::{Dice, Random},
};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RollRow {
    pub min: i64,
    pub max: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct TableRoll {
    pub key: String,
    pub dice: String,
    pub typed: Option<i64>,
    pub rows: Vec<RollRow>,
}

#[derive(Clone, Debug)]
pub struct ResolvedRoll {
    pub line: String,
    pub row: Option<usize>,
}

impl TableRoll {
    fn value(&self, random: &mut Random) -> Result<i64, String> {
        match self.typed {
            Some(value) => Ok(value),
            None => Ok(Dice::parse(&self.dice)?.roll(random, false)?.total),
        }
    }

    fn matching_row(&self, value: i64) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| (row.min..=row.max).contains(&value))
    }

    pub fn draw(&self, random: &mut Random) -> Result<(i64, String), String> {
        let value = self.value(random)?;
        let at = self
            .matching_row(value)
            .ok_or_else(|| format!("{} rolled {value}, and no row has it.", self.dice))?;
        Ok((value, self.rows[at].text.clone()))
    }

    pub fn resolve(&self, random: &mut Random) -> Result<ResolvedRoll, String> {
        let value = self.value(random)?;
        let row = self.matching_row(value);
        let words = row.map_or("No row has this result.", |at| self.rows[at].text.as_str());
        let word = if self.typed.is_some() {
            "Typed"
        } else {
            "Rolled"
        };
        Ok(ResolvedRoll {
            line: format!("{word} {value} on {}: {words}", self.dice),
            row,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Per {
    #[default]
    Day,
    Watch,
    Hours(u64),
    NotRead(String),
}

impl Per {
    pub fn read(word: &str) -> Self {
        match word {
            "day" => Self::Day,
            "watch" => Self::Watch,
            _ => match word
                .strip_suffix('h')
                .and_then(|hours| hours.parse::<u32>().ok())
            {
                Some(hours) if hours > 0 => Self::Hours(u64::from(hours)),
                _ => Self::NotRead(word.to_owned()),
            },
        }
    }

    pub fn warning(&self) -> Option<String> {
        match self {
            Self::NotRead(word) => Some(format!(
                "Splat cannot read how often to check (“per {word}”). It rolls one check each day. Use day, watch or hours such as 4h."
            )),
            _ => None,
        }
    }

    pub fn hours(&self) -> u64 {
        match self {
            Self::Day | Self::NotRead(_) => 24,
            Self::Watch => 8,
            Self::Hours(hours) => *hours,
        }
    }

    pub fn words(&self) -> String {
        match self {
            Self::Day | Self::NotRead(_) => "each day".to_owned(),
            Self::Watch => "each watch".to_owned(),
            Self::Hours(1) => "every hour".to_owned(),
            Self::Hours(hours) => format!("every {hours} hours"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub key: String,
    pub dice: String,
    pub per: Per,
}

/// A table under a marker, with its header row.
pub struct MarkedTable {
    pub heading: Option<String>,
    pub marker: Result<Marker, String>,
    pub rows: Vec<Vec<String>>,
    /// The rows with their links as `[[Name]]`.
    pub markup: Vec<Vec<String>>,
}

pub fn rolls_marker(html: &str) -> Option<Result<Marker, String>> {
    let inner = html.trim().strip_prefix(ROLLS_MARKER)?;
    let inner = inner.strip_suffix("-->").unwrap_or(inner);
    let (mut key, mut dice, mut per) = (None, None, Per::Day);
    for word in inner.split_whitespace() {
        if let Some(value) = word.strip_prefix("key=") {
            key = Some(value.to_owned());
        } else if let Some(value) = word.strip_prefix("dice=") {
            dice = Some(value.to_owned());
        } else if let Some(value) = word.strip_prefix("per=") {
            per = Per::read(value);
        }
    }
    Some(match (key, dice) {
        (Some(key), Some(dice)) => Ok(Marker { key, dice, per }),
        _ => Err("This roll table’s marker needs key= and dice=.".to_owned()),
    })
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Table {
    pub key: String,
    pub dice: String,
    pub path: String,
    pub heading: Option<String>,
    pub per: Per,
    pub problem: Option<String>,
    pub rows: Vec<RollRow>,
    pub markup: Vec<String>,
}

impl Table {
    pub fn name(&self) -> &str {
        #[cfg(any(test, feature = "test-support"))]
        TABLE_NAMES.set(TABLE_NAMES.get() + 1);
        self.heading.as_deref().unwrap_or_else(|| {
            let file = self.path.rsplit('/').next().unwrap_or(&self.path);
            file.strip_suffix(".md").unwrap_or(file)
        })
    }

    pub fn source(&self) -> String {
        format!("{} · {}", self.path, self.key)
    }

    pub fn roll(&self, typed: Option<i64>) -> Result<TableRoll, String> {
        match self.fault() {
            Some(fault) => Err(fault),
            None => Ok(TableRoll {
                key: self.key.clone(),
                dice: self.dice.clone(),
                typed,
                rows: self.rows.clone(),
            }),
        }
    }

    pub fn linked_words(&self, value: i64) -> Option<&str> {
        let at = self
            .rows
            .iter()
            .position(|row| (row.min..=row.max).contains(&value))?;
        self.markup.get(at).map(String::as_str)
    }

    pub fn fault(&self) -> Option<String> {
        let path = &self.path;
        self.problem
            .as_ref()
            .map(|problem| format!("{path}: {problem}"))
    }
}

#[cfg(test)]
thread_local! {
    static TABLE_KEY_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static TABLE_BODIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static TABLE_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn tables_in<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Table> {
    let mut seen = std::collections::HashSet::new();
    let mut tables = Vec::new();
    for (path, body) in notes {
        #[cfg(any(test, feature = "test-support"))]
        TABLE_BODIES.set(TABLE_BODIES.get() + 1);
        for found in marked_tables(body) {
            let Ok(Marker { key, dice, per }) = found.marker else {
                continue;
            };
            #[cfg(test)]
            TABLE_KEY_PROBES.set(TABLE_KEY_PROBES.get() + 1);
            if !seen.insert(key.clone()) {
                continue;
            }
            let (rows, problem) = match table_rows_at(&dice, &found.rows) {
                Ok(rows) => (rows, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            let markup = rows
                .iter()
                .map(|(at, _)| found.markup[*at][1..].join(" · "));
            tables.push(Table {
                key,
                dice,
                path: path.to_owned(),
                heading: found.heading,
                per,
                problem,
                markup: markup.collect(),
                rows: rows.into_iter().map(|(_, row)| row).collect(),
            });
        }
    }
    tables
}

pub fn marked_tables(body: &str) -> Vec<MarkedTable> {
    let mut found = Vec::new();
    if !body.contains(ROLLS_MARKER) {
        return found;
    }
    let (mut heading, mut in_heading, mut marker) = (None::<String>, false, None);
    let mut table: Option<Vec<Vec<String>>> = None;
    let mut link: Option<(String, usize)> = None;
    for event in Parser::new_ext(body, Options::ENABLE_TABLES) {
        let outside = table.is_none();
        let cell = table.as_mut().and_then(|rows| rows.last_mut()?.last_mut());
        match event {
            Event::Start(Tag::Heading { .. }) if outside => {
                marker = None;
                in_heading = true;
                heading = Some(String::new());
            }
            Event::End(TagEnd::Heading(_)) => {
                in_heading = false;
                heading = heading.map(|words| words.trim().to_owned());
                heading = heading.filter(|words| !words.is_empty());
            }
            Event::Text(text) | Event::Code(text) => {
                let heading = heading.as_mut().filter(|_| in_heading);
                if let Some(words) = heading.or(cell) {
                    words.push_str(&text);
                }
            }
            Event::Html(text) if rolls_marker(&text).is_some() => marker = rolls_marker(&text),
            Event::Start(
                Tag::Paragraph | Tag::List(_) | Tag::CodeBlock(_) | Tag::BlockQuote(_),
            ) if outside => marker = None,
            Event::Start(Tag::Table(_)) => table = Some(Vec::new()),
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                table.iter_mut().for_each(|rows| rows.push(Vec::new()));
            }
            Event::Start(Tag::TableCell) => {
                let row = table.as_mut().and_then(|rows| rows.last_mut());
                row.into_iter().for_each(|row| row.push(String::new()));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let target = dest_url.strip_prefix(crate::note::NOTE_LINK);
                link = target.zip(cell).map(|(to, cell)| (to.into(), cell.len()));
            }
            Event::End(TagEnd::Link) => {
                if let (Some((target, start)), Some(cell)) = (link.take(), cell) {
                    let words = cell.split_off(start);
                    let label = if words == target {
                        ""
                    } else {
                        &format!("|{words}")
                    };
                    cell.push_str(&format!("[[{target}{label}]]"));
                }
            }
            Event::End(TagEnd::Table) => {
                if let (Some(marker), Some(markup)) = (marker.take(), table.take()) {
                    let row =
                        |row: &Vec<String>| row.iter().map(|cell| plain_links(cell)).collect();
                    found.push(MarkedTable {
                        heading: heading.clone(),
                        marker,
                        rows: markup.iter().map(row).collect(),
                        markup,
                    });
                }
                table = None;
            }
            _ => {}
        }
    }
    found
}

pub fn fault_count(body: &str) -> usize {
    marked_tables(body)
        .into_iter()
        .map(|table| match table.marker {
            Err(_) => 1,
            Ok(marker) => {
                usize::from(table_rows_at(&marker.dice, &table.rows).is_err())
                    + usize::from(marker.per.warning().is_some())
            }
        })
        .sum()
}

#[test]
fn fault_count_keeps_valid_tables_and_counts_each_invalid_table_once() {
    let valid =
        "<!-- splat:rolls key=a dice=1d4 -->\n\n| d4 | Result |\n|---|---|\n| 1-4 | Fine |\n";
    let broken = valid.replace("1-4", "2-4");
    assert_eq!(fault_count(valid), 0);
    assert_eq!(fault_count(&format!("{valid}\n{broken}\n{broken}")), 2);
    let fortnight = valid.replace("dice=1d4", "dice=1d4 per=fortnight");
    assert_eq!(
        fault_count(&valid.replace("dice=1d4", "dice=1d4 per=watch")),
        0
    );
    assert_eq!(fault_count(&format!("{fortnight}\n{broken}")), 2);
    assert_eq!(fault_count(&fortnight.replace("1-4", "2-4")), 2);
}

const DIE_SIZES: [i64; 7] = [4, 6, 8, 10, 12, 20, 100];

pub fn implied_marker(rows: &[Vec<String>]) -> Option<Marker> {
    if rows.len() < 3 {
        return None;
    }
    // A class progression can cover every face of a d20. Only a marker makes it rollable.
    let header = rows.first()?.first()?;
    if header.trim().eq_ignore_ascii_case("level") {
        return None;
    }
    let dice = match header_dice(header) {
        Some(dice) => dice,
        None => {
            let high = |row: &Vec<String>| Some(parse_range(row.first()?)?.1);
            let highs = rows.iter().skip(1).map(high);
            let high = highs.collect::<Option<Vec<i64>>>()?.into_iter().max()?;
            if !DIE_SIZES.contains(&high) {
                return None;
            }
            format!("1d{high}")
        }
    };
    table_rows_at(&dice, rows).ok()?;
    Some(Marker {
        key: implied_key(rows),
        dice,
        per: Per::Day,
    })
}

fn header_dice(cell: &str) -> Option<String> {
    let cell = cell.trim().to_lowercase();
    let (count, sides) = cell.split_once('d')?;
    let count = if count.is_empty() { "1" } else { count };
    let count = count.parse::<u32>().ok()?;
    let sides = sides.parse::<u32>().ok()?;
    (count > 0 && sides > 1).then(|| format!("{count}d{sides}"))
}

pub fn implied_key(rows: &[Vec<String>]) -> String {
    let cell = rows.first().and_then(|row| row.get(1));
    let words = cell.map_or("", String::as_str).to_lowercase();
    let words: Vec<_> = splat_content::matching::words(&words).collect();
    match words.is_empty() {
        true => "table".to_owned(),
        false => words.join("_"),
    }
}

pub fn marker_line(marker: &Marker) -> String {
    format!("{ROLLS_MARKER}key={} dice={} -->", marker.key, marker.dice)
}

fn parse_range(cell: &str) -> Option<(i64, i64)> {
    let cell = cell.trim();
    if let Ok(value) = cell.parse() {
        return Some((value, value));
    }
    let (min, max) = cell.split_once(['–', '—', '-'])?;
    Some((min.trim().parse().ok()?, max.trim().parse().ok()?))
}

pub fn table_rows_at(dice: &str, rows: &[Vec<String>]) -> Result<Vec<(usize, RollRow)>, String> {
    let (low, high) = Dice::parse(dice)?.range();
    let mut parsed = Vec::new();
    for (at, row) in rows.iter().enumerate().skip(1) {
        let first = row.first().map_or("", String::as_str);
        let Some((min, max)) = parse_range(first) else {
            return Err(format!(
                "The first column must be a number or a range such as 2-5, not “{first}”."
            ));
        };
        parsed.push((
            at,
            RollRow {
                min,
                max,
                text: row[1..].join(" · "),
            },
        ));
    }
    parsed.sort_by_key(|(_, row)| row.min);
    let mut next = i128::from(low);
    for (_, row) in &parsed {
        if i128::from(row.min) < next {
            return Err(format!(
                "{dice} has an overlap at {}. Use each result once.",
                row.min
            ));
        }
        if i128::from(row.min) > next || row.max < row.min {
            return Err(format!("{dice} needs a row for {next}. It has a gap here."));
        }
        next = i128::from(row.max) + 1;
    }
    if next != i128::from(high) + 1 {
        return Err(format!(
            "the table stops at {}, but {dice} rolls up to {high}.",
            next - 1
        ));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_keys_are_checked_once_across_the_campaign() {
        let sizes = [128, 20_000];
        let visits = sizes.map(|count| {
            let notes: Vec<_> = (0..count).map(|n| {
                let path = format!("Gifts/{n:05}.md");
                let text = format!("<!-- splat:rolls key=gift{n} dice=1d2 -->\n\n| d2 | Gift |\n|---|---|\n| 1–2 | A net |\n");
                (path, text)
            }).collect();
            let files = notes.iter().map(|(path, body)| (path.as_str(), body.as_str()));
            TABLE_KEY_PROBES.set(0);
            let tables = tables_in(files.chain([("Twin.md", notes[0].1.as_str())]));
            assert_eq!(tables.len(), count);
            assert_eq!(tables[0].path, notes[0].0);
            assert_eq!(tables[count - 1].path, notes[count - 1].0);
            TABLE_KEY_PROBES.get()
        });
        eprintln!("table key probes at 128 and 20,000 notes: {visits:?}");
        assert!(
            visits
                .iter()
                .zip(sizes)
                .all(|(&seen, count)| (1..=count + 1).contains(&seen)),
            "table key probes at 128 and 20,000 notes: {visits:?}"
        );
    }

    #[test]
    fn small_dice_tables_cover_each_total_once_and_keep_source_rows() {
        let rows = |ranges: &[&str]| {
            std::iter::once("Roll")
                .chain(ranges.iter().copied())
                .enumerate()
                .map(|(at, range)| vec![range.to_owned(), format!("Result {at}")])
                .collect::<Vec<_>>()
        };

        let actual = table_rows_at("2d4", &rows(&["8", "4–5", "2-3", "6—7"])).unwrap();
        let actual: Vec<_> = actual
            .iter()
            .map(|(at, row)| (*at, row.min, row.max, row.text.as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (3, 2, 3, "Result 3"),
                (2, 4, 5, "Result 2"),
                (4, 6, 7, "Result 4"),
                (1, 8, 8, "Result 1"),
            ]
        );

        for (case, ranges, fault) in [
            ("gap", &["1–2", "4–6"][..], "needs a row for 3"),
            ("overlap", &["1–3", "3–6"], "overlap at 3"),
            ("reversed", &["1–0", "1–6"], "needs a row for 1"),
            ("overshoot", &["1–7"], "stops at 7"),
            ("short", &["1–5"], "stops at 5"),
        ] {
            let result = table_rows_at("1d6", &rows(ranges));
            assert!(
                result.as_ref().is_err_and(|why| why.contains(fault)),
                "{case}: {result:?}"
            );
        }
    }
}
