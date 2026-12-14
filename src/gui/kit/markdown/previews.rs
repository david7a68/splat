//! Read-only content in an editable note. Each preview replaces whole blocks at
//! their original source bytes. Its text never enters the draft or its history.
use crate::design::memo::Revised;
use crate::lookup::NoteFile;
use gpui::{App, SharedString, Window};
use splat_content_ui::note_editor::history::BodyRevision;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// A host supplies previews in source order, with no overlap.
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

/// The page keeps the same list until the words or their context change.
#[derive(Clone)]
pub(crate) struct Previews {
    revision: BodyRevision,
    items: Revised<Arc<[Preview]>>,
    input: Option<usize>,
    pub(crate) body_start: usize,
}

impl PartialEq for Previews {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.body_start == other.body_start
            && self.items.revision() == other.items.revision()
            // A quiet frame compares two offsets. Moving to another block
            // changes the parse only when it opens or closes a prompt.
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

    /// The host already shows a matching template header. Keep its source
    /// bytes addressable while both editor modes start at the body.
    pub(crate) fn after_header(mut self, start: usize) -> Self {
        self.body_start = start;
        self
    }

    pub(super) fn with_input(mut self, start: Option<usize>, len: usize) -> Self {
        // The last blank line after Enter can start at the very end of the note.
        self.input = start.map(|at| at.min(len.saturating_sub(1)));
        self
    }

    /// Keep the heading above the input while the DM starts a new paragraph.
    /// Any later headings in a selection are already in the input itself.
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
    /// Marked text keeps the editor's revision. An outside change during
    /// composition or an edit waiting for the draft can leave the page at
    /// another revision, with previews for different words.
    pub(crate) fn at(mut self, revision: Option<BodyRevision>) -> Self {
        self.previews = self
            .previews
            .filter(|items| Some(items.revision) == revision);
        self
    }
}
