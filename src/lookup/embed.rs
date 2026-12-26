//! What an embed of a note shows (`![[Note]]`, `![[Note#Heading]]`): the one rule every reader
//! asks. `ContentIndex::resolve_link` finds the note.
use super::ContentIndex;
use crate::world::Go;
use splat::content::links::{Inside, LinkFile, LinkText};
use std::ops::Range;
use uuid::Uuid;

pub const DEPTH: usize = 3;

pub fn target(line: &str) -> Option<(&str, Option<&str>)> {
    let line = line.trim();
    let links = crate::world::each_link(line);
    let [(range, true, _, _)] = links.as_slice() else {
        return None;
    };
    if *range != (0..line.len()) {
        return None;
    }
    let inner = &line[reference(line, 0..line.len())?];
    let link @ LinkText { name, heading } = LinkText::of(inner);
    (!name.is_empty()
        && link.file() == LinkFile::Note
        && !name.contains(['[', ']'])
        && heading.is_none_or(|heading| !heading.is_empty() && !heading.starts_with('^')))
    .then_some((name, heading))
}

pub fn reference(source: &str, line: Range<usize>) -> Option<Range<usize>> {
    let words = source.get(line.clone())?;
    let link = Inside::whole(words.trim().strip_prefix('!')?)?.target;
    let blanks = |words: &str| words.len() - words.trim_start().len();
    let start = line.start + blanks(words) + "![[".len() + blanks(link);
    let path = link.trim();
    (!path.is_empty()).then_some(start..start + path.len())
}

pub fn part(body: &str, heading: Option<&str>) -> Option<String> {
    let body = crate::note_editor::comments::without_comments(body);
    match heading {
        Some(heading) => crate::note_draft::headings::headings(&body).section_text(heading),
        None => Some(body.trim().to_owned()).filter(|words| !words.is_empty()),
    }
}

#[derive(Clone, Copy)]
pub enum Fault<'a> {
    Missing,
    NoSection(&'a str),
    Many(usize),
    Itself,
    Again,
    Unreadable,
}

impl Fault<'_> {
    pub fn words(self, name: &str) -> String {
        match self {
            Self::Missing => format!(
                "No note is named {name}, so its embed shows nothing. Correct the note name in the embed."
            ),
            Self::NoSection(heading) => format!(
                "{name} has no heading “{heading}”, so its embed shows nothing. Correct the heading in the embed."
            ),
            Self::Many(count) => format!(
                "{count} notes are named {name}, so its embed shows nothing. Add the note’s folder to the embed."
            ),
            Self::Itself => {
                format!("This note embeds itself ({name}), so the embed shows nothing.")
            }
            Self::Again => {
                format!("{name} is already shown around this embed, so the embed shows nothing.")
            }
            Self::Unreadable => {
                format!("{name} cannot be read now, so its embed shows nothing.")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Note {
        file: super::NoteFile,
        label: String,
        words: String,
    },
    Fault(String),
    Link,
}

pub fn shown(
    index: &ContentIndex,
    (name, heading): (&str, Option<&str>),
    from: Option<&super::NoteFile>,
    chain: &[Uuid],
) -> Shown {
    let target = match heading {
        Some(heading) => format!("{name}#{heading}"),
        None => name.to_owned(),
    };
    let fault = |fault: Fault| Shown::Fault(fault.words(name));
    let at = match index.resolve_link(&target, from) {
        Go::Item(at, _) => at,
        Go::Own(_) => return fault(Fault::Itself),
        Go::Many(found, _) => return fault(Fault::Many(found.len())),
        Go::Missing(_) => return fault(Fault::Missing),
        _ => return Shown::Link,
    };
    let item = &index.items[at];
    if chain.last() == Some(&item.entry.id) {
        fault(Fault::Itself)
    } else if chain.contains(&item.entry.id) {
        fault(Fault::Again)
    } else if !item.is_private() || chain.len() > DEPTH {
        Shown::Link
    } else {
        match (part(&item.entry.body, heading), heading) {
            (Some(words), _) => Shown::Note {
                file: super::NoteFile::of(&item.entry),
                label: index.name_of(item).to_owned(),
                words,
            },
            (None, Some(heading)) => fault(Fault::NoSection(heading)),
            (None, None) => Shown::Link,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn an_embed_line_names_a_note_or_its_heading() {
        for name in [
            "Ferry",
            "St. Elia",
            "St.Elia",
            "Ferry.md",
            "Bestiary.html.md",
        ] {
            assert_eq!(target(&format!("![[{name}]]")), Some((name, None)));
        }
        assert_eq!(
            target("  ![[Places/Ferry#Guards|the guards]] "),
            Some(("Places/Ferry", Some("Guards")))
        );
        for not in [
            "![[map.png]]",
            "![[Map.PNG]]",
            "![[March.m4a]]",
            "![[Handout.PDF]]",
            "![[Handout.docx]]",
            "![[Budget.CSV]]",
            "![[Readme.txt]]",
            "![[Maps.zip]]",
            "![[Bestiary.HTML]]",
            "![[Sheet.json]]",
            "![[Camp.heic]]",
            "![[Journal.aac]]",
            "![[Coast.canvas]]",
            "![[Ferry#^iron]]",
            "See ![[Ferry]]",
            "[[Ferry]]",
            "![[]]",
            "![[Ferry]] ![[Ford]]",
            "![[Ferry|the ferry]] remains closed beside ![[Ford]]",
        ] {
            assert_eq!(target(not), None, "{not}");
        }
    }

    /// A section's words come from the note without its comments: a heading inside a comment
    /// is none, and the words around a cut comment stay hidden.
    #[test]
    fn an_embeds_words_leave_out_the_notes_comments() {
        let body = "Riddle.\n\n%%\n## Answer\n\nThe answer is fog.\n%%\n\n## Clue\n\nGrey %%fog%% at dawn.\n";
        assert_eq!(super::part(body, Some("Answer")), None);
        assert_eq!(
            super::part(body, Some("Clue")).as_deref(),
            Some("Grey  at dawn.")
        );
        let whole = super::part(body, None).unwrap();
        assert!(!whole.contains("fog"), "{whole}");
    }
}
