//! Read-only content that a page shows in place of whole blocks of an editable note.
use crate::design::memo::Revised;
use crate::lookup::NoteFile;
use gpui::{App, SharedString, Window};
use splat_content_ui::note_editor::history::BodyRevision;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) struct Preview {
    pub range: Range<usize>,
    pub content: PreviewContent,
}

pub(crate) enum PreviewContent {
    Hidden,
    EmptySection,
    Summary(SharedString),
    Warning(SharedString),
    Embed {
        file: NoteFile,
        label: SharedString,
        words: SharedString,
    },
}

#[derive(Clone)]
pub(crate) struct Previews {
    revision: BodyRevision,
    /// In source order and apart.
    items: Revised<Arc<[Preview]>>,
    /// The start of the open block.
    input: Option<usize>,
    /// The words before it are in the page's own header.
    pub(crate) body_start: usize,
}

impl PartialEq for Previews {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.body_start == other.body_start
            && self.items.revision() == other.items.revision()
            && (self.input == other.input || self.open_section() == other.open_section())
    }
}

impl Previews {
    pub(crate) fn new(revision: BodyRevision, items: Revised<Arc<[Preview]>>) -> Self {
        Self {
            revision,
            items,
            input: None,
            body_start: 0,
        }
    }

    pub(crate) fn after_header(mut self, start: usize) -> Self {
        self.body_start = start;
        self
    }

    pub(super) fn with_input(mut self, start: Option<usize>, len: usize) -> Self {
        self.input = start.map(|at| at.min(len.saturating_sub(1)));
        self
    }

    /// The empty section that the open block is in. Its heading shows.
    fn open_section(&self) -> Option<usize> {
        let at = self.input?;
        let next = self.items.partition_point(|item| item.range.end <= at);
        let item = self.items.get(next)?;
        (item.range.contains(&at) && matches!(item.content, PreviewContent::EmptySection))
            .then_some(item.range.start)
    }

    pub(super) fn items(&self) -> impl Iterator<Item = &Preview> {
        let open = self.open_section();
        self.items
            .iter()
            .filter(move |item| Some(item.range.start) != open)
    }
}

pub(crate) type OnEmbed = Rc<dyn Fn(&NoteFile, &mut Window, &mut App)>;
pub(crate) type EditEmbed = Rc<dyn Fn(Range<usize>, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub(crate) struct Visual {
    pub previews: Option<Previews>,
    pub on_embed: Option<OnEmbed>,
    pub edit_embed: Option<EditEmbed>,
    pub on_destination: Option<super::OnNote>,
}

impl Visual {
    /// The page can have previews for older words.
    pub(crate) fn at(mut self, revision: Option<BodyRevision>) -> Self {
        self.previews = self
            .previews
            .filter(|items| Some(items.revision) == revision);
        self
    }
}
