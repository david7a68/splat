//! Links pressed in drawn Markdown, on their way to the page that takes them.
use crate::state_context::{Slot, StateContext};

pub use splat_campaign::note::NOTE_LINK;
pub const FILE_LINK: &str = "splat-file:";

const CLICKED_NOTE: Slot<String> = Slot::new("markdown_clicked_note");
const CLICKED_LOOKUP: Slot<String> = Slot::new("markdown_clicked_lookup");

const CLICKED_DESTINATION: Slot<crate::lookup::card::Destination> =
    Slot::new("markdown_clicked_destination");

pub fn send_destination(ctx: &StateContext, to: crate::lookup::card::Destination) {
    ctx.set(CLICKED_DESTINATION, to);
}

pub fn take_destination(ctx: &StateContext) -> Option<crate::lookup::card::Destination> {
    ctx.take(CLICKED_DESTINATION)
}

pub fn take_note_link(ctx: &StateContext) -> Option<String> {
    ctx.take(CLICKED_NOTE)
}

pub fn take_lookup_link(ctx: &StateContext) -> Option<String> {
    ctx.take(CLICKED_LOOKUP)
}

pub fn send_lookup_link(ctx: &StateContext, words: String) {
    ctx.set(CLICKED_LOOKUP, words);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A link to a name the campaign does not know: the name (`lookup::MISSING_LINK`).
    Missing(String),
    Note(String),
    /// Keep the path as written until the first campaign index is ready.
    Relative(String),
    Lookup(String),
    Url(String),
    Roll(splat::content::dice_text::RollLink),
}

impl LinkTarget {
    pub fn editable(&self) -> bool {
        matches!(self, Self::Note(_) | Self::Relative(_) | Self::Url(_))
    }

    pub fn relative(path: &str) -> Option<Self> {
        splat::content::links::RelativePath::of(path)?;
        Some(Self::Relative(path.to_owned()))
    }

    pub fn from_destination(destination: &str) -> Option<Self> {
        let note = destination.strip_prefix(NOTE_LINK);
        let note = note.map(|note| Self::Note(note.to_owned()));
        let roll = || splat::content::dice_text::RollLink::from_destination(destination);
        let web = || crate::note_editor::web_link(destination);
        note.or_else(|| roll().map(Self::Roll))
            .or_else(|| web().then(|| Self::Url(destination.to_owned())))
    }
}

pub fn send_relative_link(ctx: &StateContext, path: String, from: Option<crate::lookup::NoteFile>) {
    use crate::lookup::card::{Destination, PendingLink};
    send_destination(
        ctx,
        Destination::Pending(PendingLink {
            target: path,
            relative: true,
            from,
        }),
    );
}

pub fn send_note_link(ctx: &StateContext, note: String, from: Option<crate::lookup::NoteFile>) {
    ctx.set(crate::requests::CLICKED_READER_DOCUMENT, from);
    ctx.set(CLICKED_NOTE, note);
}
