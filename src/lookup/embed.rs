//! What an embed of a note shows (`![[Note]]`, `![[Note#Heading]]`): the one rule every reader
//! asks. The link resolver of the content index (`ContentIndex::resolve_link`) finds the note;
//! this module says which words show, or the named state (`Fault`) that shows in their place.
//! Sessions' Read and the reader of World and Lookup (`kit::markdown`) both draw by it.
use super::ContentIndex;
use crate::world::Go;
use std::ops::Range;
use uuid::Uuid;

/// How many embeds deep a reader shows a note's words: a note's own embeds (one), their embeds
/// (two), and theirs (three). An embed one level deeper is drawn as a link to its note.
pub const DEPTH: usize = 3;

/// The target (a note's name or path) and the heading, if any, of words that are only an embed
/// of a note or of a note's heading: one link (`world::each_link`), an embed, whose bytes are
/// the whole trimmed words. An embed of a file that is not a note (an image), or of a block
/// (`#^id`), is not one; nor are words with more than the embed (an alias's paragraph that goes
/// on after it, a second embed).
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
    let (name, heading) = match inner.split_once('#') {
        Some((name, heading)) => (name.trim(), Some(heading.trim())),
        None => (inner.trim(), None),
    };
    let file = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let other_file = file.contains('.') && !file.ends_with(".md");
    (!name.is_empty()
        && !other_file
        && !name.contains(['[', ']'])
        && heading.is_none_or(|heading| !heading.is_empty() && !heading.starts_with('^')))
    .then_some((name, heading))
}

/// The editable part of an embed: its path and optional heading. Keep the
/// surrounding marks and any alias in the file when the DM replaces it.
pub fn reference(source: &str, line: Range<usize>) -> Option<Range<usize>> {
    let rest = source
        .get(line.clone())?
        .trim_start()
        .strip_prefix("![[")?
        .trim_start();
    let start = line.end - rest.len();
    let path = rest
        .trim_end()
        .strip_suffix("]]")?
        .split('|')
        .next()?
        .trim_end();
    (!path.is_empty()).then_some(start..start + path.len())
}

/// The words of a note's `body` that a reader shows (`note_editor::comments::without_comments`),
/// all of them or the part under `heading`; none when there are none. The comments come out of
/// the whole body first, so a heading inside a comment is no heading, and no comment shows
/// through a cut. Every embed's words come from here: the index's and the disk's.
pub fn part(body: &str, heading: Option<&str>) -> Option<String> {
    let body = crate::note_editor::comments::without_comments(body);
    match heading {
        Some(heading) => {
            let found = crate::note_draft::headings::headings(&body);
            crate::note_draft::headings::section_text(&body, &found, heading)
        }
        None => Some(body.trim().to_owned()).filter(|words| !words.is_empty()),
    }
}

/// Why an embed of a note shows nothing: each a named state, never a silent pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No note has the name.
    Missing { name: String },
    /// The note has no such heading.
    NoSection { name: String, heading: String },
    /// Two or more notes have the name.
    Many { name: String, count: usize },
    /// The note embeds itself.
    Itself { name: String },
    /// The note is already shown around this embed: an embed of an embed came back to it.
    Again { name: String },
    /// The note's file cannot be read now (gone or unreadable since the index read it).
    Unreadable { name: String },
}

impl crate::design::outcome::Fault for Fault {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::NeedsFixing
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        match self {
            Self::Missing { name } => crate::sentence!(
                "No note is named {}, so its embed shows nothing. Correct the note name in the embed.",
                name
            ),
            Self::NoSection { name, heading } => crate::sentence!(
                "{} has no heading “{}”, so its embed shows nothing. Correct the heading in the embed.",
                name,
                heading
            ),
            Self::Many { name, count } => crate::sentence!(
                "{} notes are named {}, so its embed shows nothing. Add the note’s folder to the embed.",
                count,
                name
            ),
            Self::Itself { name } => crate::sentence!(
                "This note embeds itself ({}), so the embed shows nothing.",
                name
            ),
            Self::Again { name } => crate::sentence!(
                "{} is already shown around this embed, so the embed shows nothing.",
                name
            ),
            Self::Unreadable { name } => {
                crate::sentence!("{} cannot be read now, so its embed shows nothing.", name)
            }
        }
    }
}

/// What an embed shows in a reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The note's words, or its heading's, as the index read them, under the note's name.
    Note {
        /// The embedded note's file.
        file: super::NoteFile,
        label: String,
        words: String,
    },
    /// Nothing, and why.
    Fault(Fault),
    /// The embed stays a link: to a Library entry (it has its own reader), to an empty note, to
    /// something that is not a note, or one level deeper than `DEPTH`.
    Link,
}

/// What the embed `name#heading` shows in the file `from` of the note `chain.last()`, where
/// `chain` is the notes shown around it, the outermost first (one note: an embed of the note the
/// reader shows). The words come from the index, never from the disk. O(the embedded note's
/// words).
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
    let fault = |fault: Fault| Shown::Fault(fault);
    match index.resolve_link(&target, from) {
        Go::Item(at, _) => {
            let item = &index.items[at];
            let id = item.entry.id;
            if chain.last() == Some(&id) {
                fault(Fault::Itself {
                    name: name.to_owned(),
                })
            } else if chain.contains(&id) {
                fault(Fault::Again {
                    name: name.to_owned(),
                })
            } else if !item.is_campaign_note() || chain.len() > DEPTH {
                Shown::Link
            } else {
                match (part(&item.entry.body, heading), heading) {
                    (Some(words), _) => Shown::Note {
                        file: super::NoteFile::of(&item.entry),
                        label: index.name_of(item).to_owned(),
                        words,
                    },
                    (None, Some(heading)) => fault(Fault::NoSection {
                        name: name.to_owned(),
                        heading: heading.to_owned(),
                    }),
                    // An empty note: nothing to show, and nothing wrong.
                    (None, None) => Shown::Link,
                }
            }
        }
        // A note's embed of its own heading.
        Go::Own(_) => fault(Fault::Itself {
            name: name.to_owned(),
        }),
        Go::Many(found) => fault(Fault::Many {
            name: name.to_owned(),
            count: found.len(),
        }),
        Go::Missing(_) => fault(Fault::Missing {
            name: name.to_owned(),
        }),
        _ => Shown::Link,
    }
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn an_embed_line_names_a_note_or_its_heading() {
        assert_eq!(target("![[Ferry]]"), Some(("Ferry", None)));
        assert_eq!(
            target("  ![[Places/Ferry#Guards|the guards]] "),
            Some(("Places/Ferry", Some("Guards")))
        );
        for not in [
            "![[map.png]]",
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
