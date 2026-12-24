//! Links pressed in drawn Markdown, on their way to the page that takes them.
use crate::lookup::card::{Destination, PendingLink};
use crate::requests::{Ask, PRESSED_LINK};
use crate::state_context::StateContext;

pub use splat_campaign::note::NOTE_LINK;
pub const FILE_LINK: &str = "splat-file:";

pub fn send_destination(ctx: &StateContext, to: Destination) {
    ctx.set(PRESSED_LINK, Ask::Open(to));
}

pub fn send_lookup_link(ctx: &StateContext, words: String) {
    ctx.set(PRESSED_LINK, Ask::Words(words));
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
        use splat::content::links::RelativePath;
        RelativePath::of(path).or_else(|| RelativePath::canvas(path))?;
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
    ctx.set(PRESSED_LINK, Ask::NoteLink(note, from));
}
