//! Read-only Markdown presentation. Content cannot execute UI actions, but it can say which note
//! a link names, and a roll table can ask for a roll. Whoever drew it decides what happens next.
use crate::state_context::{Slot, StateContext};

/// A link to a note, as `world::with_links` writes one.
pub use splat_campaign::note::NOTE_LINK;
/// An embedded image, as `world::with_links` writes one.
pub const FILE_LINK: &str = "splat-file:";

/// The note link the DM pressed.
const CLICKED_NOTE: Slot<String> = Slot::new("markdown_clicked_note");
/// A pressed bold reference, for Lookup.
const CLICKED_LOOKUP: Slot<String> = Slot::new("markdown_clicked_lookup");

/// Where a pressed link goes, as its host found it once (`lookup::card::Destination`), for
/// Lookup to open: the value the link's card shows.
const CLICKED_DESTINATION: Slot<crate::lookup::card::Destination> =
    Slot::new("markdown_clicked_destination");

/// Give Lookup where a pressed link goes ([`take_destination`]).
pub fn send_destination(ctx: &StateContext, to: crate::lookup::card::Destination) {
    ctx.set(CLICKED_DESTINATION, to);
}

/// Where the link the DM pressed goes, for Lookup.
pub fn take_destination(ctx: &StateContext) -> Option<crate::lookup::card::Destination> {
    ctx.take(CLICKED_DESTINATION)
}

/// The note link the DM pressed, for whoever just drew this Markdown.
pub fn take_note_link(ctx: &StateContext) -> Option<String> {
    ctx.take(CLICKED_NOTE)
}

/// A resolved bold reference pressed in the Reader, for Lookup to open.
pub fn take_lookup_link(ctx: &StateContext) -> Option<String> {
    ctx.take(CLICKED_LOOKUP)
}

/// Give a pressed bold reference to Lookup, as a press in the Reader does ([`take_lookup_link`]).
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
    /// A dice link in a stat block or a sheet. The run or the preview stream rolls it.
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

    /// Where a Markdown link's destination goes, if it can be followed.
    pub fn from_destination(destination: &str) -> Option<Self> {
        if let Some(note) = destination.strip_prefix(NOTE_LINK) {
            Some(Self::Note(note.to_owned()))
        } else if let Some(link) =
            splat::content::dice_text::RollLink::from_destination(destination)
        {
            Some(Self::Roll(link))
        } else if crate::note_editor::web_link(destination) {
            Some(Self::Url(destination.to_owned()))
        } else {
            None
        }
    }
}

/// A press while the campaign opens. Resolve against the file that held the
/// link at the time of the press, even if the editor has since moved.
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

/// Give a pressed note link to whichever page takes it next. `from` is the file it is in.
pub fn send_note_link(ctx: &StateContext, note: String, from: Option<crate::lookup::NoteFile>) {
    ctx.set(crate::requests::CLICKED_READER_DOCUMENT, from);
    ctx.set(CLICKED_NOTE, note);
}
