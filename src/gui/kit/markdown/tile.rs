//! Prose in a DM screen tile. A reader and an editor keep their own behaviour.
//! The tile supplies the title rule and the inset before the first line.
use super::{Destination, Markdown, Mode, NoteFile};
use crate::gui::kit::{self, NoteEditor, NoteLinks};
use crate::gui::theme::{Type, TypeFace, XS, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::ops::Range;

/// The inner reader is private so a tile cannot switch back to compact type or ruled headings.
pub(crate) struct TileProse(Markdown);

impl Markdown {
    pub(super) fn in_tile(mut self) -> Self {
        self.mode = Mode::Tile;
        self.prose_width(TileProse::MEASURE)
            .wide_tables()
            .unruled_headings()
    }
}

impl TileProse {
    const MEASURE: Pixels = crate::gui::theme::LIST_MEASURE;

    /// Show the words and headings in the space available, without the reader's
    /// links, dice, table actions, selection or keyboard focus. Limit the input
    /// before reading Markdown, even for a long section with a single paragraph.
    pub(crate) fn preview(words: &str, width: Pixels, height: Pixels) -> AnyElement {
        let rows = (f32::from(height) / f32::from(Type::Prose.line_px())).ceil() as usize;
        let columns = (f32::from(width) / f32::from(XS)).ceil() as usize;
        let prefix = words.chars().take(rows * columns).collect::<String>();
        let lines = crate::world::lines::lines(&prefix, "", &Default::default());
        let mut column = kit::v_flex().w_full().gap(XS);
        for line in lines.into_iter().take(rows) {
            let words = match line.label {
                Some(label) => format!("{label} · {}", line.text),
                None => line.text,
            };
            let ty = match line.kind {
                crate::world::lines::Kind::Heading => Type::Strong,
                _ => Type::Prose,
            };
            let body = kit::text(ty, colors().text, words).flex_none();
            column = column.child(if line.kind == crate::world::lines::Kind::Row {
                body
            } else {
                body.max_w(Self::MEASURE)
            });
        }
        column.into_any_element()
    }

    /// Apply the tile layout last, after the host supplies its links and controls.
    pub(crate) fn show(document: Markdown) -> AnyElement {
        document.in_tile().into_any_element()
    }

    pub(crate) fn new(id: ElementId, words: impl Into<SharedString>) -> Self {
        Self(Markdown::new(id, words))
    }

    pub(crate) fn note(self, name: String, file: NoteFile) -> Self {
        Self(
            self.0
                .entry(name)
                .spelling(Default::default())
                .document(file),
        )
    }

    pub(crate) fn find(self, handle: &crate::gui::kit::FindHandle) -> Self {
        Self(self.0.find(handle))
    }

    pub(crate) fn on_task_press(
        self,
        act: impl Fn(super::TaskAct, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self(self.0.on_task_press(act))
    }

    /// A window on a note or session draft.
    pub(crate) fn section(
        self,
        body: Range<usize>,
        scroll: &ScrollHandle,
        follow: impl Fn(&Destination, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        Self::show(
            self.0
                .read_note()
                .start(body.start)
                .end(body.end)
                .jump_in(scroll)
                .on_note(follow),
        )
    }

    pub(crate) fn editor(id: ElementId, snapshot: Snapshot, links: NoteLinks) -> NoteEditor {
        NoteEditor::new(id, snapshot, links)
            .marked_by_caller()
            .in_tile(Self::MEASURE)
    }

    pub(crate) fn heading(title: &str, first: bool) -> Div {
        kit::heading(kit::Heading::Section(title), first)
    }
}
