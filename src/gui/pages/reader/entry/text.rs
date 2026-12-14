//! What an entry reader shows of an entry's words, worked out once for each version of them.
//!
//! [`EntryText::new`] reads the entry once: the body as the reader reads it (a stat block's
//! vitals and a spell's or an item's table taken out), its sections, the parts of the common
//! layout (`details::plan`) or of a styled stat block (`stat_block::plan`), and the words of the
//! closed end sections. Every text the reader gives to a Markdown document is one shared string
//! here. The entry view keeps one for each revision of what its words come from
//! ([`EntryView::new`](super::EntryView::new)), so a frame that changes nothing makes no text
//! and compares none: the documents know their words by their address.
use super::{Source, details, stat_block};
use crate::library::{creature, presentation};
use crate::lookup::NoteFile;
use crate::rolls::RollSource;
use gpui::SharedString;
use splat::content::{Entry, Reading};

/// An entry's words as the reader shows them (see the module).
pub struct EntryText {
    pub(super) entry: Option<Entry>,
    pub(super) name: SharedString,
    pub(super) source: Source,
    /// The file links resolve from, and the source shared by all its roll controls.
    pub(super) document: Option<NoteFile>,
    pub(super) rolls: RollSource,
    pub(super) reading: Option<Reading>,
    /// A reading's summary.
    pub(super) summary: Option<SharedString>,
    /// A creature's Skills row as Markdown, each bonus a dice link (`creature::skills_markdown`).
    pub(super) skills: Option<SharedString>,
    pub(super) content: Content,
    /// The words of the closed end sections.
    pub(super) reference: Reference,
}

/// What the entry says, as its layout draws it.
pub(super) enum Content {
    /// A styled stat block: its head, then each section's rules prose under its heading.
    Styled(Vec<(Option<SharedString>, stat_block::Prose)>),
    /// The common layout, after a stat head when `stat_head` (a creature the DM wrote).
    Common {
        stat_head: bool,
        parts: Vec<details::Part>,
    },
}

/// The words of the closed end sections.
pub(super) struct Reference {
    /// A reading's source text.
    pub source_text: Option<SharedString>,
    /// Each section with Splat's data in it: its title and its words.
    pub technical: Vec<(SharedString, SharedString)>,
    pub styled: bool,
}

impl EntryText {
    /// The entry `name`, its parsed `entry` (none for an unreadable file), the `body` to read
    /// (usually `entry.body`), and where it comes from.
    pub fn new(name: &str, entry: Option<&Entry>, body: &str, source: Source) -> Self {
        let reading = entry.and_then(|entry| entry.reading().ok().flatten());
        Self::read(name, entry, reading, body, source)
    }

    /// As `new`, with the entry's `reading` already read from it (an index item's, the
    /// Library's parse), so the title above the reader and the reader read one value.
    pub fn read(
        name: &str,
        entry: Option<&Entry>,
        reading: Option<Reading>,
        body: &str,
        source: Source,
    ) -> Self {
        #[cfg(test)]
        crate::library::view::entry_work(crate::library::view::EntryWork::Text);
        let body = presentation::reading_body(entry, body);
        let sections = presentation::entry_sections(entry, &body, name);
        let styled =
            entry.filter(|entry| reading.is_none() && creature::supports(entry, &sections));
        let content = match styled {
            Some(entry) => Content::Styled(stat_block::plan(entry, &sections)),
            None => {
                let stat_head =
                    entry.is_some_and(|entry| reading.is_none() && creature::has_stats(entry));
                Content::Common {
                    stat_head,
                    parts: details::plan(
                        entry,
                        &sections,
                        source.is_builtin(),
                        reading.is_some(),
                        stat_head,
                    ),
                }
            }
        };
        let skills = entry
            .filter(|entry| creature::has_stats(entry) || styled.is_some())
            .and_then(|entry| {
                let (key, _) = creature::DETAILS
                    .iter()
                    .find(|(_, label)| *label == "Skills")?;
                creature::detail(entry, key)
            })
            .and_then(|text| creature::skills_markdown(&text))
            .map(SharedString::from);
        let reference = Reference {
            source_text: entry
                .filter(|_| reading.is_some())
                .and_then(|_| {
                    sections
                        .iter()
                        .find(|section| section.title == "Source text")
                })
                .map(|section| section.body.to_owned().into()),
            technical: sections
                .iter()
                .filter(|section| {
                    !section.title.starts_with("Splat data")
                        && splat::content::has_data_marker(section.body)
                })
                .map(|section| (section.title.clone().into(), section.body.to_owned().into()))
                .collect(),
            styled: styled.is_some(),
        };
        let summary = reading
            .as_ref()
            .filter(|reading| !reading.summary.trim().is_empty())
            .map(|reading| SharedString::from(reading.summary.clone()));
        let document = entry.map(NoteFile::of);
        let rolls = match (source.folder, &document) {
            (Some(folder), Some(file)) => RollSource::file(name, folder, file.clone()),
            _ => RollSource::text(name),
        };
        Self {
            document,
            rolls,
            entry: entry.cloned(),
            name: name.to_owned().into(),
            source,
            reading,
            summary,
            skills,
            content,
            reference,
        }
    }
}
