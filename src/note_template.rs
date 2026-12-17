//! Note templates: one store and one fill for every note Splat makes from a template.
//!
//! - **The store** is the campaign's templates folder: `Templates` in the session folder
//!   (`session_notes::TEMPLATES`), which Obsidian's Templates plugin can use too. Each Markdown
//!   file is a template named by its file name. Sessions offer every template; a new World note
//!   of a type takes the one named for its type (`NPC.md`, `Location.md`), when there is one.
//! - **The fill** (`fill`) puts in `{{title}}`, `{{date}}`, `{{date:<format>}}`, `{{time}}`,
//!   `{{time:<format>}}` and the caller's own names (a session's `{{number}}`). A format uses
//!   Obsidian's words (`YYYY-MM-DD`, `dddd, MMMM Do`, `HH:mm`, text in `[brackets]`). Any other
//!   `{{…}}` stays as written, in case it belongs to another plugin.
//! - **The note** (`note_from`) is the filled template with Splat's own properties added: into
//!   the template's own front matter, whose other bytes stay, or as a new one. A template that
//!   holds a note's identity (`splat::content::IDENTITY_FIELDS`, a copy of a note) makes no
//!   note, and the DM is told which template and which properties.
use serde_yaml_ng::{Mapping, Value};
use std::path::{Path, PathBuf};

/// A new template starts with one of these headings. A custom World type can
/// share a template with sessions.
pub const SESSION_TITLE: &str = "# Session {{number}}: {{title}}";
pub const WORLD_TITLE: &str = "# {{title}}";

/// The folder of a campaign's templates, in its session folder.
pub fn folder(sessions: &Path) -> PathBuf {
    sessions.join(crate::session_notes::TEMPLATES)
}

/// One template of the store: its name (the file's), its file, and its words.
pub struct Stored {
    pub name: String,
    pub path: PathBuf,
    pub body: Result<String, String>,
}

/// The store's templates, in no order. An unreadable file still owns its name.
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

/// The template named `name` (in any case), when the store has one.
pub fn named(sessions: &Path, name: &str) -> Option<Stored> {
    stored(sessions)
        .into_iter()
        .find(|template| template.name.eq_ignore_ascii_case(name.trim()))
}

/// A day of the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// `2026-11-01`, as a date field holds it. Other words are no date.
    pub fn parse(words: &str) -> Option<Self> {
        let words = words.trim();
        if words.len() != 10
            || words.bytes().enumerate().any(|(at, b)| {
                if matches!(at, 4 | 7) {
                    b != b'-'
                } else {
                    !b.is_ascii_digit()
                }
            })
        {
            return None;
        }
        let mut parts = words.splitn(3, '-');
        let year = parts.next()?.parse().ok()?;
        let month: u32 = parts.next()?.parse().ok()?;
        let day: u32 = parts.next()?.parse().ok()?;
        let date = Self { year, month, day };
        (year > 0 && (1..=date.days_in_month()).contains(&day)).then_some(date)
    }

    fn days_in_month(self) -> u32 {
        match self.month {
            2 if self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => 0,
        }
    }

    /// Step one calendar day within the four-digit date field.
    pub fn stepped(mut self, forward: bool) -> String {
        if forward && self.day < self.days_in_month() {
            self.day += 1;
        } else if forward && (self.month < 12 || self.year < 9999) {
            self.day = 1;
            if self.month == 12 {
                self.month = 1;
                self.year += 1;
            } else {
                self.month += 1;
            }
        } else if !forward && self.day > 1 {
            self.day -= 1;
        } else if !forward && (self.month > 1 || self.year > 1) {
            if self.month == 1 {
                self.month = 12;
                self.year -= 1;
            } else {
                self.month -= 1;
            }
            self.day = self.days_in_month();
        }
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// 0 for Sunday (Sakamoto's method).
    fn weekday(self) -> usize {
        const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let year = if self.month < 3 {
            self.year - 1
        } else {
            self.year
        };
        let day = year + year / 4 - year / 100
            + year / 400
            + SHIFT[self.month as usize - 1]
            + self.day as i32;
        day.rem_euclid(7) as usize
    }
}

/// What a template's names are filled with.
pub struct Values<'a> {
    pub title: &'a str,
    /// `{{date}}`'s words. A session gives its date field as written.
    pub date_words: &'a str,
    /// The date that `{{date:<format>}}` writes; none leaves it as written.
    pub date: Option<Date>,
    /// The hour and minute that `{{time}}` writes; none leaves it as written.
    pub time: Option<(u32, u32)>,
    /// The caller's own names, without braces, and their words.
    pub own: &'a [(&'a str, String)],
}

impl<'a> Values<'a> {
    /// Now, for a note made now: today's date and this minute (`hermetic::local_stamp`).
    pub fn now(title: &'a str, stamp: &'a str) -> Self {
        let (day, time) = stamp.split_once(' ').unwrap_or((stamp, ""));
        let time = time
            .split_once('-')
            .and_then(|(hour, minute)| Some((hour.parse().ok()?, minute.parse().ok()?)));
        Self {
            title,
            date_words: day,
            date: Date::parse(day),
            time,
            own: &[],
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// `day` and `time` in Obsidian's format words. None: the format needs what is not given.
fn format(words: &str, day: Option<Date>, time: Option<(u32, u32)>) -> Option<String> {
    // The longest first, so `MMMM` is not read as `MM` twice.
    const TOKENS: [&str; 19] = [
        "YYYY", "MMMM", "dddd", "MMM", "ddd", "YY", "MM", "Do", "DD", "HH", "hh", "mm", "M", "D",
        "H", "h", "m", "A", "a",
    ];
    let mut out = String::new();
    let mut rest = words;
    while !rest.is_empty() {
        if let Some(literal) = rest.strip_prefix('[') {
            let end = literal.find(']')?;
            out.push_str(&literal[..end]);
            rest = &literal[end + 1..];
            continue;
        }
        let Some(token) = TOKENS.iter().find(|token| rest.starts_with(**token)) else {
            let letter = rest.chars().next()?;
            out.push(letter);
            rest = &rest[letter.len_utf8()..];
            continue;
        };
        rest = &rest[token.len()..];
        let hour12 = |hour: u32| {
            if hour.is_multiple_of(12) {
                12
            } else {
                hour % 12
            }
        };
        let written = match *token {
            "YYYY" => format!("{:04}", day?.year),
            "YY" => format!("{:02}", day?.year.rem_euclid(100)),
            "MMMM" => MONTHS[day?.month as usize - 1].to_owned(),
            "MMM" => MONTHS[day?.month as usize - 1][..3].to_owned(),
            "MM" => format!("{:02}", day?.month),
            "M" => day?.month.to_string(),
            "DD" => format!("{:02}", day?.day),
            "D" => day?.day.to_string(),
            "Do" => {
                let n = day?.day;
                let suffix = match (n % 10, n % 100) {
                    (_, 11..=13) => "th",
                    (1, _) => "st",
                    (2, _) => "nd",
                    (3, _) => "rd",
                    _ => "th",
                };
                format!("{n}{suffix}")
            }
            "dddd" => DAYS[day?.weekday()].to_owned(),
            "ddd" => DAYS[day?.weekday()][..3].to_owned(),
            "HH" => format!("{:02}", time?.0),
            "H" => time?.0.to_string(),
            "hh" => format!("{:02}", hour12(time?.0)),
            "h" => hour12(time?.0).to_string(),
            "mm" => format!("{:02}", time?.1),
            "m" => time?.1.to_string(),
            "A" => if time?.0 < 12 { "AM" } else { "PM" }.to_owned(),
            _ => if time?.0 < 12 { "am" } else { "pm" }.to_owned(),
        };
        out.push_str(&written);
    }
    Some(out)
}

/// Adapt only the default heading at the start of the body, before filling any names.
pub fn fill_world(mut template: String, title: &str, stamp: &str) -> String {
    let body = crate::session_notes::split_note(&template)
        .map_or(template.as_str(), |(_, body)| body)
        .trim_start_matches(['\r', '\n']);
    if body.lines().next() == Some(SESSION_TITLE) {
        let start = template.len() - body.len();
        template.replace_range(start..start + SESSION_TITLE.len(), WORLD_TITLE);
    }
    fill(&template, &Values::now(title, stamp))
}

/// The template with its names filled. A name it does not know, or a format that needs what is
/// not given, stays as written.
pub fn fill(template: &str, values: &Values<'_>) -> String {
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
            None => values
                .own
                .iter()
                .find(|(own, _)| *own == name)
                .map(|(_, words)| words.clone()),
            Some(("date", words)) => format(words.trim(), values.date, values.time),
            Some(("time", words)) => format(words.trim(), values.date, values.time),
            Some(_) => None,
        };
        match filled {
            Some(words) => out.push_str(&words),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &inner[end + 2..];
    }
    out.push_str(rest);
    out
}

/// A new note's text: the filled template (`filled`), with Splat's properties `own` added. A
/// template with front matter keeps it, and each of `own` is set in it; other bytes stay. A
/// template without one gets one. `name` is the template's, for the fault's words (empty: none).
pub fn note_from(filled: &str, own: &Mapping, name: &str) -> Result<String, String> {
    let named = if name.is_empty() {
        String::new()
    } else {
        format!(" {name}")
    };
    if let Some((front, _)) = crate::session_notes::split_note(filled) {
        // A template made from a note holds that note's identity: the new note would be a
        // second copy of it (`IDENTITY_FIELDS`). It is named, and nothing is made.
        if let crate::world::properties::Properties::Read(fields) =
            crate::world::properties::Properties::read(Some(front))
        {
            let held: Vec<&str> = splat::content::IDENTITY_FIELDS
                .into_iter()
                .filter(|field| fields.contains_key(*field))
                .collect();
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
        splat::content::patch_fields(filled, &changes).map_err(|_| {
            format!(
                "The template{named} has properties at its top that Splat cannot read. Nothing was created. Fix them in Obsidian, then try again."
            )
        })
    } else {
        let yaml = serde_yaml_ng::to_string(own).map_err(|error| error.to_string())?;
        Ok(format!("---\n{yaml}---\n{filled}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values<'a>(own: &'a [(&'a str, String)]) -> Values<'a> {
        Values {
            own,
            ..Values::now("Rook", "2026-11-01 19-05")
        }
    }

    #[test]
    fn names_and_formats_fill_and_an_unknown_one_stays() {
        let own = [("number", "12".to_owned())];
        assert_eq!(
            fill(
                "# {{title}} {{number}}\n{{date}} {{time}} {{date:dddd, MMMM Do YYYY}} {{date:[Week of] D/M/YY h:mm A}} {{unknown}} {{tp.date}} {{date:x}} {{",
                &values(&own),
            ),
            "# Rook 12\n2026-11-01 19:05 Sunday, November 1st 2026 Week of 1/11/26 7:05 PM {{unknown}} {{tp.date}} x {{"
        );
        // A date field that is no date keeps its words, and a format of it stays as written.
        let session = Values {
            date_words: "Midsummer",
            date: None,
            time: None,
            ..values(&own)
        };
        assert_eq!(
            fill("{{date}} {{date:YYYY}} {{time}}", &session),
            "Midsummer {{date:YYYY}} {{time}}"
        );
        assert_eq!(
            [(2024, 2, 29), (2000, 1, 1), (2026, 12, 5)]
                .map(|(year, month, day)| DAYS[Date { year, month, day }.weekday()]),
            ["Thursday", "Saturday", "Saturday"]
        );
    }

    #[test]
    fn a_templates_own_properties_stay_and_splats_are_added() {
        let mut own = Mapping::new();
        own.insert("splat_name".into(), "Rook".into());
        let made = note_from("---\ntags: [npc] # mine\n---\n# Rook\n", &own, "NPC").unwrap();
        assert_eq!(
            made,
            "---\ntags: [npc] # mine\nsplat_name: Rook\n---\n# Rook\n"
        );
        assert_eq!(
            note_from("# Rook\n", &own, "NPC").unwrap(),
            "---\nsplat_name: Rook\n---\n# Rook\n"
        );
        let fault = note_from("---\ntags: [npc\n---\n# Rook\n", &own, "NPC").unwrap_err();
        assert!(
            fault.starts_with("The template NPC has properties"),
            "{fault}"
        );
    }
}
