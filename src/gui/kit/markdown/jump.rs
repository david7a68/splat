//! Scrolls a pane to a heading, a block id or an excerpt of the note its readers draw.
use crate::gui::kit::refresh_next_frame;
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{App, Pixels, ScrollHandle, Window, point, px};
use splat_content_ui::note_draft::headings::LinkHeading;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;
use uuid::Uuid;

enum State {
    Asked,
    /// It landed under an image that has no size yet, and left the column at this offset.
    Waiting(Pixels),
    Landed,
    /// The note does not have the place.
    Missed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Heading(LinkHeading),
    Excerpt(Range<usize>),
}

struct Jump {
    document: Uuid,
    want: Target,
    column: ScrollHandle,
    state: State,
    /// The mark of an excerpt stays.
    kept: bool,
}

#[derive(Default)]
struct Frame {
    scheduled: bool,
    painted: bool,
    incomplete: bool,
    found: bool,
    unsettled: bool,
}

#[derive(Default)]
struct Pending {
    jump: Option<Jump>,
    frame: Frame,
}

impl Pending {
    fn active(&mut self, document: Option<Uuid>) -> Option<&mut Jump> {
        let over = |jump: &Jump| matches!(jump.state, State::Landed | State::Missed);
        let jump = self.jump.as_mut().filter(|jump| !over(jump))?;
        document
            .is_none_or(|document| document == jump.document)
            .then_some(jump)
    }
}

#[derive(Clone, Default)]
pub struct Landing(Rc<RefCell<Pending>>);

impl Landing {
    fn ask(&self, document: Uuid, want: Target, column: &ScrollHandle) {
        let (column, state) = (column.clone(), State::Asked);
        self.0.borrow_mut().jump = Some(Jump {
            document,
            want,
            column,
            state,
            kept: false,
        });
    }

    pub(super) fn wanted(&self, document: Option<Uuid>) -> Option<Target> {
        let mut pending = self.0.borrow_mut();
        pending
            .active(Some(document?))
            .map(|jump| jump.want.clone())
    }

    pub(crate) fn wants(&self, document: Option<Uuid>, heading: &str) -> bool {
        self.wanted(document) == Some(Target::Heading(LinkHeading::heading(heading)))
    }

    /// No reader drawn so far in this frame can still grow.
    pub(crate) fn settled_so_far(&self) -> bool {
        let frame = &self.0.borrow().frame;
        !frame.unsettled && !frame.incomplete
    }

    pub(crate) fn painted(
        &self,
        document: Option<Uuid>,
        complete: bool,
        settled: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut pending = self.0.borrow_mut();
        pending.frame.unsettled |= !settled;
        let Some(jump) = document.and_then(|document| pending.active(Some(document))) else {
            return;
        };
        let (offset, most) = (jump.column.offset().y, jump.column.max_offset().y);
        if let State::Waiting(left) = jump.state
            && (offset - left.clamp(-most, px(0.0))).abs() > px(0.5)
        {
            // The DM scrolled.
            pending.jump = None;
            return;
        }
        pending.frame.painted = true;
        pending.frame.incomplete |= !complete;
        drop(pending);
        self.schedule(window, cx);
    }

    pub(super) fn found(
        &self,
        document: Option<Uuid>,
        want: &Target,
        top: Pixels,
        settled: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.wanted(document).as_ref() != Some(want) {
            return;
        }
        let mut pending = self.0.borrow_mut();
        pending.frame.found = true;
        let Some(jump) = pending.active(document) else {
            return;
        };
        let offset = jump.column.offset();
        let view = jump.column.bounds();
        let excerpt = matches!(want, Target::Excerpt(_));
        let below = top - view.top() - offset.y;
        let to = match excerpt && below + Type::Prose.line_px() < view.size.height {
            true => px(0.0),
            false => -below,
        };
        let to = to.clamp(-jump.column.max_offset().y, px(0.0));
        if (offset.y - to).abs() > px(0.5) {
            jump.column.set_offset(point(offset.x, to));
            refresh_next_frame(window);
        }
        jump.state = if settled {
            State::Landed
        } else {
            State::Waiting(to)
        };
        let ends = settled && excerpt && !jump.kept;
        drop(pending);
        if ends {
            let marked = Rc::downgrade(&self.0);
            let clear = async move |cx: &mut gpui::AsyncWindowContext| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if let Some(marked) = marked.upgrade() {
                    marked.borrow_mut().jump = None;
                    let _ = cx.update(|window, _| window.refresh());
                }
            };
            window.spawn(cx, clear).detach();
        }
        self.schedule(window, cx);
    }

    /// After every reader of this frame: end a jump to a place that none of them has.
    fn schedule(&self, window: &mut Window, cx: &mut App) {
        if std::mem::replace(&mut self.0.borrow_mut().frame.scheduled, true) {
            return;
        }
        let landing = self.clone();
        window.defer(cx, move |window, _| {
            let mut pending = landing.0.borrow_mut();
            let frame = std::mem::take(&mut pending.frame);
            if frame.painted
                && !frame.incomplete
                && !frame.found
                && let Some(jump) = pending.active(None)
            {
                jump.state = State::Missed;
                window.refresh();
            }
        });
    }
}

#[derive(Clone)]
pub(crate) struct Excerpt(Landing);

impl Excerpt {
    pub(crate) fn new(document: Uuid, bytes: Range<usize>, column: &ScrollHandle) -> Self {
        let landing = Landing::default();
        landing.ask(document, Target::Excerpt(bytes), column);
        Self(landing)
    }

    /// The mark stays while the text shows. It is of a search that found the words.
    pub(crate) fn kept(self) -> Self {
        if let Some(jump) = &mut self.0.0.borrow_mut().jump {
            jump.kept = true;
        }
        self
    }

    pub(super) fn show(&self, reader: super::Markdown) -> super::Markdown {
        let pending = self.0.0.borrow();
        match &pending.jump {
            Some(Jump {
                document,
                want: Target::Excerpt(bytes),
                state,
                ..
            }) if reader.note() == Some(*document) && !matches!(state, State::Missed) => {
                reader.lands(&self.0).selection(Some(bytes.clone()))
            }
            _ => reader,
        }
    }
}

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
    pub fn ask(
        &mut self,
        shown: S,
        document: Uuid,
        heading: Option<String>,
        column: &ScrollHandle,
    ) {
        self.missed = false;
        self.landing.0.borrow_mut().jump = None;
        if let Some(heading) = &heading {
            let want = Target::Heading(LinkHeading::of_link(heading));
            self.landing.ask(document, want, column);
        }
        self.shown = heading.map(|heading| (shown, heading));
    }

    /// Say once a frame, before anything draws, what the pane shows.
    pub fn shown(&mut self, now: Option<&S>) {
        let same = self.shown.as_ref().map(|(shown, _)| shown) == now;
        let mut pending = self.landing.0.borrow_mut();
        let missed = |jump: &Jump| matches!(jump.state, State::Missed);
        self.missed = same && pending.jump.as_ref().is_some_and(missed);
        if !same || pending.active(None).is_none() {
            pending.jump = None;
            self.shown = None;
        }
    }

    pub fn missed(&self) -> bool {
        self.missed
    }

    pub fn landing(&self) -> &Landing {
        &self.landing
    }

    pub fn pending(&self) -> Option<(Uuid, String)> {
        let document = self.landing.0.borrow_mut().active(None)?.document;
        Some((document, self.shown.as_ref()?.1.clone()))
    }
}
