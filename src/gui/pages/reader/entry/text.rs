//! What a reader shows of an entry's words, worked out once for each version of them.
use super::{Source, details, details::Part};
use crate::library::{creature, presentation};
use crate::lookup::NoteFile;
use crate::rolls::RollSource;
use gpui::SharedString;
use splat::content::{Entry, Reading};
use splat_content_ui::note_editor::comments::without_comments;

pub struct EntryText {
    pub(super) entry: Option<Entry>,
    pub(super) name: SharedString,
    pub(super) source: Source,
    pub(super) document: Option<NoteFile>,
    pub(super) rolls: RollSource,
    pub(super) reading: Option<Reading>,
    pub(super) summary: Option<SharedString>,
    pub(super) skills: Option<SharedString>,
    pub(super) stat_head: bool,
    pub(super) parts: Vec<Part>,
    /// What the DM wrote below the copy of a sheet. None for a note with other words.
    pub(super) own: Option<Vec<Part>>,
    pub(super) source_text: Option<SharedString>,
    pub(super) technical: Vec<(SharedString, SharedString)>,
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
        let stats = entry.filter(|entry| reading.is_none() && creature::has_stats(entry));
        let own = entry.filter(|entry| entry.copy).map(|entry| {
            let notes = without_comments(splat::content::generated::parts(body).notes);
            let sections = presentation::entry_sections(Some(entry), &notes, name);
            details::creature_parts(entry, &sections)
        });
        let whole = presentation::reading_body(entry, body);
        // A comment can go over paragraphs and headings, and the rules of a creature are split there.
        let body = match stats {
            Some(_) => without_comments(&whole),
            None => (&*whole).into(),
        };
        let sections = presentation::entry_sections(entry, &body, name);
        let parts = match stats {
            Some(entry) => details::creature_parts(entry, &sections),
            None => details::plan(entry, &sections, source.is_builtin(), reading.is_some()),
        };
        let printed = stats.is_some_and(|entry| creature::supports(entry, &sections));
        let technical = sections
            .iter()
            .filter(|section| {
                !printed
                    && !section.title.starts_with("Splat data")
                    && splat::content::has_data_marker(section.body)
            })
            .map(|section| (section.title.clone().into(), section.body.to_owned().into()))
            .collect();
        let source_text = sections
            .iter()
            .find(|section| reading.is_some() && section.title == "Source text")
            .map(|section| section.body.to_owned().into());
        let summary = reading.as_ref().map(|reading| reading.summary.clone());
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
            summary: summary
                .filter(|summary| !summary.trim().is_empty())
                .map(SharedString::from),
            reading,
            skills: stats
                .and_then(|entry| creature::detail(entry, "skills_text"))
                .and_then(|text| creature::skills_markdown(&text))
                .map(SharedString::from),
            stat_head: stats.is_some(),
            parts,
            own,
            source_text,
            technical,
        }
    }
}
