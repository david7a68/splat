//! What an entry reader shows of an entry's words, worked out once for each version of them.
//! [`EntryText::new`] reads the entry once: the body as the reader reads it (a stat block's
use super::{Source, details, stat_block};
use crate::library::{creature, presentation};
use crate::lookup::NoteFile;
use crate::rolls::RollSource;
use gpui::SharedString;
use splat::content::{Entry, Reading};

pub struct EntryText {
    pub(super) entry: Option<Entry>,
    pub(super) name: SharedString,
    pub(super) source: Source,
    pub(super) document: Option<NoteFile>,
    pub(super) rolls: RollSource,
    pub(super) reading: Option<Reading>,
    pub(super) summary: Option<SharedString>,
    pub(super) skills: Option<SharedString>,
    pub(super) content: Content,
    pub(super) reference: Reference,
}

pub(super) enum Content {
    Styled(Vec<(Option<SharedString>, stat_block::Prose)>),
    Common {
        stat_head: bool,
        parts: Vec<details::Part>,
    },
}

pub(super) struct Reference {
    pub source_text: Option<SharedString>,
    pub technical: Vec<(SharedString, SharedString)>,
    pub styled: bool,
}

impl EntryText {
    pub fn new(name: &str, entry: Option<&Entry>, body: &str, source: Source) -> Self {
        let reading = entry.and_then(|entry| entry.reading().ok().flatten());
        Self::read(name, entry, reading, body, source)
    }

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
