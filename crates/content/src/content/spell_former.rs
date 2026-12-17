//! Advance a spell once, keeping each other section and all user edits in place.
use super::{
    Entry, builtin, definitions, generated,
    layout::{Document, Flag, FlagKind},
    spell,
};
use crate::markdown_events::offset_events;
use pulldown_cmark::{Event, HeadingLevel, Options, Tag};

pub(super) fn flag(body: &str) -> Option<Flag> {
    let generated = body
        .split_once(generated::MARKER)
        .map_or(body, |(text, _)| text);
    Document::new(generated).section_at_level(spell::DESCRIPTION, Some(HeadingLevel::H2)).is_none().then(|| {
        Flag::of(FlagKind::FormerSpell, 1,
            "Add a Description heading after the Spell table or convert this folder with convert-spells.".into())
    })
}

/// Only a verbatim copy of the old published source can lose its repeated
/// header. Even a single changed word leaves the DM's whole section in place.
fn published(entry: &Entry, source: &str) -> Option<&'static str> {
    let slug = entry
        .fields
        .get("splat_rule")?
        .get("mechanic")?
        .as_str()?
        .strip_prefix("dnd2024:spells/")?;
    let reference = builtin::source_file(&format!("spell/{slug}.md"))?;
    let printed = std::str::from_utf8(reference)
        .ok()?
        .split_once("\n# ")?
        .1
        .split_once('\n')?
        .1
        .split_once("\n> [!note]- Splat data")?
        .0
        .trim();
    if printed.replace("[[../pages/", "[[../../srd-5.2.1/pages/") != source.trim() {
        return None;
    }
    let note = definitions::source_file(&format!("definitions/spells/{slug}.md"))?;
    spell::description(note)
}

const EXTRAS: &str = "> [!note]- Splat data (edit in Splat)\n> <!-- splat:yaml path=splat_spell_extras -->\n> \n> ```yaml\n";

/// The former generator put a non-distance range in the last two lines
/// of the folded extras. Move only this exact shape and an empty Range cell.
/// Other extra fields and any hand-edited cells stay where the DM put them.
fn visible_range(entry: &Entry, text: &mut String) -> Option<()> {
    let spell = entry.spell()?;
    let mode = spell.casting.get("range")?.get("mode")?.as_str()?;
    let (_, printed) = spell.facts().into_iter().find(|(key, _)| *key == "Range")?;
    let table = Document::new(text)
        .section_at_level("Spell", Some(HeadingLevel::H2))?
        .table(&["Field", "Value"])?;
    let row = table.row("Range")?.first()?.line_range(text);
    if &text[row.clone()] != "| Range |  |\n" {
        return None;
    }
    let end = table.end(text);
    let (before, extras) = text.rsplit_once(EXTRAS)?;
    let rest = extras.strip_suffix(&format!("> range:\n>   mode: {mode}\n> ```\n\n"))?;
    if before.len() < end {
        return None;
    }
    if rest.is_empty() {
        text.truncate(before.len());
    } else {
        text.truncate(before.len() + EXTRAS.len() + rest.len());
        text.push_str("> ```\n\n");
    }
    text.insert_str(end, "\n%% splat shape=range_mode %%\n");
    text.replace_range(row, &format!("| Range | {printed} |\n"));
    Some(())
}

/// Find the end of the table and its machine hints. Never search for a row
/// by its words inside code examples or inside the description itself.
fn after_table(body: &str) -> Result<usize, String> {
    let section = Document::new(body)
        .section_at_level("Spell", Some(HeadingLevel::H2))
        .ok_or("The Spell heading is missing.")?;
    let table = section
        .table(&["Field", "Value"])
        .ok_or("The spell table is missing.")?;
    let mut at = table.end(body);
    for line in body[at..section.range().end].split_inclusive('\n') {
        let raw = line.trim();
        if !(raw.is_empty()
            || raw.ends_with(" %%")
                && (raw.starts_with("%% splat shape=") || raw.starts_with("%% splat omit=")))
        {
            break;
        }
        at += line.len();
    }
    Ok(at)
}

/// An old spell could put prose directly under its title, after its table,
/// or under its own heading. Keep that heading as part of the description.
/// A folded data block and personal notes never supply a spell's effects.
fn author_text(body: &str, table_end: usize) -> (usize, bool) {
    let mut sections = Vec::new();
    sections.push(0..0);
    sections.extend(
        offset_events(body, Options::empty()).filter_map(|(event, range)| {
            matches!(
                event,
                Event::Start(Tag::Heading {
                    level: HeadingLevel::H1 | HeadingLevel::H2,
                    ..
                })
            )
            .then_some(range)
        }),
    );
    sections.push(body.len()..body.len());
    for pair in sections.windows(2) {
        let head = &pair[0];
        let title = body[head.clone()].trim();
        let name = title.trim_matches('#').trim().to_ascii_lowercase();
        if matches!(name.as_str(), "rule" | "personal notes") || name.starts_with("splat data") {
            continue;
        }
        let table = name == "spell" && title.starts_with("##");
        let start = if table { table_end } else { head.end };
        let Some(section) = body.get(start..pair[1].start) else {
            continue;
        };
        let words = section.trim_start();
        if words.is_empty()
            || words.starts_with("> [!note]- Splat data")
            || words.starts_with("<!-- splat:")
        {
            continue;
        }
        if title.starts_with("##") && !table {
            return (head.start, true);
        }
        return (
            start + section.len() - section.trim_start_matches('\n').len(),
            false,
        );
    }
    (table_end, false)
}

/// The campaign loader supplies the original bytes as the write baseline.
/// An edited import must never acquire a new checksum that declares it intact.
pub fn convert(entry: &Entry, text: &str) -> Result<Option<String>, String> {
    if !entry
        .flags
        .iter()
        .any(|flag| flag.kind == FlagKind::FormerSpell)
    {
        return Ok(None);
    }
    let text = text.replace("\r\n", "\n");
    let copy = generated::parts(&text);
    if text.contains(generated::MARKER) && !copy.intact {
        return Err(
            "The generated part of this spell has edits. Check it before conversion.".into(),
        );
    }
    let prefix = text
        .strip_suffix(entry.body.as_str())
        .ok_or("The spell changed.")?;
    let body = copy
        .generated
        .strip_prefix(prefix)
        .ok_or("Check the generated spell marker.")?;
    let mut after = copy.generated.to_owned();
    let heading = format!("## {}", spell::DESCRIPTION);
    if let Some(source) =
        Document::new(body).section_at_level("Source text", Some(HeadingLevel::H2))
    {
        let range = source.range();
        let before = body[..range.start].trim_end_matches('\n');
        let start = before
            .strip_suffix("## Source text")
            .ok_or("Check the Source text heading.")?
            .len();
        let words = &body[range.clone()];
        if let Some(description) = published(entry, words) {
            let end = range.start + words.trim_end().len();
            after.replace_range(
                prefix.len() + start..prefix.len() + end,
                &format!("{heading}\n\n{description}"),
            );
            let _ = visible_range(entry, &mut after);
        } else {
            after.replace_range(prefix.len() + start..prefix.len() + before.len(), &heading);
        }
    } else {
        let (at, nest) = author_text(body, after_table(body)?);
        let gap = if body[..at].ends_with("\n\n") {
            ""
        } else {
            "\n\n"
        };
        let subheading = if nest { "#" } else { "" };
        after.insert_str(
            prefix.len() + at,
            &format!("{gap}{heading}\n\n{subheading}"),
        );
    }
    if copy.intact {
        after = generated::stamped(&after, copy.notes);
    }
    let checked = Entry::parse(&entry.path, &after)?;
    if !checked.flags.is_empty() || *checked.fields != *entry.fields {
        return Err("The converted spell would change the saved fields.".into());
    }
    Ok(Some(after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_spell_conversion_keeps_edits_and_respects_the_import_stamp() {
        let text = include_str!("../../../../tests/fixtures/writer/spell.md")
            .replace("## Description\n\n", "")
            .replace(
                "Keep this prose.",
                "A mark.\n\n```md\n## Description\n```\n\n## Extra\n\nKeep this.",
            )
            .replace("| Level | 1 |", "| Level | 1 |\n| My field | Keep. |");
        let notes = "\n## Personal notes\n\nAt the inn.\n";
        let stamped = generated::stamped(&text, notes);
        let convert_once = |text: &str| {
            let entry = Entry::parse("Rook.md", text).unwrap();
            convert(&entry, text)
        };
        let edited = stamped.replace("A mark.", "My mark.");
        assert!(convert_once(&edited).is_err());
        let converted = convert_once(&stamped.replace('\n', "\r\n"))
            .unwrap()
            .unwrap();
        let parts = generated::parts(&converted);
        assert!(parts.intact);
        assert_eq!(parts.notes, notes);
        assert_eq!(
            parts.generated,
            text.replace("A mark.", "## Description\n\nA mark.")
        );
        assert_eq!(convert_once(&converted).unwrap(), None);
        let attack = "Make a ranged spell attack. On a hit, the target takes 2d6 Fire damage.";
        let blank = text.split_once("A mark.").unwrap().0;
        for (old, expected) in [
            (
                blank.replace("## Spell", &format!("{attack}\n\n## Spell")),
                attack.to_owned(),
            ),
            (
                format!("{blank}## Effects\n\n{attack}\n\n## Rule\n\nOther words."),
                format!("### Effects\n\n{attack}"),
            ),
            (
                format!("{blank}## Personal notes\n\nOnly I know."),
                String::new(),
            ),
        ] {
            let converted = convert_once(&old).unwrap().unwrap();
            assert_eq!(spell::description(&converted).unwrap(), expected);
        }
    }

    #[test]
    fn only_an_unedited_source_loses_the_repeated_casting_header() {
        let migrate = |text: &str| {
            let entry = Entry::parse("Coals.md", text).unwrap();
            convert(&entry, text).unwrap().unwrap()
        };
        for (slug, printed) in [
            ("prestidigitation", None),
            ("shield", Some("Self")),
            ("greater_restoration", Some("Touch")),
        ] {
            let current =
                definitions::source_file(&format!("definitions/spells/{slug}.md")).unwrap();
            let reference =
                std::str::from_utf8(builtin::source_file(&format!("spell/{slug}.md")).unwrap())
                    .unwrap();
            let source = reference
                .split_once("\n# ")
                .unwrap()
                .1
                .split_once('\n')
                .unwrap()
                .1
                .split_once("\n> [!note]-")
                .unwrap()
                .0
                .trim()
                .replace("[[../pages/", "[[../../srd-5.2.1/pages/");
            let description = spell::description(current).unwrap();
            let mut former = current.replace(
                &format!("## Description\n\n{description}"),
                &format!("## Source text\n\n{source}"),
            );
            if let Some(printed) = printed {
                former = former
                    .replace(&format!("| Range | {printed} |"), "| Range |  |")
                    .replace("\n%% splat shape=range_mode %%\n", "");
                if former.contains(EXTRAS) {
                    former.truncate(former.len() - "> ```\n\n".len());
                } else {
                    former.push_str(EXTRAS);
                }
                former.push_str(&format!(
                    "> range:\n>   mode: {}\n> ```\n\n",
                    printed.to_lowercase()
                ));
            }
            assert_eq!(migrate(&former), current, "{slug}");
            let changed =
                former.replace("## Source text", "## Source text\n\nKeep this custom rule.");
            assert_eq!(
                migrate(&changed),
                changed.replace("## Source text", "## Description")
            );
        }
    }
}
