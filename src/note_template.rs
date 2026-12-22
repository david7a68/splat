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
            None => {
                let own = values.own.iter().find(|(own, _)| *own == name);
                own.map(|(_, words)| words.clone())
            }
            Some(("date" | "time", words)) => format(words.trim(), values.date, values.time),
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

pub fn note_from(filled: &str, own: &Mapping, name: &str) -> Result<String, String> {
    let Some((front, _)) = crate::session_notes::split_note(filled) else {
        let yaml = serde_yaml_ng::to_string(own).map_err(|error| error.to_string())?;
        return Ok(format!("---\n{yaml}---\n{filled}"));
    };
    let named = if name.is_empty() {
        String::new()
    } else {
        format!(" {name}")
    };
    if let Properties::Read(fields) = Properties::read(Some(front)) {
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
    splat::content::patch_fields(filled, &changes).map_err(|_| {
        format!(
            "The template{named} has properties at its top that Splat cannot read. Nothing was created. Fix them in Obsidian, then try again."
        )
    })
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
