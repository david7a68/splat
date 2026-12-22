//! A plain note that is read only, and a note on the DM screen.
use super::{Reading, kit};
use crate::gui::pages::reader::entry::{OnNamed, OnNote, parts};
use crate::lookup::{ContentIndex, Item};
use crate::world::Passage;
use gpui::{AnyElement, IntoElement, ParentElement, RenderOnce, SharedString, Window, div};
use splat_content_ui::note_editor::history::Snapshot;
use std::sync::Arc;

pub(super) enum Host {
    Pane {
        landing: kit::markdown::Landing,
        visit: Reading,
        request: Option<Passage>,
    },
    Tile {
        on_named: OnNamed,
    },
}

#[derive(IntoElement)]
pub(super) struct NoteSections {
    pub(super) id: gpui::ElementId,
    pub(super) index: Arc<ContentIndex>,
    pub(super) at: usize,
    pub(super) scroll: gpui::ScrollHandle,
    pub(super) find: kit::FindHandle,
    pub(super) on_note: OnNote,
    pub(super) host: Host,
}

pub(crate) fn pinned_note(
    id: gpui::ElementId,
    index: Arc<ContentIndex>,
    at: usize,
    scroll: &gpui::ScrollHandle,
    find: &kit::FindHandle,
    on_note: OnNote,
    on_named: OnNamed,
) -> AnyElement {
    NoteSections {
        id,
        index,
        at,
        scroll: scroll.clone(),
        find: find.clone(),
        on_note,
        host: Host::Tile { on_named },
    }
    .into_any_element()
}

/// The words of a note as the reader draws them, until the note changes.
struct ReadNote {
    words: SharedString,
    snapshot: Snapshot,
    /// Each section's bytes in the note, and where they start in the words.
    sections: Vec<(std::ops::Range<usize>, usize)>,
    excerpt: Option<(Reading, Result<kit::markdown::Excerpt, String>)>,
    hidden: Option<(u64, kit::markdown::HiddenSections)>,
}

impl ReadNote {
    fn new(item: &Item) -> Self {
        #[cfg(test)]
        crate::library::view::entry_work(crate::library::view::EntryWork::Text);
        let (mut words, mut sections) = (String::new(), Vec::new());
        let body = &item.entry.body;
        for section in crate::library::presentation::reading_sections(body, &item.entry.name) {
            kit::markdown::push_section(&mut words, &section.title, section.body);
            let len = section.body.len();
            let start = (section.body.as_ptr() as usize).checked_sub(body.as_ptr() as usize);
            if let Some(start) = start.filter(|start| len > 0 && start + len <= body.len())
                && let Some(at) = words.len().checked_sub(len)
            {
                sections.push((start..start + len, at));
            }
        }
        let snapshot = splat_content_ui::note_draft::NoteBody::new(&words).snapshot();
        snapshot.folds.update(|folds| folds.follow(&snapshot));
        Self {
            words: words.into(),
            snapshot,
            sections,
            excerpt: None,
            hidden: None,
        }
    }

    fn excerpt(
        &mut self,
        host: &Host,
        item: &Item,
        scroll: &gpui::ScrollHandle,
    ) -> Option<Result<kit::markdown::Excerpt, String>> {
        let Host::Pane { visit, request, .. } = host else {
            return None;
        };
        if let Some(target @ Passage::Excerpt(source, term)) = request {
            let excerpt = source.range(&item.entry.body).and_then(|bytes| {
                let mut sections = self.sections.iter();
                let holds = |section: &std::ops::Range<usize>| {
                    section.start <= bytes.start && bytes.end <= section.end
                };
                let (section, at) = sections.find(|(section, _)| holds(section))?;
                let start = at + bytes.start - section.start;
                let range = start..start + bytes.len();
                let range = match term {
                    Some(term) => Passage::match_bytes(&self.words, range, term),
                    None => range,
                };
                Some(kit::markdown::Excerpt::new(item.entry.id, range, scroll))
            });
            self.excerpt = Some((*visit, excerpt.ok_or_else(|| target.missing())));
        }
        self.excerpt.take_if(|(owner, _)| owner != visit);
        self.excerpt.as_ref().map(|(_, result)| result.clone())
    }

    fn folds(&mut self) -> kit::markdown::HeadingFolds {
        let hidden = self.snapshot.folds.read(|folds| {
            let revision = folds.revision();
            self.hidden.take_if(|(seen, _)| *seen != revision);
            let all = 0..self.words.len();
            let hidden = self.hidden.get_or_insert_with(|| {
                (revision, kit::markdown::hidden_sections(folds, &all, None))
            });
            hidden.1.clone()
        });
        kit::markdown::HeadingFolds::reader(self.snapshot.clone(), hidden)
    }
}

impl RenderOnce for NoteSections {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let Some(item) = self.index.items.get(self.at) else {
            return div().into_any_element();
        };
        let kept = window.use_keyed_state(parts::child(&self.id, "words"), cx, |_, _| {
            None::<(crate::design::memo::Revision, ReadNote)>
        });
        let (words, folds, excerpt) = kept.update(cx, |kept, _| {
            let revision = item.revision();
            kept.take_if(|(seen, _)| *seen != revision);
            let (_, note) = kept.get_or_insert_with(|| (revision, ReadNote::new(item)));
            let excerpt = note.excerpt(&self.host, item, &self.scroll);
            (note.words.clone(), note.folds(), excerpt)
        });
        let (excerpt, warning) = match excerpt.transpose() {
            Ok(excerpt) => (excerpt, None),
            Err(warning) => {
                let warning = kit::Message::new(kit::Tone::Warning, warning);
                (None, Some(warning.small()))
            }
        };
        let column = kit::v_flex().children(warning);
        if words.is_empty() {
            return column.into_any_element();
        }
        let on_note = self.on_note;
        let markdown = kit::Markdown::new(self.id, words)
            .read_note()
            .entry(item.entry.name.clone())
            .spelling(Default::default())
            .heading_folds(folds)
            .document(crate::lookup::NoteFile::of(&item.entry))
            .jump_in(&self.scroll)
            .find(&self.find)
            .on_note(move |note, window, cx| on_note(note, window, cx));
        let look = kit::markdown::SectionLook::Note;
        match self.host {
            Host::Pane { landing, .. } => column
                .child(
                    markdown
                        .sections(look, false)
                        .lands(&landing)
                        .excerpt(excerpt.as_ref()),
                )
                .into_any_element(),
            Host::Tile { on_named } => kit::TileProse::show(
                markdown
                    .sections(look, true)
                    .on_named(move |words, window, cx| on_named(words, window, cx)),
            ),
        }
    }
}
