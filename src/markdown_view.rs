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
const WANTED_HEADING: Slot<Request> = Slot::new("markdown_wanted_heading");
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

/// A request to show a heading of a note (`want_heading`), and where its life is in this
/// frame.
#[derive(Clone, Debug, PartialEq)]
struct Request {
    note: uuid::Uuid,
    heading: String,
    frame: Frame,
}

/// A request's life within one frame: the readers of its note that were painted report
/// (`Move::Painted`), and the frame's end (`Move::FrameEnd`) decides. One function moves it
/// (`Frame::step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// No reader of the note has been painted in this frame yet.
    Unseen,
    /// A reader of the note was painted in this frame (the frame's end is scheduled), and
    /// whether one of them had heights that were not complete.
    Painted { incomplete: bool },
}

/// What happens to a request's life.
#[derive(Clone, Copy, Debug)]
enum Move {
    /// A reader of the note was painted; its heights were complete or not.
    Painted { complete: bool },
    /// The frame's paints are over.
    FrameEnd,
}

/// What a move leaves.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// The request lives on, its frame in this state; `schedule`: the frame's end is to be
    /// called once, after this frame's paints.
    Keep { frame: Frame, schedule: bool },
    /// Every reader of the note painted in this frame was complete and none landed it: it ends.
    Drop,
}

impl Frame {
    fn step(self, step: Move) -> Next {
        match (self, step) {
            (Frame::Unseen, Move::Painted { complete }) => Next::Keep {
                frame: Frame::Painted {
                    incomplete: !complete,
                },
                schedule: true,
            },
            (Frame::Painted { incomplete }, Move::Painted { complete }) => Next::Keep {
                frame: Frame::Painted {
                    incomplete: incomplete || !complete,
                },
                schedule: false,
            },
            (Frame::Painted { incomplete: false }, Move::FrameEnd) => Next::Drop,
            (Frame::Painted { incomplete: true } | Frame::Unseen, Move::FrameEnd) => Next::Keep {
                frame: Frame::Unseen,
                schedule: false,
            },
        }
    }
}

/// Ask a draw to scroll to heading `heading` of the note `note`: it replaces any request.
/// `None` ends the request.
///
/// A request lives until the first frame in which every reader of its note that was painted had
/// complete heights. In that frame a reader (or a section's heading mark) of the note that draws
/// the heading lands it (`wanted_heading`); if none does, it ends with the frame. A frame in
/// which a reader of the note was not complete, or no reader of it was painted, keeps it. The
/// host that asked also ends it when its reader no longer shows the note: another note, another
/// view in the reader's place, another page or a closed panel (`HeadingAsk::shown`, which the
/// GUI calls once a frame with what each host shows).
pub fn want_heading(ctx: &StateContext, request: Option<(uuid::Uuid, String)>) {
    ctx.put(
        WANTED_HEADING,
        request.map(|(note, heading)| Request {
            note,
            heading,
            frame: Frame::Unseen,
        }),
    );
}

/// The request, if any: its note and its heading.
pub fn wanted(ctx: &StateContext) -> Option<(uuid::Uuid, String)> {
    ctx.get(WANTED_HEADING)
        .map(|request| (request.note, request.heading))
}

/// The heading asked for in the document `document`: none when the request is for another note
/// (or the document is no note's). The one test of whose a request is.
pub fn wanted_in(ctx: &StateContext, document: Option<uuid::Uuid>) -> Option<String> {
    let request = ctx.get(WANTED_HEADING)?;
    (Some(request.note) == document).then_some(request.heading)
}

/// Whether the request is for `heading` (its words as drawn) of the document `document`, without
/// landing it: the request's name and the heading's words have one key, by the one rule that
/// names a section (`headings::HeadingKey`).
pub fn is_wanted(ctx: &StateContext, document: Option<uuid::Uuid>, heading: &str) -> bool {
    use crate::note_draft::headings::HeadingKey;
    wanted_in(ctx, document)
        .is_some_and(|wanted| HeadingKey::of(&wanted) == HeadingKey::of(heading))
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

/// A reader of the document `document` was painted in this frame, with complete heights or not
/// (`Frame`). The first report of a frame schedules the frame's end through `schedule`, which
/// runs it once after this frame's paints (a call deferred until the window's draw is over).
pub fn painted(
    ctx: &StateContext,
    document: Option<uuid::Uuid>,
    complete: bool,
    schedule: impl FnOnce(Box<dyn FnOnce()>),
) {
    let Some(request) = ctx.get(WANTED_HEADING) else {
        return;
    };
    if Some(request.note) != document {
        return;
    }
    if let Next::Keep { schedule: true, .. } =
        move_request(ctx, request, Move::Painted { complete })
    {
        let ctx = ctx.clone();
        schedule(Box::new(move || {
            if let Some(request) = ctx.get(WANTED_HEADING) {
                move_request(&ctx, request, Move::FrameEnd);
            }
        }));
    }
}

/// The one place a request's life moves.
fn move_request(ctx: &StateContext, mut request: Request, step: Move) -> Next {
    let next = request.frame.step(step);
    match &next {
        Next::Keep { frame, .. } => {
            request.frame = *frame;
            ctx.put(WANTED_HEADING, Some(request));
        }
        Next::Drop => ctx.put(WANTED_HEADING, None::<Request>),
    }
    next
}

/// A host's side of its heading request (`want_heading`): the note and the heading it asked for.
#[derive(Debug)]
pub struct HeadingAsk {
    note: uuid::Uuid,
    heading: String,
}

impl HeadingAsk {
    /// Ask for `heading` of the note `note`, in place of any request; `None` ends the request.
    pub fn ask(ctx: &StateContext, note: uuid::Uuid, heading: Option<String>) -> Option<Self> {
        want_heading(ctx, heading.clone().map(|heading| (note, heading)));
        heading.map(|heading| Self { note, heading })
    }

    /// The host's reader shows the note `shown` (none: the host shows something else, or
    /// nothing): the request ends when it is another note. A request a reader landed, one that
    /// ended with its note's complete frame, and one another request replaced are no longer this
    /// host's.
    pub fn shown(this: &mut Option<Self>, ctx: &StateContext, shown: Option<uuid::Uuid>) {
        let Some(ask) = this else {
            return;
        };
        if wanted(ctx) != Some((ask.note, ask.heading.clone())) {
            *this = None;
        } else if shown != Some(ask.note) {
            want_heading(ctx, None);
            *this = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A link to a name the campaign does not know: the name (`lookup::MISSING_LINK`).
    Missing(String),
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
