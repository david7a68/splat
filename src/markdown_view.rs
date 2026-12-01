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
const WANTED_HEADING: Slot<(uuid::Uuid, String)> = Slot::new("markdown_wanted_heading");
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

/// Ask a draw to scroll to heading `heading` of the note `note`: it replaces any request.
/// `None` ends the request.
///
/// A request ends by exactly three things: a reader of that note lands it (`wanted_heading`,
/// in a frame whose heights are complete); the DM goes to another note in the host that asked,
/// or another request replaces it; that note's words change. The host that asked ends it for
/// the last two (`HeadingAsk::shown`). Only the readers of that note decide whether it has the
/// heading: a request for one it lacks waits.
pub fn want_heading(ctx: &StateContext, request: Option<(uuid::Uuid, String)>) {
    ctx.put(WANTED_HEADING, request);
}

/// The request, if any: its note and its heading.
pub fn wanted(ctx: &StateContext) -> Option<(uuid::Uuid, String)> {
    ctx.get(WANTED_HEADING)
}

/// The heading asked for in the document `document`: none when the request is for another note
/// (or the document is no note's). The one test of whose a request is.
pub fn wanted_in(ctx: &StateContext, document: Option<uuid::Uuid>) -> Option<String> {
    let (note, heading) = ctx.get(WANTED_HEADING)?;
    (Some(note) == document).then_some(heading)
}

/// Whether the request is for `heading` of the document `document`, without landing it.
pub fn is_wanted(ctx: &StateContext, document: Option<uuid::Uuid>, heading: &str) -> bool {
    wanted_in(ctx, document).is_some_and(|wanted| wanted.eq_ignore_ascii_case(heading.trim()))
}

/// The jump to `heading` of the document `document` lands: true once, when the request was for
/// it, and the request ends. Only the code that scrolls to the heading in this frame calls it.
pub fn wanted_heading(ctx: &StateContext, document: Option<uuid::Uuid>, heading: &str) -> bool {
    if is_wanted(ctx, document, heading) {
        want_heading(ctx, None);
        return true;
    }
    false
}

/// A cheap version of a shown note's words: its load's generation and its draft's revision.
pub type NoteVersion = (u64, Option<crate::note_editor::history::BodyRevision>);

/// A host's side of its heading request (`want_heading`): the note and heading it asked for,
/// and the version and the words' hash of that note when the host first showed it.
#[derive(Debug)]
pub struct HeadingAsk<V> {
    note: uuid::Uuid,
    heading: String,
    seen: Option<(V, u64)>,
}

impl<V: PartialEq> HeadingAsk<V> {
    /// Ask for `heading` of the note `note`, in place of any request; `None` ends the request.
    pub fn ask(ctx: &StateContext, note: uuid::Uuid, heading: Option<String>) -> Option<Self> {
        want_heading(ctx, heading.clone().map(|heading| (note, heading)));
        heading.map(|heading| Self {
            note,
            heading,
            seen: None,
        })
    }

    /// The host shows `shown`: a note, a cheap version of its words (a load's generation, a
    /// draft's revision) and the words themselves, read only when the version is new; or no
    /// note. The request ends when the note is another, or when its words are not the ones it
    /// first showed. A quiet frame compares the version alone. A request a reader landed or
    /// another one replaced is no longer this host's.
    pub fn shown<'a>(
        this: &mut Option<Self>,
        ctx: &StateContext,
        shown: Option<(uuid::Uuid, V, impl FnOnce() -> std::borrow::Cow<'a, str>)>,
    ) {
        let Some(ask) = this else {
            return;
        };
        if wanted(ctx) != Some((ask.note, ask.heading.clone())) {
            *this = None;
            return;
        }
        let keep = shown.is_some_and(|(note, version, words)| {
            if note != ask.note {
                return false;
            }
            match &mut ask.seen {
                Some((seen, _)) if *seen == version => true,
                Some((seen, hash)) => {
                    let same = *hash == hash_of(&words());
                    *seen = version;
                    same
                }
                None => {
                    ask.seen = Some((version, hash_of(&words())));
                    true
                }
            }
        });
        if !keep {
            want_heading(ctx, None);
            *this = None;
        }
    }
}

/// A note's words, hashed: compared only when their version changed.
fn hash_of(words: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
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
