//! A pane owns its jump to a heading or a block id. An excerpt uses the same
//! landing rules in the single Markdown document that supplied its bytes.
//!
//! A pane (World's reader, Lookup's, the Library's) keeps one [`PaneJump`]. Its navigation asks
//! for a heading of the reader it shows ([`PaneJump::ask`]), and once a frame it says what it
//! shows ([`PaneJump::shown`]). The pane gives its readers its [`Landing`]
//! (`Markdown::lands`, `EntryView::lands`): only they can land the jump. Another pane that shows
//! the same note has its own `PaneJump`, so it never takes this one's. A `Landing` cannot ask for
//! anything: the only way to make a jump is the pane's `ask`.
//!
//! A jump has one state ([`State`]) and one move function ([`State::step`]):
//!
//! - **Asked**: no reader of the pane has drawn the heading with complete heights yet. A frame in
//!   which every reader of the note that was painted had complete heights, and none drew the
//!   heading, ends it (`Ended(NotFound)`): the note does not have it.
//! - **Waiting**: it landed while a size above the heading was not known yet (an image still
//!   loading). Each frame that draws the heading lands it again, so when the image gets its size
//!   the heading is back at the column's top. A complete frame of the note that draws no such
//!   heading ends it (`Ended(NotFound)`): the heading is gone (a sync renamed it), so no later
//!   heading of that name can take the column.
//! - **Landed**: it landed with every size above the heading known. Over.
//! - **Ended**: over without staying landed: the DM scrolled the column after it landed (the DM's
//!   own scroll always wins over a late landing), or the note does not have the heading.
//!
//! The owner (the pane) also ends it when it navigates: another note, another view in the
//! reader's place, another page or a closed panel (`shown` with something else), or a new `ask`.
use gpui::{App, Pixels, ScrollHandle, Window, point, px};
use splat_content_ui::note_draft::headings::LinkHeading;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// Where a jump is in its life (see the module).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    Asked,
    /// `left`: the column's offset where the jump left it; another offset later, as far as the
    /// column can go, is the DM's scroll.
    Waiting {
        left: Pixels,
    },
    Landed,
    Ended(Ended),
}

/// Why a jump ended without staying landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The DM scrolled the column after the jump landed.
    Scrolled,
    /// A frame in which every reader of the note was complete drew no such heading.
    NotFound,
}

/// What a frame showed of the note, at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameEnd {
    /// No reader of the note was painted.
    NotPainted,
    /// A reader of the note was painted with heights that were not complete.
    Incomplete,
    /// Every reader of the note that was painted had complete heights; whether one drew the
    /// heading.
    Complete { found: bool },
}

/// What happens to a jump.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Move {
    /// A reader of the note was painted: the column's offset now, and how far it can scroll
    /// (its layout keeps the offset in `-max..=0`).
    Painted { offset: Pixels, max: Pixels },
    /// A reader drew the heading: whether every size above it is known, the column's offset
    /// now, and the offset that puts the heading at the column's top.
    Found {
        settled_above: bool,
        offset: Pixels,
        to: Pixels,
    },
    /// The frame's paints are over: what it showed of the note.
    FrameEnd(FrameEnd),
}

/// What a move asks of the reader that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Nothing,
    /// Scroll the column so the heading is at its top.
    Scroll,
}

impl State {
    /// The one function that moves a jump.
    pub(crate) fn step(self, step: Move) -> (State, Act) {
        use State::{Asked, Ended as Over, Landed, Waiting};
        match (self, step) {
            (Landed | Over(_), _) => (self, Act::Nothing),
            (Asked, Move::Painted { .. }) => (Asked, Act::Nothing),
            (Waiting { left }, Move::Painted { offset, max }) => {
                // The layout keeps the column in its reach: an offset it cut back there is the
                // jump's own, not the DM's scroll.
                if (offset - left.clamp(-max, px(0.))).abs() > px(0.5) {
                    (Over(Ended::Scrolled), Act::Nothing)
                } else {
                    (self, Act::Nothing)
                }
            }
            (
                Asked | Waiting { .. },
                Move::Found {
                    settled_above,
                    offset,
                    to,
                },
            ) => {
                let act = if (offset - to).abs() <= px(0.5) {
                    Act::Nothing
                } else {
                    Act::Scroll
                };
                let state = if settled_above {
                    Landed
                } else {
                    let left = if act == Act::Scroll { to } else { offset };
                    Waiting { left }
                };
                (state, act)
            }
            (Asked | Waiting { .. }, Move::FrameEnd(FrameEnd::Complete { found: false })) => {
                (Over(Ended::NotFound), Act::Nothing)
            }
            (Asked | Waiting { .. }, Move::FrameEnd(_)) => (self, Act::Nothing),
        }
    }

    fn over(self) -> bool {
        matches!(self, State::Landed | State::Ended(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Heading(LinkHeading),
    Excerpt(Range<usize>),
}

/// The jump: the note and place it is for, the column it scrolls, and its state.
struct Jump {
    document: uuid::Uuid,
    want: Target,
    column: ScrollHandle,
    state: State,
}

/// What the readers of a pane reported in the frame being drawn.
#[derive(Default)]
struct Frame {
    /// Its end is scheduled.
    scheduled: bool,
    /// A reader of the note was painted; one of them was not complete; one drew the heading.
    painted: bool,
    incomplete: bool,
    found: bool,
    /// A reader painted so far had a size it did not know yet: what it holds can still grow.
    unsettled: bool,
}

impl Frame {
    /// What the frame showed of the note, now that its paints are over.
    fn end(&self) -> FrameEnd {
        match (self.painted, self.incomplete) {
            (false, _) => FrameEnd::NotPainted,
            (true, true) => FrameEnd::Incomplete,
            (true, false) => FrameEnd::Complete { found: self.found },
        }
    }
}

#[derive(Default)]
struct Pending {
    jump: Option<Jump>,
    frame: Frame,
}

/// A pane's side of its jump, which it gives to the readers it draws: they report how they were
/// painted and land the jump when they draw its heading. It cannot ask for a jump.
#[derive(Clone, Default)]
pub struct Landing(Rc<RefCell<Pending>>);

/// A jump into one read-only document. Keep it with the snapshot and
/// visit that chose the excerpt. Dropping either ends the request.
#[derive(Clone)]
pub(crate) struct Excerpt {
    landing: Landing,
}

impl Excerpt {
    pub(crate) fn new(document: uuid::Uuid, bytes: Range<usize>, column: &ScrollHandle) -> Self {
        let landing = Landing::default();
        landing.0.borrow_mut().jump = Some(Jump {
            document,
            want: Target::Excerpt(bytes),
            column: column.clone(),
            state: State::Asked,
        });
        Self { landing }
    }

    pub(super) fn show(&self, reader: super::Markdown) -> super::Markdown {
        let pending = self.landing.0.borrow();
        let Some(jump) = pending.jump.as_ref() else {
            return reader;
        };
        let Target::Excerpt(bytes) = &jump.want else {
            return reader;
        };
        if reader.note() != Some(jump.document) || matches!(jump.state, State::Ended(_)) {
            return reader;
        }
        reader.lands(&self.landing).selection(Some(bytes.clone()))
    }
}

impl Landing {
    /// The place wanted in document `document`, when the jump is for it and not over.
    pub(super) fn wanted(&self, document: Option<uuid::Uuid>) -> Option<Target> {
        let pending = self.0.borrow();
        let jump = pending.jump.as_ref()?;
        (Some(jump.document) == document && !jump.state.over()).then(|| jump.want.clone())
    }

    /// Whether the jump is for heading `heading` (its words as drawn) of `document`.
    pub(crate) fn wants(&self, document: Option<uuid::Uuid>, heading: &str) -> bool {
        self.wanted(document) == Some(Target::Heading(LinkHeading::heading(heading)))
    }

    /// No reader painted so far in this frame had a size it did not know.
    pub(crate) fn settled_so_far(&self) -> bool {
        let frame = &self.0.borrow().frame;
        !frame.unsettled && !frame.incomplete
    }

    /// A reader of `document` in this pane was painted, with complete heights or not, and with
    /// every size it holds known (`settled`) or not. It ends a jump the DM scrolled away from.
    pub(crate) fn painted(
        &self,
        document: Option<uuid::Uuid>,
        complete: bool,
        settled: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut pending = self.0.borrow_mut();
        pending.frame.unsettled |= !settled;
        let Some(jump) = pending.jump.as_ref() else {
            return;
        };
        if Some(jump.document) != document || jump.state.over() {
            return;
        }
        let offset = jump.column.offset().y;
        let max = jump.column.max_offset().y;
        pending.frame.painted = true;
        pending.frame.incomplete |= !complete;
        Self::step(&mut pending, Move::Painted { offset, max });
        drop(pending);
        self.schedule(window, cx);
    }

    /// A reader drew the wanted place at window y `top`, with every size above it known or not
    /// (`settled_above`): the jump lands (the column scrolls it to its top) unless it is there.
    pub(super) fn found(
        &self,
        document: Option<uuid::Uuid>,
        want: &Target,
        top: Pixels,
        settled_above: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut pending = self.0.borrow_mut();
        let Some(jump) = pending.jump.as_ref() else {
            return;
        };
        if Some(jump.document) != document || &jump.want != want || jump.state.over() {
            return;
        }
        pending.frame.found = true;
        let Some(jump) = pending.jump.as_ref() else {
            return;
        };
        let column = jump.column.clone();
        let offset = column.offset();
        // As near the heading as the column can scroll: a heading near the note's end stays
        // below the top.
        let to = (offset.y - (top - column.bounds().top())).clamp(-column.max_offset().y, px(0.));
        if Self::step(
            &mut pending,
            Move::Found {
                settled_above,
                offset: offset.y,
                to,
            },
        ) == Act::Scroll
        {
            column.set_offset(point(offset.x, to));
            crate::gui::kit::refresh_next_frame(window);
        }
        if settled_above && matches!(want, Target::Excerpt(_)) {
            // An excerpt has a new Landing for each request. An older
            // timer cannot clear the mark from a later visit.
            let marked = Rc::downgrade(&self.0);
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    if let Some(marked) = marked.upgrade() {
                        marked.borrow_mut().jump = None;
                        let _ = cx.update(|window, _| window.refresh());
                    }
                })
                .detach();
        }
        drop(pending);
        self.schedule(window, cx);
    }

    fn step(pending: &mut Pending, step: Move) -> Act {
        let Some(jump) = pending.jump.as_mut() else {
            return Act::Nothing;
        };
        let (state, act) = jump.state.step(step);
        jump.state = state;
        act
    }

    /// The frame's end runs once, deferred until the window's draw is over: after the prepaint
    /// of every reader of this frame.
    fn schedule(&self, window: &mut Window, cx: &mut App) {
        if std::mem::replace(&mut self.0.borrow_mut().frame.scheduled, true) {
            return;
        }
        let landing = self.clone();
        window.defer(cx, move |window, _| {
            let mut pending = landing.0.borrow_mut();
            let frame = std::mem::take(&mut pending.frame);
            Self::step(&mut pending, Move::FrameEnd(frame.end()));
            if pending
                .jump
                .as_ref()
                .is_some_and(|jump| jump.state == State::Ended(Ended::NotFound))
            {
                window.refresh();
            }
        });
    }
}

/// A pane's jump to a heading: the one owner of it (see the module). `S` is what the pane shows
/// a reader of: World's and Lookup's note id, the Library's file by its owner and path.
pub struct PaneJump<S> {
    shown: Option<(S, String)>,
    landing: Landing,
    missed: bool,
}

impl<S> Default for PaneJump<S> {
    fn default() -> Self {
        Self {
            shown: None,
            landing: Landing::default(),
            missed: false,
        }
    }
}

impl<S: PartialEq> PaneJump<S> {
    /// The pane's navigation: show heading `heading` of `document`, which the pane shows as
    /// `shown`, in its column `column`. It takes the place of any jump; `None` ends the jump.
    pub fn ask(
        &mut self,
        shown: S,
        document: uuid::Uuid,
        heading: Option<String>,
        column: &ScrollHandle,
    ) {
        self.missed = false;
        let mut pending = self.landing.0.borrow_mut();
        pending.jump = heading.as_ref().map(|heading| Jump {
            document,
            want: Target::Heading(LinkHeading::of_link(heading)),
            column: column.clone(),
            state: State::Asked,
        });
        self.shown = heading.map(|heading| (shown, heading));
    }

    /// Once a frame, before anything draws: what the pane shows a reader of (`None`: nothing).
    /// A jump for something else ends, and so does one that is over.
    pub fn shown(&mut self, now: Option<&S>) {
        let mut pending = self.landing.0.borrow_mut();
        let same = self.shown.as_ref().map(|(shown, _)| shown) == now;
        self.missed = same
            && pending
                .jump
                .as_ref()
                .is_some_and(|jump| jump.state == State::Ended(Ended::NotFound));
        let over = pending.jump.as_ref().is_none_or(|jump| jump.state.over());
        if over || !same {
            pending.jump = None;
            self.shown = None;
        }
    }

    /// The last complete drawing of this document could not find the target.
    pub fn missed(&self) -> bool {
        self.missed
    }

    /// What the pane gives the readers it draws.
    pub fn landing(&self) -> &Landing {
        &self.landing
    }

    /// The jump that is not over: its note and heading.
    pub fn pending(&self) -> Option<(uuid::Uuid, String)> {
        let pending = self.landing.0.borrow();
        let jump = pending.jump.as_ref().filter(|jump| !jump.state.over())?;
        Some((jump.document, self.shown.as_ref()?.1.clone()))
    }

    /// Tests: the jump's state, over or not, until the pane drops it.
    #[cfg(test)]
    pub(crate) fn state(&self) -> Option<State> {
        self.landing.0.borrow().jump.as_ref().map(|jump| jump.state)
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, Ended, FrameEnd, Move, State};
    use gpui::px;

    /// Every way through a jump's life, by its one move function.
    #[test]
    fn a_jump_moves_by_one_function() {
        let found = |settled_above, offset: f32, to: f32| Move::Found {
            settled_above,
            offset: px(offset),
            to: px(to),
        };
        let painted = |offset: f32| Move::Painted {
            offset: px(offset),
            max: px(5000.),
        };
        let reach = |offset: f32, max: f32| Move::Painted {
            offset: px(offset),
            max: px(max),
        };
        let end = Move::FrameEnd;
        let complete = |found| Move::FrameEnd(FrameEnd::Complete { found });
        let waiting = |left: f32| State::Waiting { left: px(left) };
        for (state, step, next, act) in [
            // Found with every size above known: it lands, and is over.
            (
                State::Asked,
                found(true, 0., -800.),
                State::Landed,
                Act::Scroll,
            ),
            (
                State::Asked,
                found(true, -800., -800.),
                State::Landed,
                Act::Nothing,
            ),
            // Found with a size above not known: it lands, and waits where it left the column.
            (
                State::Asked,
                found(false, 0., -800.),
                waiting(-800.),
                Act::Scroll,
            ),
            (
                waiting(-800.),
                found(false, -800., -960.),
                waiting(-960.),
                Act::Scroll,
            ),
            (
                waiting(-960.),
                found(true, -960., -960.),
                State::Landed,
                Act::Nothing,
            ),
            // The DM's own scroll ends a waiting jump; the jump's own offset does not.
            (
                waiting(-800.),
                painted(-700.),
                State::Ended(Ended::Scrolled),
                Act::Nothing,
            ),
            (waiting(-800.), painted(-800.), waiting(-800.), Act::Nothing),
            // The layout's cut of an offset past the column's reach is not the DM's scroll.
            (
                waiting(-800.),
                reach(-600., 600.),
                waiting(-800.),
                Act::Nothing,
            ),
            (
                waiting(-800.),
                reach(-500., 600.),
                State::Ended(Ended::Scrolled),
                Act::Nothing,
            ),
            // A complete frame of the note without its heading ends an asked jump and a waiting
            // one (a sync renamed the heading); an incomplete one, or one that drew no reader of
            // the note, keeps it.
            (
                State::Asked,
                complete(false),
                State::Ended(Ended::NotFound),
                Act::Nothing,
            ),
            (
                State::Asked,
                end(FrameEnd::Incomplete),
                State::Asked,
                Act::Nothing,
            ),
            (
                State::Asked,
                end(FrameEnd::NotPainted),
                State::Asked,
                Act::Nothing,
            ),
            (waiting(-800.), complete(true), waiting(-800.), Act::Nothing),
            (
                waiting(-800.),
                complete(false),
                State::Ended(Ended::NotFound),
                Act::Nothing,
            ),
            (
                waiting(-800.),
                end(FrameEnd::Incomplete),
                waiting(-800.),
                Act::Nothing,
            ),
            // An asked jump waits for its heading; one that is over takes no move.
            (State::Asked, painted(-50.), State::Asked, Act::Nothing),
            (
                State::Landed,
                found(false, 0., -800.),
                State::Landed,
                Act::Nothing,
            ),
            (
                State::Ended(Ended::Scrolled),
                found(true, 0., -800.),
                State::Ended(Ended::Scrolled),
                Act::Nothing,
            ),
        ] {
            assert_eq!(state.step(step), (next, act), "{state:?} with {step:?}");
        }
    }
}
