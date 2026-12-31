//! Read-only content that a page shows in place of whole blocks of an editable note.
use crate::design::memo::Revised;
use crate::gui::kit::Button;
use crate::lookup::{NoteFile, card::Destination};
use gpui::{AnyElement, App, FocusHandle, Pixels, SharedString, Window};
use splat_content_ui::note_editor::history::BodyRevision;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) struct Preview {
    pub range: Range<usize>,
    pub content: PreviewContent,
}

pub(crate) enum PreviewContent {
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
    items: Revised<Arc<[Preview]>>,
}

impl PartialEq for Previews {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && self.items.revision() == other.items.revision()
    }
}

impl Previews {
    pub(crate) fn new(revision: BodyRevision, items: Revised<Arc<[Preview]>>) -> Self {
        Self { revision, items }
    }

    pub(super) fn items(&self) -> &[Preview] {
        &self.items
    }
}

pub(crate) type OnEmbed = Rc<dyn Fn(&NoteFile, &mut Window, &mut App)>;
pub(crate) type EditEmbed = Rc<dyn Fn(Range<usize>, &mut Window, &mut App)>;
/// A task as the note shows it.
pub(crate) struct DrawnTask<'a> {
    /// The start of its line in the note.
    pub start: usize,
    pub(super) done: bool,
    /// The DM's words, with no mark that Splat drew.
    pub words: &'a str,
    /// The place of each link in `words`, and where a press on it goes.
    pub links: Vec<(Range<usize>, Destination)>,
    /// The keyboard stop for a control at its end.
    pub(super) focus: FocusHandle,
}

impl DrawnTask<'_> {
    /// Reserve the same width for a task to come as for its button or menu when done.
    pub(crate) fn action(
        &self,
        button: Button,
        window: &Window,
        control: impl FnOnce(Button) -> AnyElement,
    ) -> AtEnd {
        let button = button.in_line().track(&self.focus);
        if self.done {
            AtEnd::Control(control(button))
        } else {
            AtEnd::Room(button.width(window))
        }
    }
}

/// What the page puts at the end of a task's first line.
pub(crate) enum AtEnd {
    Control(AnyElement),
    /// Free space of this width. It belongs to the line: a press there moves the caret.
    Room(Pixels),
}

pub(crate) type TaskEnd = Rc<dyn Fn(&DrawnTask, &mut Window, &mut App) -> Option<AtEnd>>;

#[derive(Clone, Default)]
pub(crate) struct Visual {
    pub previews: Option<Previews>,
    pub task_end: Option<TaskEnd>,
    pub on_embed: Option<OnEmbed>,
    pub edit_embed: Option<EditEmbed>,
    pub on_destination: Option<super::OnNote>,
}

impl Visual {
    /// The page can have previews for older words.
    pub(crate) fn at(mut self, revision: Option<BodyRevision>) -> Self {
        let fresh = |items: &Previews| Some(items.revision) == revision;
        self.previews = self.previews.filter(fresh);
        self
    }
}
