//! Read-only content in an editable note. Each preview replaces whole blocks at
//! their original source bytes. Its text never enters the draft or its history.
use crate::lookup::NoteFile;
use gpui::{App, SharedString, Window};
use splat_content_ui::note_editor::history::BodyRevision;
use std::ops::Range;
use std::rc::Rc;

/// A host supplies previews in source order, with no overlap.
pub(crate) struct Preview {
    pub range: Range<usize>,
    pub content: PreviewContent,
}

pub(crate) enum PreviewContent {
    Hidden,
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
    items: Rc<[Preview]>,
}

impl PartialEq for Previews {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && Rc::ptr_eq(&self.items, &other.items)
    }
}

impl Previews {
    pub(crate) fn new(revision: BodyRevision, items: Rc<[Preview]>) -> Self {
        Self { revision, items }
    }

    pub(super) fn items(&self) -> &[Preview] {
        &self.items
    }
}

pub(crate) type OnEmbed = Rc<dyn Fn(&NoteFile, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub(crate) struct Visual {
    pub previews: Option<Previews>,
    pub on_embed: Option<OnEmbed>,
    pub on_destination: Option<super::OnNote>,
}

impl Visual {
    /// During composition or before an edit reaches its draft, the editor can
    /// show different words from the ones the page prepared.
    pub(crate) fn at(mut self, revision: Option<BodyRevision>) -> Self {
        self.previews = self
            .previews
            .filter(|items| Some(items.revision) == revision);
        self
    }
}
