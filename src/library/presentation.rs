//! Library navigation and reading order, independent of note storage.
use crate::design;
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use splat::content::Entry;
use std::ops::Range;

#[derive(
    Clone, Copy, Default, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize,
)]
pub enum Section {
    #[default]
    All,
    Creatures,
    Spells,
    Items,
    Characters,
    Rules,
    Glossary,
    Encounters,
    World,
    Other,
    Unreadable,
    PackageDetails,
}

impl Section {
    /// The groups of the sections. A list of all kinds has the kinds in the same order.
    pub const GROUPS: &[(&str, &[Self])] = &[
        ("", &[Self::All]),
        (
            "Game content",
            &[Self::Creatures, Self::Spells, Self::Items],
        ),
        ("Characters", &[Self::Characters]),
        ("Game rules", &[Self::Rules, Self::Glossary]),
        ("Preparation", &[Self::Encounters]),
        ("Campaign", &[Self::World]),
        ("Package", &[Self::Other]),
        ("Cannot be read", &[Self::Unreadable, Self::PackageDetails]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All kinds",
            Self::Creatures => "Creatures",
            Self::Spells => "Spells",
            Self::Items => "Items",
            Self::Characters => "Character options",
            Self::Rules => "Rules",
            Self::Glossary => "Glossary",
            Self::Encounters => "Encounters",
            Self::World => "World",
            Self::Other => "Other entries",
            Self::Unreadable => "Cannot be read",
            Self::PackageDetails => "Package details",
        }
    }

    pub fn filtered(self) -> Option<splat::content::creature_filter::Filtered> {
        use splat::content::creature_filter::Filtered;
        match self {
            Self::Creatures => Some(Filtered::Creature),
            Self::Spells => Some(Filtered::Spell),
            Self::Items => Some(Filtered::Item),
            _ => None,
        }
    }

    /// The kind of a new entry that the DM makes from this section.
    pub fn new_kind(self) -> &'static str {
        match self {
            Self::Spells => "spell",
            Self::Items => "item",
            Self::Characters => "feat",
            Self::Rules | Self::Glossary => "rule",
            _ => "creature",
        }
    }

    pub fn for_entry(entry: &Entry) -> Self {
        Self::for_kind(category(entry))
    }

    pub fn for_kind(kind: &str) -> Self {
        match kind {
            "creature" => Self::Creatures,
            "spell" => Self::Spells,
            "item" | "magic_item" | "equipment" | "container" => Self::Items,
            "class" | "subclass" | "class_feature" | "species" | "background" | "feat" => {
                Self::Characters
            }
            "glossary" => Self::Glossary,
            "rule" | "rule_group" | "effect" | "table" => Self::Rules,
            "encounter" | "encounter_group" | "sequence" | "strategy" | "seed" => Self::Encounters,
            "world" => Self::World,
            "package" => Self::PackageDetails,
            _ => Self::Other,
        }
    }
}

pub use splat::content::dm_words::{NEW_KINDS, PACKAGE_MEANS, RARE_KINDS, kind_help, kind_word};

/// The words for what an entry is: `monster ooze` finds creatures, and `npc` finds World notes.
pub(crate) fn kind_words(entry: &Entry) -> String {
    match entry.kind.as_str() {
        "creature" => "Creature Monster".into(),
        "world" => crate::world::type_label(&crate::world::world_type(entry)),
        _ => kind_word(category(entry)),
    }
}

pub(crate) fn category(entry: &Entry) -> &str {
    entry
        .fields
        .conversion_heading()
        .category
        .unwrap_or_else(|| entry.category())
}

pub fn book_case(value: &str) -> String {
    value
        .replace('_', " ")
        .split_whitespace()
        .map(crate::design::reader::human_label)
        .collect::<Vec<_>>()
        .join(" ")
}

/// What an entry is: `NPC`, `Creature`, `Magic item`.
pub fn kind_label(entry: &Entry) -> String {
    if entry.kind == "world" {
        return crate::world::type_label(&crate::world::world_type(entry));
    }
    let item = entry.fields.get("splat_item");
    match item.and_then(|item| item.get("rarity")) {
        Some(_) => "Magic item".into(),
        None => kind_word(category(entry)),
    }
}

pub fn subtitle(entry: &Entry) -> String {
    if entry.kind == "package" {
        return "Package".into();
    }
    let mut category = kind_label(entry);
    if entry.kind == "world" {
        return match &*crate::world::status_words(entry) {
            "" => category,
            status => format!("{category} · {status}"),
        };
    }
    if let Some(fact) = list_fact(entry) {
        category.push_str(" · ");
        category.push_str(&fact);
    }
    let parent = entry.fields.conversion_heading().parent;
    let line = match parent {
        Some(parent) if !parent.eq_ignore_ascii_case(&entry.name) => {
            format!("{category} · {parent}")
        }
        _ => category,
    };
    match values_not_read(entry) {
        Some(words) => format!("{} {words} · {line}", design::icons::WARN),
        None => line,
    }
}

pub fn values_not_read(entry: &Entry) -> Option<String> {
    let count = entry.flags.len();
    let read = ["creature", "spell", "item"].contains(&entry.kind.as_str());
    (read && count > 0).then(|| design::count(count, "value not read", "values not read"))
}

pub fn list_subtitle(line: &str, source: Option<&str>) -> String {
    match source {
        Some(source) => format!("{line} · {source}"),
        None => line.to_owned(),
    }
}

/// The warning for a first heading that is not the entry's name, and the place of its words.
/// A heading with a character of Markdown has no such place: the correction could lose a link
/// or a style.
pub fn heading_differs(entry: &Entry) -> Option<(String, Option<Range<usize>>)> {
    let (body, name) = (&entry.body, &entry.name);
    let mut events = splat::content::note_events(body);
    let mut depth = 0;
    let (_, range) = events.find(|(event, _)| {
        let top = depth == 0;
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        let level = HeadingLevel::H1;
        top && matches!(event, Event::Start(Tag::Heading { level: it, .. }) if *it == level)
    })?;
    let source = body[range.clone()].trim_start_matches('#').trim();
    let inside = events.take_while(|(event, _)| !matches!(event, Event::End(TagEnd::Heading(_))));
    let words = inside.filter_map(|(event, _)| match event {
        Event::Text(words) | Event::Code(words) => Some(words.into_string()),
        _ => None,
    });
    let words: String = words.collect();
    let marked = source.contains(|c| r"*_~=^%$#|`<>[]\".contains(c));
    let start = range.start + body[range].find(source)?;
    let place = (!marked).then_some(start..start + source.len());
    let warning = format!("The first heading says {words}, but the name is {name}.");
    (!source.is_empty() && words != *name).then_some((warning, place))
}

/// The note with the entry's name in its first heading.
pub fn name_heading(text: &str, entry: &Entry) -> Option<String> {
    let text = splat_content::normalise_line_endings(text);
    let mut body = entry.body.to_string();
    let head = text.strip_suffix(&body)?;
    body.replace_range(heading_differs(entry)?.1?, &entry.name);
    Some(format!("{head}{body}"))
}

pub fn challenge_text(entry: &Entry) -> Option<&str> {
    let text = entry.fields.get("splat_creature")?["cr_text"].as_str()?;
    (!text.trim().is_empty()).then_some(text)
}

fn list_fact(entry: &Entry) -> Option<String> {
    if category(entry) == "creature" {
        let cr = challenge_text(entry)?.split_whitespace().next()?;
        return Some(format!("CR {cr}"));
    }
    if let Some(spell) = entry.fields.get("splat_spell") {
        return Some(match spell["level"].as_u64()? {
            0 => "Cantrip".into(),
            level => format!("Level {level}"),
        });
    }
    Some(book_case(
        entry.fields.get("splat_item")?["rarity"].as_str()?,
    ))
}

pub fn spell_subtitle_fact(entry: &Entry) -> Option<String> {
    let spell = entry
        .fields
        .get("splat_spell")
        .filter(|_| entry.kind == "spell")?;
    let kind = super::spell_kind(spell).map(|(_, reader)| reader);
    kind.or_else(|| list_fact(entry))
}

pub fn class_level(entry: &Entry) -> Option<String> {
    let scope = &entry.fields.get("splat_rule")?["parameters"]["class_scope"];
    let level = scope["minimum_level"].as_u64()?;
    let mut letters = scope["class"].as_str()?.chars();
    let first = letters.next()?.to_uppercase();
    Some(format!("{first}{} · Level {level}", letters.as_str()))
}

pub struct ReadingSection<'a> {
    pub title: String,
    pub body: &'a str,
}

pub fn printed_prose(text: &str) -> String {
    let bold = |paragraph: &str| {
        let paragraph = paragraph.trim_start();
        match crate::design::reader::run_in_title(paragraph) {
            Some(title) => format!("**{title}.**{}", &paragraph[title.len() + 1..]),
            None => paragraph.to_owned(),
        }
    };
    text.split("\n\n")
        .map(bold)
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn spell_markdown(description: &str, builtin: bool) -> String {
    if builtin {
        printed_prose(&overview_markdown(description))
    } else {
        description.to_owned()
    }
}

pub fn hidden_provenance_line(line: &str) -> bool {
    let line = line.trim().trim_end_matches('\\');
    line.starts_with("<!-- SRD page ")
        || line.starts_with("Original layout: [[")
        || ((line.starts_with("%% splat omit=") || line.starts_with("%% splat shape="))
            && line.ends_with(" %%"))
}

/// The words of a note without the lines that only say where they come from.
pub fn overview_markdown(source: &str) -> String {
    let lines = source.lines().filter(|line| !hidden_provenance_line(line));
    lines.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// The words and the signed numbers of a text, in one row.
fn flat(text: &str) -> String {
    let sign = |c| match c {
        '−' | '–' => '-',
        c if c == '-' || c == '+' || c.is_alphanumeric() => c,
        _ => ' ',
    };
    let text: String = text.to_lowercase().chars().map(sign).collect();
    let words: Vec<_> = text.split_whitespace().collect();
    format!(" {} ", words.join(" "))
}

/// The printed text without the lines at its start that one of the facts on the page has
/// whole. A line with one other value stays.
pub fn without_shown(source: &str, facts: &[String]) -> String {
    let facts: Vec<_> = facts.iter().map(|fact| flat(fact)).collect();
    let top = source.find("\n#").unwrap_or(source.len());
    // A quote stays whole.
    let kept = source[..top].lines().filter(|raw| {
        let line = flat(raw);
        let words = !line.trim().is_empty() && !raw.trim_start().starts_with('>');
        !words || !facts.iter().any(|fact| fact.contains(&line))
    });
    let kept: Vec<_> = kept.collect();
    overview_markdown(&format!("{}{}", kept.join("\n"), &source[top..]))
}

pub fn reading_body<'a>(entry: Option<&Entry>, body: &'a str) -> std::borrow::Cow<'a, str> {
    match entry {
        Some(entry)
            if super::creature::has_stats(entry)
                || matches!(entry.kind.as_str(), "spell" | "item") =>
        {
            splat::content::stat_blocks::reading_body(entry, body).into()
        }
        _ => body.into(),
    }
}

pub fn entry_sections<'a>(
    entry: Option<&Entry>,
    body: &'a str,
    name: &str,
) -> Vec<ReadingSection<'a>> {
    reading_sections(body, name)
        .into_iter()
        .filter(|section| {
            if entry.is_some_and(|e| ["creature", "spell", "item"].contains(&e.kind.as_str()))
                && overview_markdown(section.body).trim().is_empty()
            {
                return false;
            }
            section.title != "Personal notes"
                || section.body.trim() != "This section is kept when the sheet refreshes."
        })
        .collect()
}

pub fn reading_sections<'a>(body: &'a str, name: &str) -> Vec<ReadingSection<'a>> {
    let body = body.trim_start();
    let body = body.strip_prefix(&format!("# {name}\n")).unwrap_or(body);
    let headings: Vec<_> =
        splat_content::markdown_events::offset_events(body, pulldown_cmark::Options::empty())
            .filter_map(|(event, range)| {
                if matches!(event, Event::Start(Tag::BlockQuote(_)))
                    && body[range.clone()].starts_with("> [!note]- Splat data")
                {
                    // The words below the data are the note's own.
                    return Some(("Overview".into(), range));
                }
                if !matches!(
                    event,
                    Event::Start(Tag::Heading {
                        level: HeadingLevel::H2,
                        ..
                    })
                ) {
                    return None;
                }
                let title = Parser::new(&body[range.clone()])
                    .filter_map(|event| match event {
                        Event::Text(text) | Event::Code(text) => Some(text.into_string()),
                        _ => None,
                    })
                    .collect::<String>();
                Some((title, range))
            })
            .collect();
    let mut sections = Vec::new();
    let intro = &body[..headings.first().map_or(body.len(), |h| h.1.start)];
    if !intro.trim().is_empty() {
        sections.push(ReadingSection {
            title: "Overview".into(),
            body: intro,
        });
    }
    for (index, (title, range)) in headings.iter().enumerate() {
        let next = headings.get(index + 1).map_or(body.len(), |h| h.1.start);
        sections.push(ReadingSection {
            title: title.clone(),
            body: &body[range.end..next],
        });
    }
    sections.retain(visible_reading_section);
    sections
}

pub fn visible_reading_section(section: &ReadingSection<'_>) -> bool {
    section.title != "Splat data"
        && Parser::new_ext(section.body, pulldown_cmark::Options::ENABLE_TABLES).any(|event| {
            match event {
                Event::Text(text) | Event::Code(text) => !text.trim().is_empty(),
                Event::Start(Tag::Image { .. }) | Event::Rule => true,
                _ => false,
            }
        })
}
