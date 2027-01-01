//! The templates in the session folder's `Templates`, and the names filled in them: `{{title}}`,
//! `{{date}}`, `{{date:<format>}}`, `{{time}}` and the caller's own. Other names stay as written.
use crate::persistence::Campaign;
use crate::session_notes::CampaignFolders;
use crate::world::properties::Properties;
use jiff::{civil, fmt::strtime::BrokenDownTime};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;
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

pub fn stored(sessions: &Path, campaign: Option<&Campaign>) -> Result<Vec<Stored>, String> {
    use splat_content::file_fault::FileFault;
    let templates = folder(sessions);
    let fault = |error| FileFault::read(&templates, &error).message();
    let entries = match std::fs::read_dir(&templates) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(fault(error)),
    };
    CampaignFolders::new(campaign.map(|c| c.files_in(sessions))).check_folder(&templates)?;
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(fault)?.path();
        if !splat::content::is_note_file(&path) {
            continue;
        }
        let body = std::fs::read_to_string(&path).map_err(|error| {
            let fault = FileFault::read(&path, &error);
            if error.kind() == std::io::ErrorKind::InvalidData {
                format!("{} Save it as UTF-8.", fault.headline())
            } else {
                fault.message()
            }
        });
        let name = path
            .file_stem()
            .expect("a template file")
            .to_string_lossy()
            .into_owned();
        files.push(Stored { name, path, body });
    }
    Ok(files)
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().expect("a template file").to_string_lossy()
}

/// The preview and the write must agree even when the directory order changes.
fn unique<T>(mut files: Vec<T>, path: impl Fn(&T) -> &Path) -> BTreeMap<String, Result<T, String>> {
    files.sort_unstable_by(|a, b| path(a).cmp(path(b)));
    let mut types = BTreeMap::new();
    for next in files {
        let name = path(&next)
            .file_stem()
            .expect("a template file")
            .to_string_lossy()
            .to_ascii_lowercase();
        types
            .entry(name)
            .and_modify(|found: &mut Result<T, String>| {
                if let Ok(first) = found {
                    *found = Err(format!(
                        "{} and {} match the same type. Rename one template.",
                        file_name(path(first)),
                        file_name(path(&next))
                    ));
                }
            })
            .or_insert(Ok(next));
    }
    types
}

pub(crate) fn by_type(
    campaign: &Campaign,
    index: Option<&crate::lookup::ContentIndex>,
    kind: &crate::world::WorldType,
) -> Result<Option<Stored>, String> {
    use crate::content_workspace::{CampaignDocument, CampaignReadError};
    use crate::world::{template_name, uses_template};
    let folder = campaign.read_folder()?;
    let document = CampaignDocument::read_in(campaign, &folder);
    let index = index.filter(|i| i.belongs_to(campaign));
    // An explicit Create can still use the starter sections that this campaign offered.
    // Never borrow the replacement campaign’s settings or drop a promised template.
    if matches!(document, Err(CampaignReadError::Replaced(_)))
        && index.is_some_and(|i| !uses_template(i, kind))
    {
        return Ok(None);
    }
    let prior = index.map(|i| &i.template_folder);
    let sessions =
        crate::session_notes::FolderChoice::for_templates(&document, prior).current(campaign)?;
    let files = stored(&sessions, Some(campaign))?;
    let template = unique(files, |file| &file.path)
        .remove(&template_name(kind))
        .transpose()?;
    if let Some(file) = &template
        && let Ok(text) = &file.body
    {
        world_properties(&file.path, text)?;
    }
    Ok(template)
}

/// A readable template still has a name to show when its properties block creation.
#[derive(Clone, PartialEq)]
pub(crate) struct Preview {
    pub hint: String,
    pub properties: Result<(), String>,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Hints {
    pub folder_error: Option<String>,
    pub previews: imbl::OrdMap<String, Result<Preview, String>>,
    /// Unreadable files and Splat entries belong to the campaign catalogue as well.
    /// Keep their identity by file, even when two files give the same preview.
    pub catalogue: imbl::OrdMap<PathBuf, Result<u64, String>>,
}

impl Hints {
    pub(crate) fn failed(why: String) -> Self {
        Self {
            folder_error: Some(why),
            ..Self::default()
        }
    }
}

/// A template’s ordinary text does not change its preview. Create reads it at the press.
pub(crate) fn hints<'a>(
    root: &Path,
    sessions: &Path,
    files: Result<impl Iterator<Item = (&'a Path, Result<&'a str, &'a String>)>, &'a String>,
) -> Hints {
    let files = match files {
        Ok(files) => files.collect::<Vec<_>>(),
        Err(why) => return Hints::failed(why.clone()),
    };
    let mut catalogue = imbl::OrdMap::new();
    if crate::world::scan_reaches(root, &folder(sessions)) {
        for &(path, body) in &files {
            let name = file_name(path);
            if let Ok(text) = body {
                let (entry, faults) = splat::content::file_reading(&name, text);
                if !entry && faults.is_empty() {
                    continue;
                }
            }
            if !name.starts_with('.')
                && !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink() || m.is_dir())
            {
                let revision = body.map(crate::lookup::text_hash).map_err(Clone::clone);
                catalogue.insert(path.to_owned(), revision);
            }
        }
    }
    let previews = unique(files, |file| file.0)
        .into_iter()
        .map(|(name, file)| {
            let hint = file.and_then(|(path, body)| match body {
                Err(why) => Err(why.clone()),
                Ok(text) => {
                    let mut hint = format!("Template · {}", file_name(path));
                    let title = session_heading(text);
                    if text
                        .match_indices("{{number}}")
                        .any(|(at, _)| title.as_ref().is_none_or(|range| !range.contains(&at)))
                    {
                        hint.push_str(" · World leaves {{number}} as written.");
                    }
                    Ok(Preview {
                        hint,
                        properties: world_properties(path, text),
                    })
                }
            });
            (name, hint)
        })
        .collect();
    Hints {
        folder_error: None,
        previews,
        catalogue,
    }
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
        if *token == "Do" {
            out.push_str(&crate::design::ordinal(day?.0.day().into()));
            continue;
        }
        let of = match letter {
            'Y' | 'M' | 'D' | 'd' => BrokenDownTime::from(day?.0),
            _ => BrokenDownTime::from(time?),
        };
        out.push_str(&of.to_string(code).ok()?);
    }
    Some(out)
}

fn session_heading(template: &str) -> Option<std::ops::Range<usize>> {
    let body = crate::session_notes::split_note(template)
        .map_or(template, |(_, body)| body)
        .trim_start_matches(['\r', '\n']);
    let start = template.len() - body.len();
    (body.lines().next() == Some(SESSION_TITLE)).then_some(start..start + SESSION_TITLE.len())
}

/// Adapt only the default heading at the start of the body, before filling any names.
pub fn fill_world(mut template: String, title: &str, campaign: &str, stamp: &str) -> String {
    if let Some(title) = session_heading(&template) {
        template.replace_range(title, WORLD_TITLE);
    }
    let own = [("campaign", campaign.to_owned())];
    let own = &own;
    let now = Values::now(title, stamp);
    fill(&template, &Values { own, ..now })
}

/// The words that a name in a template stands for. `None` when Splat does not know it.
fn named_words(name: &str, values: &Values<'_>) -> Option<String> {
    match name.split_once(':') {
        None if name == "title" => Some(values.title.trim().to_owned()),
        None if name == "date" => Some(values.date_words.to_owned()),
        None if name == "time" => format("HH:mm", None, values.time),
        None => {
            let own = values.own.iter().find(|(own, _)| *own == name);
            own.map(|(_, words)| words.clone())
        }
        Some(("date" | "time", words)) => format(words.trim(), values.date, values.time),
        Some(_) => None,
    }
}

/// Replace each name for which `put` supplies words.
fn with_names(text: &str, mut put: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let inner = &rest[start + 2..];
        let Some(end) = inner.find("}}").filter(|end| !inner[..*end].contains('\n')) else {
            out.push_str("{{");
            rest = inner;
            continue;
        };
        match put(inner[..end].trim()) {
            Some(words) => out.push_str(&words),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &inner[end + 2..];
    }
    out + rest
}

pub fn fill(template: &str, values: &Values<'_>) -> String {
    let front = crate::session_notes::split_note(template).map_or(0, |(front, _)| front.len());
    let (front, body) = template.split_at(front);
    let as_is = |text| with_names(text, |name| named_words(name, values));
    let front = filled_front(front, values).unwrap_or_else(|| as_is(front));
    front + &as_is(body)
}

/// The properties with their names filled in. Each value then reads as the words that it shows:
/// `of: {{campaign}}, {{date}} # home` in the campaign `Emberfall: The Return`. A letter that nobody
/// types stands for each name first, so YAML says which value the name is in. `None`: not read.
fn filled_front(front: &str, values: &Values<'_>) -> Option<String> {
    let mut names = Vec::new();
    let mut text = with_names(front, |name| {
        let words = named_words(name, values)?;
        let letter = placeholder(names.len());
        names.push((letter, words));
        Some(letter.into())
    });
    let read = |text: &str| match Properties::read(Some(text)) {
        Properties::Read(fields) => Some(Value::Mapping(fields)),
        _ => None,
    };
    let mut fields = read(&text)?;
    for (letter, words) in names {
        let (mut as_text, mut typed, mut shown) = (fields.clone(), fields, None);
        each_text(&mut as_text, &mut |value, of| {
            if of.contains(letter) {
                *value = of.replace(letter, &words).into();
                shown = Some(of);
            }
        });
        // `number: {{number}}` stays a number.
        each_text(&mut typed, &mut |value, of| {
            if of.contains(letter)
                && let Ok(own @ (Value::Number(_) | Value::Bool(_))) =
                    serde_yaml_ng::from_str(&of.replace(letter, &words))
            {
                *value = own;
            }
        });
        let at = text.find(letter)?;
        let name = at..at + letter.len_utf8();
        let single = |words: &str| words.replace('\'', "''");
        let double = words.replace('\\', "\\\\").replace('"', "\\\"");
        let mut ways = vec![
            (name.clone(), words.clone()),
            (name.clone(), single(&words)),
            (name.clone(), double),
        ];
        // A value without quotes gets them when its words need them.
        if let Some(shown) = shown
            && let Some((before, after)) = shown.split_once(letter)
            && let Some(start) = text[..name.start].strip_suffix(before)
            && text[name.end..].starts_with(after)
        {
            let quoted = format!("'{}'", single(&shown.replace(letter, &words)));
            ways.push((start.len()..name.end + after.len(), quoted));
        }
        (text, fields) = ways.into_iter().find_map(|(place, new)| {
            let mut next = text.clone();
            next.replace_range(place, &new);
            let now = read(&next).filter(|now| *now == as_text || *now == typed)?;
            Some((next, now))
        })?;
    }
    Some(text)
}

/// Each text in a value, also the name of a property.
fn each_text(value: &mut Value, act: &mut impl FnMut(&mut Value, String)) {
    match value {
        Value::String(words) => {
            let words = words.clone();
            act(value, words);
        }
        Value::Sequence(items) => items.iter_mut().for_each(|item| each_text(item, act)),
        Value::Mapping(fields) => {
            let old = std::mem::take(fields).into_iter();
            fields.extend(old.map(|(mut key, mut value)| {
                each_text(&mut key, act);
                each_text(&mut value, act);
                (key, value)
            }));
        }
        _ => {}
    }
}

fn placeholder(at: usize) -> char {
    char::from_u32(0xF0000 + at as u32).unwrap_or_default()
}

/// A placeholder is a value, even in an unquoted property. Check the structure
/// before substitution. The write also checks the actual values in `note_from`.
fn world_properties(path: &Path, text: &str) -> Result<(), String> {
    let Some((front, _)) = crate::session_notes::split_note(text) else {
        return Ok(());
    };
    let mut next = 0;
    let front = with_names(front, |_| {
        let letter = placeholder(next);
        next += 1;
        Some(letter.into())
    });
    check_properties(
        &Properties::read(Some(&front)),
        &format!(" {}", file_name(path)),
    )
}

fn check_properties(read: &Properties, named: &str) -> Result<(), String> {
    match read {
        Properties::Unread { .. } => Err(format!(
            "The template{named} has properties that Splat cannot read. Fix them in Obsidian."
        )),
        Properties::None => Ok(()),
        Properties::Read(fields) => {
            let mut held = splat::content::IDENTITY_FIELDS.to_vec();
            held.retain(|field| fields.contains_key(*field));
            if held.is_empty() {
                return Ok(());
            }
            Err(format!(
                "The template{named} is a copy of a note: it has {}. Nothing was created. Delete those properties from the template in Obsidian, then try again.",
                held.join(", ")
            ))
        }
    }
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
    check_properties(&read, &named)?;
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
        // A name can be a part of a value, with quotes, a comment or a list around it.
        let own = [
            ("campaign", "Emberfall: \"The Return\"".to_owned()),
            ("number", "12".to_owned()),
        ];
        let values = Values {
            own: &own,
            ..Values::now("Nerava's Rest, #2", "2026-11-01 19-05")
        };
        for (line, filled_in) in [
            (
                "{{campaign}} # {{title}}",
                "'Emberfall: \"The Return\"' # Nerava's Rest, #2",
            ),
            (
                "{{campaign}}, {{date}}",
                "'Emberfall: \"The Return\", 2026-11-01'",
            ),
            ("'{{title}}' # home", "'Nerava''s Rest, #2' # home"),
            ("'It''s {{title}}'", "'It''s Nerava''s Rest, #2'"),
            ("'Élan''s {{title}}'", "'Élan''s Nerava''s Rest, #2'"),
            (
                "|\n  “Beware”\n  {{title}}",
                "|\n  “Beware”\n  Nerava's Rest, #2",
            ),
            (
                "\"{{title}} in {{campaign}}\"",
                "\"Nerava's Rest, #2 in Emberfall: \\\"The Return\\\"\"",
            ),
            ("Of {{title}}", "'Of Nerava''s Rest, #2'"),
            (
                "[{{title}}, npc, {by: {{campaign}}}]",
                "['Nerava''s Rest, #2', npc, {by: 'Emberfall: \"The Return\"'}]",
            ),
            (
                "\n  - {{campaign}}\n  - At {{title}}",
                "\n  - 'Emberfall: \"The Return\"'\n  - 'At Nerava''s Rest, #2'",
            ),
            ("Part {{number}} # {{number}}", "Part 12 # 12"),
            ("{{number}} # of 20", "12 # of 20"),
            (
                "|\n  {{campaign}} # {{number}}",
                "|\n  Emberfall: \"The Return\" # 12",
            ),
            ("{{tale}}, {{date}}", "{{tale}}, 2026-11-01"),
        ] {
            let filled = fill(&format!("---\nof: {line}\n---\n"), &values);
            assert_eq!(filled, format!("---\nof: {filled_in}\n---\n"), "{line}");
        }
    }
}
