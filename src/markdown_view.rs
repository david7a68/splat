//! Read-only Markdown presentation. Content cannot execute UI actions, but it can say which note
//! a link names, and a roll table can ask for a roll. Whoever drew it decides what happens next.
use crate::state_context::{Slot, StateContext};

/// A link to a note, as `world::with_links` writes one.
pub use splat_campaign::note::NOTE_LINK;
/// An embedded image, as `world::with_links` writes one.
pub const FILE_LINK: &str = "splat-file:";

/// The note link the DM pressed.
const CLICKED_NOTE: Slot<String> = Slot::new("markdown_clicked_note");
/// The heading the next draw scrolls to.
const WANTED_HEADING: Slot<String> = Slot::new("markdown_wanted_heading");
/// A pressed bold reference, for Lookup.
const CLICKED_LOOKUP: Slot<String> = Slot::new("markdown_clicked_lookup");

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

/// Ask a draw to scroll to this heading: it replaces any request. `None` ends the request.
///
/// A request lives until exactly one of: a reader lands it (`wanted_heading`, in a frame whose
/// heights are complete); the DM goes to another note, or another request replaces it; the
/// shown note's words change; the shown note has no heading with that name. The host that
/// asked ends it for the last three (`HeadingAsk::shown`); no host ends it because a frame
/// passed.
pub fn want_heading(ctx: &StateContext, heading: Option<String>) {
    ctx.put(WANTED_HEADING, heading);
}

/// The heading a draw was asked to show, if any: a reader finds it among its own headings
/// before it lands it (`wanted_heading`).
pub fn wanted(ctx: &StateContext) -> Option<String> {
    ctx.get(WANTED_HEADING)
}

/// Whether the request is for `heading`, without landing it.
pub fn is_wanted(ctx: &StateContext, heading: &str) -> bool {
    ctx.get(WANTED_HEADING)
        .is_some_and(|wanted| wanted.eq_ignore_ascii_case(heading.trim()))
}

/// The jump to `heading` lands: true once, when the request was for it, and the request ends.
/// Only the code that scrolls to the heading in this frame calls it.
pub fn wanted_heading(ctx: &StateContext, heading: &str) -> bool {
    if is_wanted(ctx, heading) {
        want_heading(ctx, None);
        return true;
    }
    false
}

/// A host's side of its heading request (`want_heading`): the note it asked for, the heading,
/// and the words that note had when the request was checked against them.
#[derive(Debug)]
pub struct HeadingAsk<K> {
    note: K,
    heading: String,
    words: Option<String>,
}

impl<K: PartialEq> HeadingAsk<K> {
    /// Ask for `heading` of note `note`, in place of any request; `None` ends the request.
    pub fn ask(ctx: &StateContext, note: K, heading: Option<String>) -> Option<Self> {
        want_heading(ctx, heading.clone());
        heading.map(|heading| Self {
            note,
            heading,
            words: None,
        })
    }

    /// The host shows `shown`: a note and its words, or no note. The request ends when the
    /// note is another, when its words are not the ones it was checked against, or (checked
    /// once, at the first show) when they have no heading with its name. A request a reader
    /// landed or another one replaced is no longer this host's.
    pub fn shown(this: &mut Option<Self>, ctx: &StateContext, shown: Option<(&K, &str)>) {
        let Some(ask) = this else {
            return;
        };
        if wanted(ctx).as_deref() != Some(ask.heading.as_str()) {
            *this = None;
            return;
        }
        let keep = shown.is_some_and(|(note, words)| {
            ask.note == *note
                && match &ask.words {
                    Some(checked) => checked == words,
                    None => {
                        let found = crate::note_draft::headings::headings(words)
                            .section(words, &ask.heading)
                            .is_some();
                        ask.words = found.then(|| words.to_owned());
                        found
                    }
                }
        });
        if !keep {
            want_heading(ctx, None);
            *this = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Missing,
    Note(String),
    Lookup(String),
    Url(String),
    /// A dice link in a stat block or a sheet. The run or the preview stream rolls it.
    Roll(splat::content::dice_text::RollLink),
}

impl LinkTarget {
    /// Where a Markdown link's destination goes, if it can be followed.
    pub fn from_destination(destination: &str) -> Option<Self> {
        if let Some(note) = destination.strip_prefix(NOTE_LINK) {
            Some(Self::Note(note.to_owned()))
        } else if let Some(link) =
            splat::content::dice_text::RollLink::from_destination(destination)
        {
            Some(Self::Roll(link))
        } else if destination.starts_with("https://") || destination.starts_with("http://") {
            Some(Self::Url(destination.to_owned()))
        } else {
            None
        }
    }
}

/// Give a pressed note link to whichever page takes it next. `from` is the note it is in.
pub fn send_note_link(ctx: &StateContext, note: String, from: Option<uuid::Uuid>) {
    ctx.set(crate::requests::CLICKED_READER_DOCUMENT, from);
    ctx.set(CLICKED_NOTE, note);
}
