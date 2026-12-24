//! Prose in a DM screen tile.
use super::{Destination, Markdown, Mode, NoteFile};
use crate::gui::kit::{self, NoteEditor, NoteLinks};
use crate::gui::theme::{Type, TypeFace, XS, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, prelude::*,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::ops::Range;

pub(crate) struct TileProse(Markdown);

impl Markdown {
    pub(super) fn in_tile(mut self) -> Self {
        self.mode = Mode::Tile;
        self.prose_width(TileProse::MEASURE).wide_tables()
    }
}

impl TileProse {
    const MEASURE: Pixels = crate::gui::theme::LIST_MEASURE;

    pub(crate) fn preview(words: &str, width: Pixels, height: Pixels) -> AnyElement {
        use crate::world::lines::{Kind, lines};
        let prefix = super::card::prefix(words, width, height);
        let lines = lines(prefix, "", &Default::default()).into_iter();
        let mut column = kit::v_flex().w_full().gap(XS);
        for line in lines.take((height / Type::Prose.line_px()).ceil() as usize) {
            let label = line.label.map(|label| format!("{label} · "));
            let heading = line.kind == Kind::Heading;
            let role = if heading { Type::Strong } else { Type::Prose };
            let body =
                kit::text(role, colors().text, label.unwrap_or_default() + &line.text).flex_none();
            let row = line.kind == Kind::Row;
            column = column.child(body.when(!row, |body| body.max_w(Self::MEASURE)));
        }
        column.into_any_element()
    }

    pub(crate) fn show(document: Markdown) -> AnyElement {
        document.keeps_ctrl().in_tile().into_any_element()
    }

    pub(crate) fn new(id: ElementId, words: impl Into<SharedString>) -> Self {
        Self(Markdown::new(id, words))
    }

    pub(crate) fn note(self, name: String, file: NoteFile) -> Self {
        Self(self.0.entry(name).document(file))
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

    /// The words as [`Self::section`] shows them, or as [`Self::editor`] does, with no control that
    /// takes the keyboard. The caller puts a layer over them for the pointer.
    pub(crate) fn still(self, body: Range<usize>, edits: bool) -> AnyElement {
        let words = self.0.start(body.start).end(body.end).still();
        if !edits {
            return Self::show(words.read_note());
        }
        let words = words.written().prose_width(Self::MEASURE).wide_tables();
        words.into_any_element()
    }

    pub(crate) fn editor(id: ElementId, snapshot: Snapshot, links: NoteLinks) -> NoteEditor {
        NoteEditor::new(id, snapshot, links)
            .marked_by_caller()
            .in_tile(Self::MEASURE)
    }

    pub(crate) fn heading(title: &str, first: bool) -> Div {
        kit::heading(Type::Section, title.to_owned(), first)
    }
}
