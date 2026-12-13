//! Prose in a DM screen tile. A reader and an editor keep their own behaviour.
//! The tile supplies the title rule and the inset before the first line.
use super::{Destination, Markdown, Mode, NoteFile};
use crate::gui::kit::{self, NoteEditor, NoteLinks};
use gpui::{App, Div, ElementId, IntoElement, RenderOnce, ScrollHandle, SharedString, Window};
use splat_content_ui::note_editor::history::Snapshot;
use std::ops::Range;

/// The inner reader is private so a tile cannot switch back to compact type or ruled headings.
#[derive(IntoElement)]
pub(crate) struct TileProse(Markdown);

impl From<Markdown> for TileProse {
    fn from(mut document: Markdown) -> Self {
        document.mode = Mode::Tile;
        Self(document.wide_tables().unruled_headings())
    }
}

impl TileProse {
    pub(crate) fn new(id: ElementId, words: impl Into<SharedString>) -> Self {
        Markdown::new(id, words).into()
    }

    pub(crate) fn note(self, name: String, file: NoteFile) -> Self {
        Self(
            self.0
                .entry(name)
                .spelling(Default::default())
                .document(file),
        )
    }

    /// A read-only window on a note or session draft.
    pub(crate) fn section(
        self,
        body: Range<usize>,
        scroll: &ScrollHandle,
        follow: impl Fn(&Destination, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self(
            self.0
                .start(body.start)
                .end(body.end)
                .jump_in(scroll)
                .on_note(follow),
        )
    }

    pub(crate) fn editor(id: ElementId, snapshot: Snapshot, links: NoteLinks) -> NoteEditor {
        NoteEditor::new(id, snapshot, links)
            .marked_by_caller()
            .unruled_headings()
    }

    pub(crate) fn heading(title: &str, first: bool) -> Div {
        kit::heading(kit::Heading::Section(title), first)
    }

    pub(super) fn embedded(document: Markdown) -> Markdown {
        Self::from(document).0
    }
}

impl RenderOnce for TileProse {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}
