//! Prose in a DM screen tile.
use super::{Destination, Markdown, Mode, NoteFile};
use crate::design::tokens::PROSE_LARGE;
use crate::gui::kit::{self, NoteEditor, NoteLinks};
use crate::gui::theme::{Type, TypeFace, XS, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, prelude::*,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::ops::Range;

/// The size of a document's words. A tile that is wider than its lines has room for larger ones.
/// Tables and stat blocks keep their own type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ProseSize {
    #[default]
    Usual,
    Large,
}

impl ProseSize {
    pub(crate) fn in_tile(width: Pixels) -> Self {
        match width > TileProse::MEASURE {
            true => Self::Large,
            false => Self::Usual,
        }
    }

    fn of(self, usual: Pixels) -> Pixels {
        match self {
            Self::Usual => usual,
            Self::Large => (usual * PROSE_LARGE).round(),
        }
    }

    pub(in crate::gui::kit) fn text(self, ty: Type) -> Pixels {
        self.of(ty.size_px())
    }

    pub(in crate::gui::kit) fn line(self, ty: Type) -> Pixels {
        self.of(ty.line_px())
    }

    /// The longest line has as many letters in each size.
    pub(in crate::gui::kit) fn measure(self) -> Pixels {
        self.of(TileProse::MEASURE)
    }

    pub(super) fn section(self) -> Type {
        match self {
            Self::Usual => Type::Section,
            Self::Large => Type::Title,
        }
    }
}

pub(crate) struct TileProse(Markdown);

impl Markdown {
    pub(in crate::gui::kit) fn tile_editor(mut self) -> Self {
        self.mode = Mode::TileEditor;
        self
    }

    pub(super) fn in_tile(mut self, size: ProseSize) -> Self {
        self.mode = Mode::Tile;
        self.sized(size).wide_tables()
    }

    pub(in crate::gui::kit) fn sized(mut self, size: ProseSize) -> Self {
        self.size = size;
        self.prose_width(size.measure())
    }
}

impl TileProse {
    const MEASURE: Pixels = crate::gui::theme::LIST_MEASURE;

    pub(crate) fn preview(words: &str, width: Pixels, height: Pixels) -> AnyElement {
        use crate::world::lines::{Kind, lines};
        let size = ProseSize::in_tile(width);
        let prefix = super::card::prefix(words, width, height);
        let lines = lines(prefix, "", &Default::default()).into_iter();
        let mut column = kit::v_flex().w_full().gap(XS);
        let lines = lines.filter(|line| !line.words().is_empty());
        for line in lines.take((height / Type::Prose.line_px()).ceil() as usize) {
            let label = line.label.map(|label| format!("{label} · "));
            let heading = line.kind == Kind::Heading;
            let role = if heading { Type::Strong } else { Type::Prose };
            let body = kit::text(role, colors().text, label.unwrap_or_default() + &line.text)
                .text_size(size.text(role))
                .line_height(size.line(role))
                .flex_none();
            let row = line.kind == Kind::Row;
            column = column.child(body.when(!row, |body| body.max_w(size.measure())));
        }
        column.into_any_element()
    }

    pub(crate) fn show(document: Markdown, size: ProseSize) -> AnyElement {
        document.keeps_ctrl().in_tile(size).into_any_element()
    }

    pub(crate) fn new(id: ElementId, words: impl Into<SharedString>, size: ProseSize) -> Self {
        Self(Markdown::new(id, words).sized(size))
    }

    pub(crate) fn note(self, name: String, file: NoteFile) -> Self {
        Self(self.0.entry(name).document(file))
    }

    pub(crate) fn find(self, handle: &crate::gui::kit::FindHandle) -> Self {
        Self(self.0.find(handle))
    }

    pub(crate) fn on_task_press(
        mut self,
        hint: Option<&'static str>,
        act: impl Fn(super::TaskAct, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.0.task_hint = hint;
        Self(self.0.on_task_press(act))
    }

    pub(crate) fn section(
        self,
        body: Range<usize>,
        scroll: &ScrollHandle,
        follow: impl Fn(&Destination, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let size = self.0.size;
        let words = self.0.read_note().start(body.start).end(body.end);
        Self::show(words.jump_in(scroll).on_note(follow), size)
    }

    /// One muted line in place of a part that stands on the page already.
    pub(crate) fn leave_out(self, part: Range<usize>, why: &'static str) -> Self {
        let why = kit::text(Type::Body, colors().muted, why);
        Self(self.0.hole(part, why, false))
    }

    /// The words as [`Self::section`] shows them, or as [`Self::editor`] does, with no control that
    /// takes the keyboard. The caller puts a layer over them for the pointer.
    pub(crate) fn still(self, body: Range<usize>, edits: bool) -> AnyElement {
        let size = self.0.size;
        let words = self.0.start(body.start).end(body.end).still();
        if !edits {
            return Self::show(words.read_note(), size);
        }
        words
            .written()
            .tile_editor()
            .wide_tables()
            .into_any_element()
    }

    pub(crate) fn editor(
        id: ElementId,
        snapshot: Snapshot,
        links: NoteLinks,
        size: ProseSize,
    ) -> NoteEditor {
        NoteEditor::new(id, snapshot, links)
            .marked_by_caller()
            .in_tile(size)
    }

    pub(crate) fn heading(title: &str, first: bool, size: ProseSize) -> Div {
        kit::heading(size.section(), title.to_owned(), first)
    }
}
