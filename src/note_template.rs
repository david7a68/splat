//! The templates in the session folder's `Templates`, and the names filled in them: `{{title}}`,
//! `{{date}}`, `{{date:<format>}}`, `{{time}}` and the caller's own. Other names stay as written.
use crate::world::properties::Properties;
use jiff::{civil, fmt::strtime::BrokenDownTime};
use serde_yaml_ng::{Mapping, Value};
use std::path::{Path, PathBuf};

pub const SESSION_TITLE: &str = "# Session {{number}}: {{title}}";
pub const WORLD_TITLE: &str = "# {{title}}";

pub fn folder(sessions: &Path) -> PathBuf {
    sessions.join(crate::session_notes::TEMPLATES)
}

pub struct Stored {
    pub name: String,
    pub path: PathBuf,
    pub body: Result<String, String>,
}

pub fn stored(sessions: &Path) -> Vec<Stored> {
    std::fs::read_dir(folder(sessions))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| splat::content::is_note_file(&file.path()))
        .filter_map(|file| {
            let path = file.path();
            Some(Stored {
                name: path.file_stem()?.to_string_lossy().into_owned(),
                body: std::fs::read_to_string(&path)
                    .map_err(splat_content::file_fault::on_read(&path)),
                path,
            })
        })
        .collect()
}

pub fn named(sessions: &Path, name: &str) -> Option<Stored> {
    stored(sessions)
        .into_iter()
        .find(|template| template.name.eq_ignore_ascii_case(name.trim()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date(pub civil::Date);

impl Date {
    pub fn parse(words: &str) -> Option<Self> {
        let words = words.trim();
        let date: civil::Date = words.parse().ok()?;
        (date.to_string() == words).then_some(Self(date))
    }

    /// A date as the DM types it: `2027-01-03`, `today`, `3 january`, `jan 3 2027`. Without a year
    /// it is the one nearest to `today`, or with `to_come` the next one.
    pub fn typed(words: &str, today: Self, to_come: bool) -> Option<Self> {
        if let Some(date) = Self::parse(words) {
            return Some(date);
        }
        let words = words.to_lowercase();
        if words.trim() == "today" {
            return Some(today);
        }
        let parts = words.split([' ', ',', '.']);
        let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
        let (first, second, year) = match *parts.as_slice() {
            [first, second] => (first, second, None),
            [first, second, year] if year.len() == 4 => (first, second, Some(year)),
            _ => return None,
        };
        let day = |part: &str| {
            let endings = ["st", "nd", "rd", "th"];
            let number = endings.iter().find_map(|end| part.strip_suffix(end));
            number.unwrap_or(part).parse::<i8>().ok()
        };
        let month = |part: &str| {
            let name = |month| civil::date(2000, month, 1).strftime("%B").to_string();
            (1..=12).find(|month| part.len() >= 3 && name(*month).to_lowercase().starts_with(part))
        };
        let (day, month) = match month(second) {
            Some(month) => (day(first)?, month),
            None => (day(second)?, month(first)?),
        };
        if let Some(year) = year {
            return civil::Date::new(year.parse().ok()?, month, day)
                .ok()
                .map(Self);
        }
        // Eight years hold each 29 February.
        (today.0.year() - 8..=today.0.year() + 8)
            .filter_map(|year| civil::Date::new(year, month, day).ok())
            .filter(|date| !to_come || *date >= today.0)
            .min_by_key(|date| date.duration_since(today.0).abs())
            .map(Self)
    }

    /// The next likely day of play, from `today` on. It keeps the usual step between the last of
    /// `days`: a group that plays on Thursdays gets a Thursday. With one day the step is a week.
    pub fn next_likely(days: impl Iterator<Item = Self>, today: Self) -> Self {
        let between = |from: civil::Date, to: civil::Date| to.duration_since(from).as_hours() / 24;
        let mut days = Vec::from_iter(days.map(|day| day.0));
        days.sort_unstable();
        days.dedup();
        let Some(last) = days.last() else {
            return today;
        };
        let recent = days[days.len().saturating_sub(6)..].windows(2);
        let mut steps = Vec::from_iter(recent.map(|two| between(two[0], two[1])));
        steps.sort_unstable();
        let usual = steps.get(steps.len().saturating_sub(1) / 2);
        let usual = usual.copied().unwrap_or(7);
        let late = between(*last, today.0).max(1);
        let ahead = jiff::Span::new().days((late + usual - 1) / usual * usual);
        Self(last.checked_add(ahead).unwrap_or(today.0))
    }

    /// Such as `Sunday 3 January 2027`.
    pub fn words(self) -> String {
        self.0.strftime("%A %-d %B %Y").to_string()
    }

    /// The month and the year, such as `Dec 2026`.
    pub fn month(self) -> String {
        self.0.strftime("%b %Y").to_string()
    }

    pub fn stepped(self, forward: bool) -> String {
        let next = if forward {
            self.0.tomorrow()
        } else {
            self.0.yesterday()
        };
        next.unwrap_or(self.0).to_string()
    }
}

pub struct Values<'a> {
    pub title: &'a str,
    pub date_words: &'a str,
    pub date: Option<Date>,
    pub time: Option<civil::Time>,
    pub own: &'a [(&'a str, String)],
}

impl<'a> Values<'a> {
    pub fn now(title: &'a str, stamp: &'a str) -> Self {
        let (day, time) = stamp.split_once(' ').unwrap_or((stamp, ""));
        let time = civil::Time::strptime("%H-%M", time).ok();
        Self {
            title,
            date_words: day,
            date: Date::parse(day),
            time,
            own: &[],
        }
    }
}

fn format(words: &str, day: Option<Date>, time: Option<civil::Time>) -> Option<String> {
    // The longest first, so `MMMM` is not read as `MM` twice.
    const TOKENS: [(&str, &str); 19] = [
        ("YYYY", "%Y"),
        ("MMMM", "%B"),
        ("dddd", "%A"),
        ("MMM", "%b"),
        ("ddd", "%a"),
        ("YY", "%y"),
        ("MM", "%m"),
        ("Do", "%-d"),
        ("DD", "%d"),
        ("HH", "%H"),
        ("hh", "%I"),
        ("mm", "%M"),
        ("M", "%-m"),
        ("D", "%-d"),
        ("H", "%-H"),
        ("h", "%-I"),
        ("m", "%-M"),
        ("A", "%p"),
        ("a", "%P"),
    ];
    let mut out = String::new();
    let mut rest = words;
    while let Some(letter) = rest.chars().next() {
        if let Some(literal) = rest.strip_prefix('[') {
            let (literal, after) = literal.split_once(']')?;
            out.push_str(literal);
            rest = after;
            continue;
        }
        let Some((token, code)) = TOKENS.iter().find(|(token, _)| rest.starts_with(token)) else {
            out.push(letter);
            rest = &rest[letter.len_utf8()..];
            continue;
        };
        rest = &rest[token.len()..];
        let of = match letter {
            'Y' | 'M' | 'D' | 'd' => BrokenDownTime::from(day?.0),
            _ => BrokenDownTime::from(time?),
        };
        out.push_str(&of.to_string(code).ok()?);
        if *token == "Do" {
            let n = day?.0.day();
            out.push_str(match (n % 10, n) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            });
        }
    }
    Some(out)
}

/// Adapt only the default heading at the start of the body, before filling any names.
pub fn fill_world(mut template: String, title: &str, campaign: &str, stamp: &str) -> String {
    let body = crate::session_notes::split_note(&template)
        .map_or(template.as_str(), |(_, body)| body)
        .trim_start_matches(['\r', '\n']);
    if body.lines().next() == Some(SESSION_TITLE) {
        let start = template.len() - body.len();
        template.replace_range(start..start + SESSION_TITLE.len(), WORLD_TITLE);
    }
    let own = [("campaign", campaign.to_owned())];
    let own = &own;
    let now = Values::now(title, stamp);
    fill(&template, &Values { own, ..now })
}

/// A name that is the whole value of a property, with quotes when YAML needs them:
/// `campaign: {{campaign}}` in the campaign `Emberfall: The Return`.
fn property(words: String) -> String {
    match serde_yaml_ng::from_str::<Value>(&words) {
        Ok(Value::Number(_) | Value::Bool(_)) => words,
        Ok(Value::String(read)) if read == words => words,
        _ => {
            splat::content::yaml::words(&words).map_or(words, |quoted| quoted.trim_end().to_owned())
        }
    }
}

pub fn fill(template: &str, values: &Values<'_>) -> String {
    let front = crate::session_notes::split_note(template).map_or(0, |(front, _)| front.len());
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let inner = &rest[start + 2..];
        let Some(end) = inner.find("}}").filter(|end| !inner[..*end].contains('\n')) else {
            out.push_str("{{");
            rest = inner;
            continue;
        };
        let name = inner[..end].trim();
        let filled = match name.split_once(':') {
            None if name == "title" => Some(values.title.trim().to_owned()),
            None if name == "date" => Some(values.date_words.to_owned()),
            None if name == "time" => format("HH:mm", None, values.time),
            None => {
                let own = values.own.iter().find(|(own, _)| *own == name);
                own.map(|(_, words)| words.clone())
            }
            Some(("date" | "time", words)) => format(words.trim(), values.date, values.time),
            Some(_) => None,
        };
        let after = &inner[end + 2..];
        let line = out.rsplit('\n').next().unwrap_or_default();
        let whole = template.len() - rest.len() + start < front
            && (line.ends_with(": ") || line.trim_start() == "- ")
            && after.trim_start_matches(' ').starts_with(['\r', '\n']);
        match filled {
            Some(words) if whole => out.push_str(&property(words)),
            Some(words) => out.push_str(&words),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn note_from(filled: &str, own: &Mapping, name: &str) -> Result<String, String> {
    let Some((front, _)) = crate::session_notes::split_note(filled) else {
        let yaml = splat::content::yaml::words(own)?;
        return Ok(format!("---\n{yaml}---\n{filled}"));
    };
    let named = if name.is_empty() {
        String::new()
    } else {
        format!(" {name}")
    };
    let read = Properties::read(Some(front));
    if let Properties::Read(fields) = &read {
        // A copy of a note holds its identity: the new note would be a second copy of it.
        let mut held = splat::content::IDENTITY_FIELDS.to_vec();
        held.retain(|field| fields.contains_key(*field));
        if !held.is_empty() {
            return Err(format!(
                "The template{named} is a copy of a note: it has {}. Nothing was created. Delete those properties from the template in Obsidian, then try again.",
                held.join(", ")
            ));
        }
    }
    let changes: Vec<(&str, Option<Value>)> = own
        .iter()
        .filter_map(|(key, value)| Some((key.as_str()?, Some(value.clone()))))
        .collect();
    splat::content::patch_fields(filled, &changes).map_err(|why| match read {
        Properties::Read(_) => format!("Nothing was created from the template{named}. {why}"),
        _ => format!(
            "The template{named} has properties at its top that Splat cannot read. Nothing was created. Fix them in Obsidian, then try again."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_reads_as_the_dm_types_it() {
        let today = Date::parse("2026-12-23").unwrap();
        // Each one for a session to come, then for one that was played.
        for (words, next, nearest) in [
            ("2025-01-03", "2025-01-03", "2025-01-03"),
            ("Today", "2026-12-23", "2026-12-23"),
            ("3 january", "2027-01-03", "2027-01-03"),
            ("Dec 23rd", "2026-12-23", "2026-12-23"),
            ("22 dec.", "2027-12-22", "2026-12-22"),
            ("sept 1", "2027-09-01", "2026-09-01"),
            ("29 feb", "2028-02-29", "2028-02-29"),
            ("March 1, 2024", "2024-03-01", "2024-03-01"),
        ] {
            for (to_come, date) in [(true, next), (false, nearest)] {
                let read = Date::typed(words, today, to_come).map(|date| date.0.to_string());
                assert_eq!(read.as_deref(), Some(date), "{words}");
            }
        }
        for words in [
            "",
            "3",
            "january",
            "3 ja",
            "3 january 27",
            "31 june",
            "3 4",
            "2027-1-3",
        ] {
            assert_eq!(Date::typed(words, today, false), None, "{words}");
        }
        let day = Date::typed("3 jan", today, true).unwrap();
        assert_eq!(day.words(), "Sunday 3 January 2027");
    }

    #[test]
    fn a_new_session_gets_the_next_likely_day() {
        let day = |words| Date::parse(words).unwrap();
        // Today is a Wednesday.
        for (days, next) in [
            (&[][..], "2026-12-23"),
            (&["2026-12-22"], "2026-12-29"),
            (&["2026-12-16"], "2026-12-23"),
            // Prepared on the day that was played, and ahead.
            (&["2026-12-16", "2026-12-23"], "2026-12-30"),
            (&["2026-12-24", "2026-12-31"], "2027-01-07"),
            // Thursdays with one missed, in the order that the folder gives them.
            (
                &["2026-11-05", "2026-11-26", "2026-11-12", "2026-12-03"],
                "2026-12-24",
            ),
            (&["2026-12-06", "2026-12-20", "2026-12-20"], "2027-01-03"),
        ] {
            let days = days.iter().map(|words| day(words));
            let found = Date::next_likely(days, day("2026-12-23"));
            assert_eq!(found, day(next));
        }
    }

    #[test]
    fn a_template_fills_its_names_and_keeps_its_properties() {
        let own = [("number", "12".to_owned())];
        let rook = Values {
            own: &own,
            ..Values::now("Rook", "2026-11-01 19-05")
        };
        // A date field that is no date keeps its words, and a format of it stays as written.
        let summer = Values {
            date_words: "Midsummer",
            date: None,
            time: None,
            ..rook
        };
        let template = "# {{title}} {{number}}\n{{date}} {{time}} {{date:dddd, MMMM Do YYYY}} {{date:[Week of] D/M/YY h:mm A}} {{unknown}} {{tp.date}} {{date:x}} {{";
        assert_eq!(
            fill(template, &rook),
            "# Rook 12\n2026-11-01 19:05 Sunday, November 1st 2026 Week of 1/11/26 7:05 PM {{unknown}} {{tp.date}} x {{"
        );
        let filled = fill("{{date}} {{date:YYYY}} {{time}}", &summer);
        assert_eq!(filled, "Midsummer {{date:YYYY}} {{time}}");
        let mut own = Mapping::new();
        own.insert("splat_name".into(), "Rook".into());
        let made = |template: &str| note_from(template, &own, "NPC");
        let name = "splat_name: Rook\n---\n# Rook\n";
        let with = made("---\ntags: [npc] # mine\n---\n# Rook\n").unwrap();
        assert_eq!(with, format!("---\ntags: [npc] # mine\n{name}"));
        assert_eq!(made("# Rook\n").unwrap(), format!("---\n{name}"));
        let mut guild = own.clone();
        guild.insert("splat_type".into(), "guild".into());
        let typed = note_from("---\nsplat_type: faction\n---\n", &guild, "Faction").unwrap();
        assert_eq!(typed, "---\nsplat_type: guild\nsplat_name: Rook\n---\n");
        let fault = made("---\ntags: [npc\n---\n# Rook\n").unwrap_err();
        assert!(fault.starts_with("The template NPC has properties"));
        let listed = "---\nsplat_type:\n- Ash # mine\n---\n";
        let fault = note_from(listed, &guild, "Faction").unwrap_err();
        let why = "Nothing was created from the template Faction. splat_type has a comment";
        assert!(fault.starts_with(why), "{fault}");
        // YAML reads `: ` in a value as a second property.
        let front = "of: {{title}}\nnumber: {{number}}\nby: \"{{title}}\"\n";
        let template = format!("---\n{front}---\nOf: {{{{title}}}}\n");
        let filled = fill(
            &template,
            &Values {
                title: "Rook: Returned",
                ..rook
            },
        );
        let front = "of: 'Rook: Returned'\nnumber: 12\nby: \"Rook: Returned\"\n";
        assert_eq!(filled, format!("---\n{front}---\nOf: Rook: Returned\n"));
    }
}
