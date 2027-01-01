//! The scrolling plane of a canvas and its cards.
mod align;
mod arrows;
mod geometry;

use super::{AutoPan, Mode, Placement, Site};
use crate::canvas::{Board, Card, Clip, Content, Edge, Frame, Side};
use crate::design::memo::Revision;
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::{Chord, key_table};
use crate::gui::theme::{self, Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use align::Neighbours;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Bounds, Context, Div, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, Stateful, StatefulInteractiveElement, Styled,
    Window, div, point, px,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

pub(super) const CARD_WIDTH: i32 = 276;
pub(super) const CARD_HEIGHT: i32 = 280;
/// A new card takes the height of its words, up to this.
pub(super) const CARD_MOST: i32 = 400;
/// The room of the search for a note.
pub(super) const PICKER: (i32, i32) = (CARD_WIDTH, CARD_HEIGHT);
const GAP: i32 = 36;
/// The space at the left of a new card, when it is free: the words of an arrow have room in it.
const ARROW_GAP: i32 = 120;

#[derive(Default)]
pub(super) struct State {
    host: Option<crate::Page>,
    scroll: ScrollHandle,
    gesture: kit::scroll::Gesture,
    /// How far the DM read each card. A card on another note starts at its top.
    reading: HashMap<(String, Option<uuid::Uuid>), ScrollHandle>,
    /// The card under the pointer, which takes the wheel.
    pointed: Option<String>,
    layout: Option<Rc<geometry::Layout>>,
    reveal: Option<Reveal>,
    /// The drawn groups. A group is never selected, so its focus says which one an act is for.
    groups: Vec<(String, gpui::WeakFocusHandle)>,
    keyboard: Option<Focus>,
    /// Where the DM holds the card or the group. A press on an arrow holds neither.
    grab: Option<Point<Pixels>>,
    motion: Option<Motion>,
    /// A drop on a title shows no hint until the pointer leaves.
    quiet: Option<String>,
    menu_at: Point<Pixels>,
    /// The side chosen in the arrow menu, only while its card list is open.
    pub(super) move_picker: Option<MoveEnd>,
    several: Several,
    hand: Rc<Cell<Option<Hand>>>,
    /// The card that the last act selected or opened with one click.
    clicked: Option<String>,
    /// The same at the start of this press. The second click in a row edits the words. After any
    /// other press or key, a click can be for the keys, also on the selected card.
    before: Option<String>,
}

/// What the menu of a card says about all the selected cards. A menu closes when they change.
#[derive(Default)]
struct Several {
    blocked: Option<&'static str>,
    /// The colour, if they all have the same one.
    color: Option<Option<String>>,
}

#[derive(Clone, Copy)]
enum Hand {
    Pan(Pan),
    Box(Point<Pixels>),
    Resize(Grip),
}

#[derive(Clone, Copy)]
struct Pan {
    button: MouseButton,
    start: Point<Pixels>,
    last: Point<Pixels>,
    /// It is not a click, also if it comes back to where it started.
    moved: bool,
}

impl Pan {
    fn to(self, last: Point<Pixels>) -> Self {
        let moved = self.moved || (last - self.start).magnitude() > gpui::DRAG_THRESHOLD;
        Self {
            last,
            moved,
            ..self
        }
    }
}

impl Hand {
    fn pan(event: &gpui::MouseDownEvent) -> Self {
        let (button, start) = (event.button, event.position);
        Self::Pan(Pan {
            button,
            start,
            last: start,
            moved: false,
        })
    }

    fn button(self) -> MouseButton {
        match self {
            Self::Pan(pan) => pan.button,
            Self::Box(_) | Self::Resize(_) => MouseButton::Left,
        }
    }
}

/// Only direct navigation may move the view: a pan, zoom, an explicit jump
/// or opening the selected card on the other page.
/// Finishing text returns to its card. Placing a note needs a jump only if
/// none of it is on screen. Selection and Undo never ask to scroll.
#[derive(Clone)]
enum Reveal {
    Jump(String),
    Added(String),
}

#[derive(Clone, Copy)]
pub(super) enum Zoom {
    Fit,
    /// This part of the board, in the middle of the view.
    Part(geometry::Part),
    Actual,
    By(f32),
}

enum Focus {
    Board,
    Card(String),
    Arrow(String),
    ArrowMenu(String, Option<Point<Pixels>>),
    Restored(String),
}

#[derive(Clone)]
struct Drag {
    revision: Revision,
    id: String,
}

impl Drag {
    fn of(layout: &geometry::Layout, card: &Card) -> Self {
        Self {
            revision: layout.revision,
            id: card.id.clone(),
        }
    }
}

/// Read the file again before a drop writes to it.
fn unchanged(root: &mut SplatRoot, revision: Revision, again: &str) -> Result<(), String> {
    root.pages.canvas.refresh(true);
    if super::at_revision(root, revision) && root.pages.canvas.read_error.is_none() {
        return Ok(());
    }
    let name = root.pages.canvas.active.current.as_deref();
    Err(format!(
        "{}.canvas changed. {again}",
        name.unwrap_or_default()
    ))
}

/// The start or the end of an arrow, by its place in the layout that the DM saw.
#[derive(Clone, Copy)]
struct End {
    index: usize,
    start: bool,
}

/// The side chosen in the menu, waiting for a card.
#[derive(Clone, Copy)]
pub(super) struct MoveEnd {
    revision: Revision,
    end: End,
    side: Side,
}

impl MoveEnd {
    pub(super) fn current(self, board: &Board) -> bool {
        self.revision == board.revision()
    }

    /// The card that must stay put, and the title of the open list.
    pub(super) fn choices(self, board: &Board) -> Option<(&str, String)> {
        if !self.current(board) {
            return None;
        }
        let edge = &board.edges()[self.end.index];
        let (other, part) = if self.end.start {
            (&edge.to, "start")
        } else {
            (&edge.from, "end")
        };
        let side = super::controls::side_name(self.side).to_lowercase();
        Some((other, format!("Move {part} to the {side} of…")))
    }

    pub(super) fn apply(self, root: &mut SplatRoot, to: &str) {
        self.end.move_to(root, self.revision, Some((to, self.side)));
    }
}

impl End {
    /// Check the file on every drop, including one with no destination.
    fn move_to(self, root: &mut SplatRoot, revision: Revision, target: Option<(&str, Side)>) {
        if let Err(why) = unchanged(root, revision, "Move the arrow again.") {
            return super::error(root, why);
        }
        let Some((to, side)) = target else { return };
        let state = &mut root.pages.canvas;
        let id = state.tab().unwrap().board.edges()[self.index].id.clone();
        let moved = state.change_arrow(&root.app, Some(&id), |board| {
            board.move_end(&id, self.start, to, side)
        });
        if moved.is_some() {
            state.resume();
        }
    }
}

/// A line that the pointer draws from a card.
#[derive(Clone, Copy)]
enum Pulled {
    /// A new arrow from this side.
    New(Side),
    /// An arrow on the board. The card holds its other end.
    Moved(End),
}

#[derive(Clone)]
pub(super) struct Pull {
    source: Drag,
    side: Side,
}

impl Pull {
    pub(super) fn start(&self) -> (&str, Side) {
        (&self.source.id, self.side)
    }

    pub(super) fn check(&self, root: &mut SplatRoot) -> Result<(), String> {
        let checked = unchanged(root, self.source.revision, "Draw the arrow again.");
        // No choice of the open note picker can end this arrow.
        if checked.is_err() && matches!(root.pages.canvas.mode, Mode::Search(_)) {
            super::cancel(root);
        }
        checked
    }

    /// The place of a new card at the end of this arrow.
    fn site(&self, root: &mut SplatRoot, at: Option<(i32, i32)>) -> Site {
        let shifted = root
            .pages
            .canvas
            .proposal()
            .map(|(_, by)| by)
            .unwrap_or_default();
        root.pages.canvas.select(Some(self.source.id.clone()));
        match at {
            Some(at) => Site { at, pan: None },
            None => root
                .pages
                .canvas
                .tab_mut()
                .unwrap()
                .suggest(PICKER, shifted),
        }
    }

    fn search(&self, root: &mut SplatRoot, at: Option<(i32, i32)>) {
        let site = self.site(root, at);
        super::search(
            root,
            Placement::Add {
                site,
                from: Some(self.clone()),
            },
        );
    }

    pub(super) fn connect(&self, root: &mut SplatRoot, to: &str) -> bool {
        if self.source.id == to {
            super::error(root, "Choose another card for this arrow.".into());
            return false;
        }
        root.pages
            .canvas
            .change_arrow(&root.app, None, |board| {
                board.connect_from(&self.source.id, to, "", Some(self.side))
            })
            .is_some()
    }
}

struct Motion {
    drag: Drag,
    via: Via,
}

impl Motion {
    fn title(&self) -> Option<&Rc<Cell<Bounds<Pixels>>>> {
        match &self.via {
            Via::Pointer { title, .. } => Some(title),
            Via::Keys(..) => None,
        }
    }
}

enum Via {
    Pointer {
        _scroll: gpui::Task<()>,
        title: Rc<Cell<Bounds<Pixels>>>,
        pulled: Option<Pulled>,
    },
    Keys(gpui::FocusHandle, String, (i32, i32)),
}

impl State {
    fn pull(&self) -> Option<(&Drag, Pulled)> {
        let motion = self.motion.as_ref()?;
        match motion.via {
            Via::Pointer {
                pulled: Some(pulled),
                ..
            } => Some((&motion.drag, pulled)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn examined(&self) -> usize {
        self.layout.as_ref().unwrap().examined.get()
    }

    #[cfg(test)]
    pub(super) fn snapped(&self) -> usize {
        self.layout.as_ref().unwrap().snapped.get()
    }

    #[cfg(test)]
    pub(super) fn arrow_checks(&self) -> usize {
        self.layout.as_ref().unwrap().arrow_checks.get()
    }

    pub(super) fn scale(&self) -> f32 {
        self.layout.as_ref().map_or(1., |layout| layout.scale)
    }

    /// Free space of this size. The view stays.
    fn vacancy(&self, board: &Board, selected: Option<&str>, size: (i32, i32)) -> (i32, i32) {
        self.layout.as_ref().map_or((0, 0), |layout| {
            let view = Bounds::new(Point::default() - self.scroll.offset(), layout.room);
            layout.vacancy(board, selected, view, size)
        })
    }

    pub(super) fn suggest(
        &mut self,
        board: &Board,
        selected: Option<&str>,
        size: (i32, i32),
        shifted: Point<Pixels>,
    ) -> Site {
        let Some(layout) = &self.layout else {
            let x = board
                .cards()
                .iter()
                .map(|card| card.x.saturating_add(card.width).saturating_add(ARROW_GAP))
                .max()
                .unwrap_or(0);
            return Site {
                at: (x, 0),
                pan: Some(AutoPan {
                    by: Point::default(),
                    to: self.place(),
                }),
            };
        };
        let view = Bounds::new(Point::default() - self.scroll.offset(), layout.room);
        let at = self.vacancy(board, selected, size);
        let (rect, _) = layout.overlay(view, Some(at), size);
        let shift = rect.origin
            - (point(px(at.0 as f32), px(at.1 as f32)) * layout.scale
                + layout.origin(&self.scroll));
        self.pan(shift);
        Site {
            at,
            pan: Some(AutoPan {
                by: shift + shifted,
                to: self.place(),
            }),
        }
    }

    pub(super) fn place(&self) -> super::CanvasTarget {
        let origin = self
            .layout
            .as_ref()
            .map(|layout| layout.origin(&self.scroll));
        super::CanvasTarget::View(origin.unwrap_or(point(S, S)), self.scale())
    }

    pub(super) fn restore(&mut self, origin: Point<Pixels>, scale: f32) {
        if let Some(layout) = &mut self.layout {
            Rc::make_mut(layout).place(origin, scale, &self.scroll);
        }
    }

    fn zoom(&mut self, act: Zoom, at: Option<Point<Pixels>>, board: &Board, window: &Window) {
        let Some(layout) = &mut self.layout else {
            return;
        };
        let bounds = self.scroll.bounds();
        let at = at
            .filter(|at| bounds.contains(at))
            .unwrap_or_else(|| match act {
                Zoom::Actual => bounds.origin + point(S, S),
                _ => bounds.center(),
            });
        let layout = Rc::make_mut(layout);
        layout.zoom(act, at - bounds.origin, &self.scroll);
        if matches!(act, Zoom::Fit) {
            layout.fit_arrows(board, window, &self.scroll);
        }
        self.cancel_nudge();
    }

    pub(super) fn title_visible(&self, card: &Card) -> bool {
        let Some(layout) = &self.layout else {
            return false;
        };
        Self::visible(&self.scroll, layout.rect(card))
    }

    fn visible(scroll: &ScrollHandle, rect: Bounds<Pixels>) -> bool {
        let rect = rect + scroll.offset();
        let title = Bounds::new(
            rect.origin,
            gpui::size(rect.size.width, Density::Read.row()),
        );
        let room = scroll.bounds().size;
        title.left() >= Pixels::ZERO
            && title.right() <= room.width
            && title.top() >= Pixels::ZERO
            && title.bottom() <= room.height
    }

    pub(super) fn resume(&mut self, id: &str) {
        self.keyboard = Some(Focus::Card(id.to_owned()));
    }

    pub(super) fn added(&mut self, id: &str) {
        self.reveal = Some(Reveal::Added(id.to_owned()));
    }

    pub(super) fn return_to(&mut self, id: &str) {
        self.resume(id);
        self.show(id);
    }

    /// Move the board as little as needed. The keyboard stays where it is.
    pub(super) fn show(&mut self, id: &str) {
        self.reveal = Some(Reveal::Jump(id.to_owned()));
    }

    /// The pointer is down on the board, so the board moves only for a card that is out of view.
    pub(super) fn hold_place(&mut self) {
        if let Some(Reveal::Jump(id)) = self.reveal.take() {
            self.added(&id);
        }
    }

    pub(super) fn focus_arrow(&mut self, id: String) {
        self.keyboard = Some(Focus::Arrow(id));
    }

    pub(super) fn focus_board(&mut self) {
        self.keyboard = Some(Focus::Board);
    }

    pub(super) fn take_board_focus(&mut self) -> bool {
        self.keyboard
            .take_if(|f| matches!(f, Focus::Board))
            .is_some()
    }

    pub(super) fn restored(&mut self, id: String) {
        self.keyboard = Some(Focus::Restored(id));
    }

    pub(super) fn cancel_nudge(&mut self) -> bool {
        let nudge = self
            .motion
            .take_if(|motion| matches!(motion.via, Via::Keys(..)));
        nudge.is_some()
    }

    pub(super) fn reading(&mut self, card: &str, note: Option<uuid::Uuid>) -> ScrollHandle {
        let place = self.reading.entry((card.to_owned(), note));
        place.or_default().clone()
    }

    pub(super) fn points_at(&self, card: &str) -> bool {
        self.pointed.as_deref() == Some(card)
    }

    fn point(&self, at: Point<Pixels>) -> Point<Pixels> {
        at - self.scroll.bounds().origin - self.scroll.offset()
    }

    pub(super) fn pan(&mut self, by: Point<Pixels>) {
        if let Some(layout) = &mut self.layout {
            let origin = layout.origin(&self.scroll);
            let scale = layout.scale;
            Rc::make_mut(layout).place(origin + by, scale, &self.scroll);
        }
    }

    fn arrow_shift(&self, index: usize) -> Option<Point<Pixels>> {
        let layout = self.layout.as_ref()?;
        let view = Bounds::new(Point::default() - layout.origin(&self.scroll), layout.room);
        layout.routes.get()?.reveal(index, view.inset(S))
    }

    pub(super) fn arrow_visible(&self, index: usize) -> bool {
        self.arrow_shift(index) == Some(Point::default())
    }

    /// Move the board as little as needed to see a part of this arrow.
    fn show_arrow(&mut self, index: usize) {
        if let Some(by) = self.arrow_shift(index).filter(|by| *by != Point::default()) {
            self.pan(by);
        }
    }

    fn edge(&mut self, at: Point<Pixels>, cx: &mut Context<SplatRoot>) {
        let bounds = self.scroll.bounds();
        let by = |p: Pixels, start: Pixels, end: Pixels| {
            if p < start + px(40.) {
                S
            } else if p > end - px(40.) {
                -S
            } else {
                px(0.)
            }
        };
        let delta = point(
            by(at.x, bounds.left(), bounds.right()),
            by(at.y, bounds.top(), bounds.bottom()),
        );
        if bounds.contains(&at) && delta != Point::default() {
            self.pan(delta);
            cx.notify();
        }
    }

    pub(super) fn cancel_box(&self) -> bool {
        matches!(self.hand.take(), Some(Hand::Box(_) | Hand::Resize(_)))
    }

    fn box_at(&self, start: Point<Pixels>, end: Point<Pixels>) -> Bounds<Pixels> {
        let bounds = self.scroll.bounds();
        let start = start.clamp(&bounds.origin, &bounds.bottom_right());
        let end = end.clamp(&bounds.origin, &bounds.bottom_right());
        Bounds::from_corners(self.point(start.min(&end)), self.point(start.max(&end)))
    }

    /// A history jump can be waiting for the frame that draws the group.
    pub(super) fn group_visit(
        &self,
        board: &Board,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<&str> {
        let id = match &self.keyboard {
            Some(Focus::Card(id)) => id,
            Some(_) => return None,
            None => self.group(window, cx)?,
        };
        board.card(id).is_some_and(Card::is_group).then_some(id)
    }

    /// The group that has the keyboard.
    fn group(&self, window: &Window, cx: &gpui::App) -> Option<&str> {
        let focus = window.focused(cx)?;
        let mut groups = self.groups.iter();
        let group = groups.find(|(_, group)| *group == focus)?;
        Some(&group.0)
    }

    fn destination(&self, window: &Window) -> Option<(i32, i32)> {
        let at = self.point(window.mouse_position()) - self.grab.unwrap_or_default();
        Some(self.layout.as_ref()?.position(at))
    }
}

fn neighbour(board: &Board, id: &str, direction: &str) -> Option<String> {
    let centre = |card: &Card| {
        let twice = |at: i32, size: i32| i64::from(at) * 2 + i64::from(size);
        (twice(card.x, card.width), twice(card.y, card.height))
    };
    let (x, y) = centre(board.card(id)?);
    let others = board.cards().iter().filter(|card| card.id != id);
    let distances = others.filter_map(|card| {
        let (cx, cy) = centre(card);
        let (dx, dy) = (cx - x, cy - y);
        let (along, across) = match direction {
            "left" => (-dx, dy.abs()),
            "right" => (dx, dy.abs()),
            "up" => (-dy, dx.abs()),
            "down" => (dy, dx.abs()),
            _ => return None,
        };
        let ahead = along > 0;
        ahead.then_some(((across > along, along + across, across), &card.id))
    });
    let nearest = distances.min_by_key(|(distance, _)| *distance);
    nearest.map(|(_, id)| id.clone())
}

#[derive(Clone, Copy)]
struct Slide<'a> {
    lead: &'a Card,
    group: Option<&'a super::Selection>,
    dx: i32,
    dy: i32,
}

impl<'a> Slide<'a> {
    fn new(root: &'a SplatRoot, drag: &'a Drag, (x, y): (i32, i32)) -> Option<Self> {
        let start = super::board(root)?.card(&drag.id)?;
        Some(Self {
            lead: start,
            group: super::selection(root).filter(|s| s.contains(&drag.id)),
            dx: x.saturating_sub(start.x),
            dy: y.saturating_sub(start.y),
        })
    }

    /// The frame around all the cards that move, before they move, with `of` as the frame of each.
    /// A group has its cards inside it.
    fn around(&self, board: &Board, of: impl Fn(Frame) -> Frame) -> Frame {
        let selected = self.group.into_iter().flat_map(super::Selection::ids);
        let cards = selected.filter_map(|id| board.card(id));
        let around = Frame::around(cards.map(|card| of(card.frame())));
        around.unwrap_or_else(|| of(self.lead.frame()))
    }

    fn position(&self, card: &Card) -> Option<(i32, i32)> {
        let moves = card.id == self.lead.id
            || self.group.is_some_and(|s| s.contains(&card.id))
            || self.lead.holds(card);
        moves.then(|| {
            (
                card.x.saturating_add(self.dx),
                card.y.saturating_add(self.dy),
            )
        })
    }
}

/// Ctrl puts a card or an edge exactly where the pointer is.
fn snaps(window: &Window, cx: &gpui::App) -> bool {
    let held = window.modifiers();
    !(held.control || held.secondary(cx))
}

/// Alt leaves the cards where they are, and drops copies of them.
fn copies(window: &Window) -> bool {
    window.modifiers().alt
}

/// The other visible cards, or groups for a group. A sync can change the file during the drag, and
/// the last layout is for the cards before it.
fn neighbours(root: &SplatRoot, lead: &Card, moves: impl Fn(&Card) -> bool) -> Neighbours {
    let tab = root.pages.canvas.tab().expect("the canvas of the card");
    let layout = tab.view.layout.as_ref();
    let Some(layout) = layout.filter(|layout| layout.revision == tab.board.revision()) else {
        return Neighbours::default();
    };
    if covered(root, lead) {
        return Neighbours::default();
    }
    let view = Bounds::new(Point::default() - tab.view.scroll.offset(), layout.room);
    let cards = layout.visible(&tab.board, view, None, None);
    #[cfg(test)]
    layout.snapped.set(layout.examined.get());
    let others = cards
        .iter()
        .filter(|card| card.is_group() == lead.is_group() && !moves(card) && !covered(root, card));
    let in_file = |shown: Pixels| f32::from(shown) / layout.scale;
    Neighbours {
        frames: others.map(Card::frame).collect(),
        reach: in_file(theme::FOCUS_WIDTH * 3.).round() as i32,
        least: in_file(geometry::minimum()).ceil() as i32,
    }
}

/// An open editor can be larger than its card, or beside it. Then the edges of the card do not show.
fn covered(root: &SplatRoot, card: &Card) -> bool {
    let Some(tab) = root.pages.canvas.tab() else {
        return false;
    };
    let Some(layout) = &tab.view.layout else {
        return false;
    };
    let view = Bounds::new(Point::default() - tab.view.scroll.offset(), layout.room);
    let editor = match &root.pages.canvas.mode {
        Mode::Text(visit) if visit.card.id == card.id => {
            text_editor(layout, view, (card.x, card.y), visit.size) + view.origin
        }
        _ if super::editing(root, &card.id) => layout.editor(card, view),
        _ => return false,
    };
    let (shown, own) = (editor, layout.rect(card));
    let apart = |a: Point<Pixels>, b: Point<Pixels>| (a - b).magnitude() >= 1.;
    apart(shown.origin, own.origin) || apart(shown.bottom_right(), own.bottom_right())
}

/// Where the editor of a text card floats in the view. **Done** has room below it.
fn text_editor(
    layout: &geometry::Layout,
    view: Bounds<Pixels>,
    at: (i32, i32),
    size: (i32, i32),
) -> Bounds<Pixels> {
    let mut room = view;
    room.size.height -= Density::Read.control() + XS;
    layout.overlay(room, Some(at), size).0
}

/// Where the card that the pointer holds lands, and the lines that it snaps to. Shift keeps the
/// drag on one axis.
fn landing(
    root: &SplatRoot,
    drag: &Drag,
    window: &Window,
    cx: &gpui::App,
) -> Option<((i32, i32), Vec<Frame>)> {
    let tab = root.pages.canvas.tab()?;
    let mut to = tab.view.destination(window)?;
    let Some(card) = tab.board.card(&drag.id) else {
        return Some((to, Vec::new()));
    };
    let mut free = [true; 2];
    if window.modifiers().shift {
        if to.0.abs_diff(card.x) >= to.1.abs_diff(card.y) {
            (to.1, free[1]) = (card.y, false);
        } else {
            (to.0, free[0]) = (card.x, false);
        }
    }
    // A change of the file ends the drag, so nothing shows where the card would go.
    let live = drag.revision == tab.board.revision();
    let slide = Slide::new(root, drag, to).filter(|_| live && snaps(window, cx));
    let Some(slide) = slide else {
        return Some((to, Vec::new()));
    };
    let mut lead = card.clone();
    (lead.x, lead.y) = to;
    let stays = copies(window);
    let near = neighbours(root, &lead, |card| !stays && slide.position(card).is_some());
    let around = slide.around(&tab.board, |frame| frame);
    let drawn = slide.around(&tab.board, |frame| near.drawn(frame));
    let around = near.held(around, drawn);
    let frame = |to: (i32, i32)| align::Held {
        frame: Frame {
            x: around.frame.x.saturating_add(to.0.saturating_sub(card.x)),
            y: around.frame.y.saturating_add(to.1.saturating_sub(card.y)),
            ..around.frame
        },
        ..around
    };
    let held = to;
    let across = |y| match free[0] {
        true => held
            .0
            .saturating_add(near.snap_all(frame((held.0, y)), false)),
        false => held.0,
    };
    let down = |x| match free[1] {
        true => held
            .1
            .saturating_add(near.snap_all(frame((x, held.1)), true)),
        false => held.1,
    };
    // A snap on one axis can take the card out of the row that gave the snap on the other one.
    let mut x = across(held.1);
    let mut settled = None;
    for _ in 0..4 {
        let y = down(x);
        let again = across(y);
        if again == x {
            settled = Some((x, y));
            break;
        }
        x = again;
    }
    to = settled.unwrap_or_else(|| (across(held.1), held.1));
    (lead.x, lead.y) = to;
    if covered(root, &lead) {
        return Some((held, Vec::new()));
    }
    let axes = [false, true]
        .into_iter()
        .zip(free)
        .filter(|(_, free)| *free);
    let guides = axes.flat_map(|(down, _)| near.guides(frame(to), down));
    Some((to, guides.collect()))
}

fn place(root: &mut SplatRoot, drag: &Drag, to: (i32, i32), copies: bool) {
    if !super::at_revision(root, drag.revision) {
        return super::error(
            root,
            "The canvas changed on disk. The cards stay where they were.".into(),
        );
    }
    let group = super::board(root).and_then(|board| board.card(&drag.id));
    let group = group.is_some_and(Card::is_group);
    if !group && !super::chosen(root, &drag.id) {
        super::choose_card(root, &drag.id);
    } else if matches!(root.pages.canvas.mode, Mode::Search(..)) {
        root.pages.canvas.reset();
    }
    let Some(slide) = Slide::new(root, drag, to) else {
        return;
    };
    if copies {
        let cards = super::board(root).expect("a copy has a board").cards();
        let ids = cards.iter().filter(|card| slide.position(card).is_some());
        let ids: HashSet<_> = ids.map(|card| card.id.clone()).collect();
        let by = (slide.dx, slide.dy);
        // On the first ones, nobody could see the copies.
        if by != (0, 0)
            && let Some(copies) = root.pages.canvas.change(|board| board.duplicate(&ids, by))
        {
            super::controls::choose_copies(root, &copies, &drag.id);
        }
        return;
    }
    let positions: BTreeMap<_, _> = super::board(root)
        .expect("a move has a board")
        .cards()
        .iter()
        .filter_map(|card| slide.position(card).map(|at| (card.id.clone(), at)))
        .collect();
    let state = &mut root.pages.canvas;
    if state.change(|board| board.move_cards(&positions)).is_some()
        && !super::at_revision(root, drag.revision)
    {
        root.pages.canvas.compact(super::Compact::Move);
    }
}

#[derive(Clone, Copy)]
struct Grip {
    revision: Revision,
    index: usize,
    start: Point<Pixels>,
    axes: Axes,
}

/// The edges that move: -1 is the left or the top one, 1 the right or the bottom one. A corner
/// moves two.
type Axes = (i32, i32);

/// The other edges stay where they are.
fn resized(card: &Card, axes: Axes, dx: i32, dy: i32) -> Frame {
    let change = |at: i32, old: i32, axis: i32, by: i32, min: i32| {
        let new = old
            .saturating_add(by.saturating_mul(axis))
            .max(old.min(min));
        let at = if axis < 0 {
            at.saturating_add(old - new)
        } else {
            at
        };
        (at, new)
    };
    let (x, width) = change(card.x, card.width, axes.0, dx, 120);
    let (y, height) = change(card.y, card.height, axes.1, dy, 60);
    Frame {
        x,
        y,
        width,
        height,
    }
}

/// The selected cards that this card is one of, or the card alone, each changed by as much.
fn all_resized(
    tab: &super::Tab,
    id: &str,
    axes: Axes,
    (dx, dy): (i32, i32),
) -> BTreeMap<String, Frame> {
    let ids = tab.with_selected(id);
    let cards = tab.board.cards().iter();
    cards
        .filter(|card| ids.contains(&card.id))
        .map(|card| (card.id.clone(), resized(card, axes, dx, dy)))
        .collect()
}

/// What a press of a resize handle reaches.
enum Takes {
    Resize,
    Arrow(arrows::Seen),
    /// The card or the group name that the handle lies over.
    Below,
}

impl Takes {
    fn cursor(&self, resize: gpui::CursorStyle) -> Option<gpui::CursorStyle> {
        match self {
            Takes::Resize => Some(resize),
            Takes::Arrow(_) => Some(gpui::CursorStyle::PointingHand),
            Takes::Below => None,
        }
    }
}

impl Grip {
    /// The card of this handle, how far its edges move, and the lines that they snap to.
    fn moved<'a>(
        &self,
        root: &'a SplatRoot,
        mouse: Point<Pixels>,
        snaps: bool,
    ) -> Option<(&'a Card, (i32, i32), Vec<Frame>)> {
        let tab = root.pages.canvas.tab()?;
        if tab.board.revision() != self.revision {
            return None;
        }
        let card = tab.board.cards().get(self.index)?;
        let moved = mouse - self.start;
        // A click of the handle changes nothing.
        if moved.magnitude() <= gpui::DRAG_THRESHOLD {
            return Some((card, (0, 0), Vec::new()));
        }
        let by = moved.map(|v| (f32::from(v) / tab.view.scale()).round() as i32);
        let mut by = (by.x, by.y);
        let mut guides = Vec::new();
        if snaps {
            let near = neighbours(root, card, |other| tab.moves_with(&card.id, &other.id));
            let axis = |down| if down { self.axes.1 } else { self.axes.0 };
            let frame = |by: (i32, i32)| resized(card, self.axes, by.0, by.1);
            let edge = |by, down| near.edge(frame(by), down, axis(down));
            // A snap must not make the card so small that its edge is no longer where it is drawn.
            let snapped = |by: (i32, i32), down| {
                let more = near.snap(edge(by, down), down);
                let to = match down {
                    true => (by.0, by.1.saturating_add(more)),
                    false => (by.0.saturating_add(more), by.1),
                };
                edge(to, down).map_or(by, |_| to)
            };
            by = snapped(snapped(by, false), true);
            let frame = frame(by);
            for down in [false, true] {
                let edge = near.edge(frame, down, axis(down));
                guides.extend(edge.and_then(|edge| near.guide(frame, down, edge)));
            }
        }
        Some((card, by, guides))
    }

    /// What takes a press of the handle at this place of the window. The cards are those in view.
    fn takes(
        &self,
        root: &SplatRoot,
        (cards, arrows): (&[Card], &arrows::Visible),
        mouse: Point<Pixels>,
        window: &Window,
    ) -> Takes {
        let Some(tab) = root.pages.canvas.tab() else {
            return Takes::Below;
        };
        let at = tab.view.point(mouse);
        // Another card and the name of another group keep their press.
        if let Some(layout) = &tab.view.layout
            && let Some(own) = tab.board.cards().get(self.index)
            && let on = (|card: &Card| !card.is_group() && layout.rect(card).contains(&at))
            // A card covers what lies under it.
            && !on(own)
            && let other = (|card: &Card| card.id != own.id)
            && (cards.iter().any(|card| other(card) && on(card))
                || group_named_at(cards, layout, at, window).is_some_and(other))
        {
            return Takes::Below;
        }
        // An arrow that leaves the card keeps its own target.
        let edge = self.axes.0 == 0 || self.axes.1 == 0;
        let arrow = edge.then(|| arrows.pressed(at, self.revision)).flatten();
        arrow.map_or(Takes::Resize, Takes::Arrow)
    }

    /// The part of an edge or a corner that takes the drag.
    fn handle(
        self,
        root: &SplatRoot,
        at: Bounds<Pixels>,
        title: &str,
        (cards, arrows): (&Rc<Vec<Card>>, &Rc<arrows::Visible>),
        window: &Window,
        cx: &Context<SplatRoot>,
    ) -> Div {
        use gpui::CursorStyle::*;
        let (style, name) = match self.axes {
            (-1, 0) => (ResizeLeftRight, "Resize the left of"),
            (_, 0) => (ResizeLeftRight, "Resize the width of"),
            (0, -1) => (ResizeUpDown, "Resize the top of"),
            (0, _) => (ResizeUpDown, "Resize the height of"),
            (-1, -1) => (ResizeUpLeftDownRight, "Resize the top left of"),
            (1, -1) => (ResizeUpRightDownLeft, "Resize the top right of"),
            (-1, _) => (ResizeUpRightDownLeft, "Resize the bottom left of"),
            _ => (ResizeUpLeftDownRight, "Resize"),
        };
        let mouse = window.mouse_position();
        // GPUI rounds the handle to whole pixels, so it can take the pointer just outside.
        let near = at.dilate(px(1.));
        let tab = root.pages.canvas.tab();
        let over = tab.is_some_and(|tab| near.contains(&tab.view.point(mouse)));
        // The cursor shows what a press does. Without one here, that of the part below shows.
        let cursor = match over {
            true => self
                .takes(root, (cards, arrows), mouse, window)
                .cursor(style),
            false => Some(style),
        };
        let seen = (cards.clone(), arrows.clone());
        let (of_press, of_move) = (seen.clone(), seen);
        let moved = cx.listener(move |root, event: &gpui::MouseMoveEvent, window, cx| {
            if self
                .takes(root, (&of_move.0, &of_move.1), event.position, window)
                .cursor(style)
                != cursor
            {
                cx.notify();
            }
        });
        let press = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
            match self.takes(root, (&of_press.0, &of_press.1), event.position, window) {
                Takes::Below => return,
                Takes::Arrow(arrow) => return arrow.act(root, arrows::Action::press(event), cx),
                Takes::Resize => {}
            }
            let start = event.position;
            let state = root.pages.canvas.viewport();
            state.hand.set(Some(Hand::Resize(Grip { start, ..self })));
            cx.stop_propagation();
            cx.notify();
        });
        let handle = kit::placed(kit::h_flex(), at)
            .items_center()
            .justify_center()
            // Another button and the wheel reach what is under the handle.
            .when_some(cursor, |handle, cursor| handle.cursor(cursor))
            .on_mouse_move(moved)
            .on_mouse_down(MouseButton::Left, press);
        kit::target(handle, format!("{name} {title}"))
    }
}

/// The four edges and the four corners of a card or a group. They lie outside its frame, so that its
/// title and its words stay clear.
fn grips(
    root: &SplatRoot,
    layout: &geometry::Layout,
    card: &Card,
    seen: (&Rc<Vec<Card>>, &Rc<arrows::Visible>),
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<([Div; 4], [Div; 4])> {
    if !root.pages.canvas.free() {
        return None;
    }
    let index = super::board(root)?.card_index(&card.id)?;
    let rect = layout.rect(card);
    let target = theme::MIN_TARGET;
    let span = |axis: i32, from: Pixels, to: Pixels| {
        // The edge of a small frame goes past it, and the corners go with it.
        let more = ((target - (to - from - XS * 2.)) / 2.).max(px(0.));
        let (from, to) = (from + XS - more, to - XS + more);
        match axis {
            -1 => (from - target, from),
            0 => (from, to),
            _ => (to, to + target),
        }
    };
    let title = super::title(root, &card.id);
    let handle = |axes: Axes| {
        let (left, right) = span(axes.0, rect.left(), rect.right());
        let (top, bottom) = span(axes.1, rect.top(), rect.bottom());
        let at = Bounds::from_corners(point(left, top), point(right, bottom));
        let grip = Grip {
            revision: layout.revision,
            index,
            start: Point::default(),
            axes,
        };
        (grip.handle(root, at, &title, seen, window, cx), at.origin)
    };
    let edges = [(0, -1), (0, 1), (-1, 0), (1, 0)].map(|axes| handle(axes).0);
    let corners = [
        ((-1, -1), rect.origin),
        ((1, -1), rect.top_right()),
        ((-1, 1), rect.bottom_left()),
        ((1, 1), rect.bottom_right()),
    ];
    let corners = corners.map(|(axes, corner)| {
        let (handle, origin) = handle(axes);
        let mark = Bounds::new(corner - origin - point(XS, XS), gpui::size(S, S));
        handle.child(
            kit::placed(div(), mark)
                .bg(colors().raised)
                .border(theme::FOCUS_WIDTH)
                .border_color(colors().accent),
        )
    });
    Some((edges, corners))
}

key_table::actions! {
    CardKey, CARD_KEYS {
        Menu [Chord::Shift("f10"), Chord::Plain("menu")] => "Show card actions",
        Remove [Chord::Plain("delete")] => "Remove the selected cards from the canvas",
        Move [Chord::Arrows] => "Move the selected cards",
        Resize [Chord::CtrlShift("left"), Chord::CtrlShift("right"), Chord::CtrlShift("up"), Chord::CtrlShift("down")] => "Resize the selected cards",
        Far [Chord::ShiftArrows] => "Move the card five steps",
        Neighbour [Chord::CtrlAltArrows] => "Go to the next card in that direction",
        Duplicate [Chord::Ctrl("d")] => "Duplicate the selected cards. A note has one card on each canvas",
        Arrow [Chord::Plain("a")] => "Draw an arrow to another card",
    }
}

/// Keys that the board, an arrow or the text of a card reads by itself.
const fn also(chords: &'static [Chord], words: &'static str) -> kit::KeyRow<()> {
    kit::KeyRow::new((), chords, words)
}

const TITLE_KEYS: &[kit::KeyRow<()>] = &[
    also(
        &[Chord::Plain("enter")],
        "Edit the note, open a short card in World or reconnect a missing note",
    ),
    also(&[Chord::Plain("tab")], "Go into long text to scroll it"),
    also(
        &[Chord::Plain("escape")],
        "Go back to the title, or cancel a move",
    ),
];
const ARROW_KEYS: &[kit::KeyRow<()>] = &[
    also(&[Chord::Plain("space")], "Select the arrow"),
    also(&[Chord::Plain("enter")], "Edit its label"),
    also(&[Chord::Plain("delete")], "Remove the selected arrow"),
];
const BOARD_KEYS: &[kit::KeyRow<()>] = &[
    also(
        &[
            Chord::Click(kit::Held::Shift),
            Chord::Click(kit::Held::Ctrl),
        ],
        "Select several cards. Shift+drag does the same",
    ),
    also(&[Chord::Ctrl("a")], "Select all cards"),
    also(
        &[Chord::Ctrl("c"), Chord::Ctrl("x")],
        "Copy or cut the selected cards, or the group that has the keyboard with its cards",
    ),
    also(
        &[Chord::Ctrl("v")],
        "Paste the cards at the pointer. Other text makes a text card",
    ),
    also(
        &[Chord::Shift("f10")],
        "Show Add text, Add note here and Add group here",
    ),
    also(&[Chord::Ctrl("+")], "Zoom in"),
    also(&[Chord::Ctrl("-")], "Zoom out"),
    also(&[Chord::Ctrl("0")], "Go back to 100%"),
    also(&[Chord::Shift("1")], "Fit the board"),
    also(&[Chord::Shift("2")], "Fit the selected cards or the group"),
];

pub(crate) fn key_sections() -> [key_table::Section; 3] {
    let title = "the card title has the keyboard";
    let mut card = key_table::Section::in_mode("On a canvas card", title, CARD_KEYS);
    TITLE_KEYS.iter().for_each(|row| card.push(row));
    let arrow = "an arrow has the keyboard";
    let board = "the board has the keyboard";
    [
        card,
        key_table::Section::in_mode("On a canvas arrow", arrow, ARROW_KEYS),
        key_table::Section::in_mode("On the canvas", board, BOARD_KEYS)
            .orders(&[Chord::Ctrl("+"), Chord::Ctrl("-"), Chord::Ctrl("0")])
            .note(
                "Type to start a text card. Enter on a group edits its name, the arrow keys move it with its cards, Ctrl+Shift+arrows resize its frame and Delete removes only the frame. Drag empty space, or drag anywhere with the middle button, to pan. Ctrl+wheel or a pinch zooms. While you drag a card, hold Ctrl to stop it snapping to the others, Shift to keep it on one axis, or Alt to leave it there and drop a copy.",
            ),
    ]
}

pub(super) fn zoom(root: &mut SplatRoot, act: Zoom, at: Option<Point<Pixels>>, window: &Window) {
    if let Some(tab) = root.pages.canvas.tab_mut() {
        tab.view.zoom(act, at, &tab.board, window);
    }
}

fn takes_keys(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.pages.canvas.free() && !root.modal_open(window, cx) && !cx.has_active_drag()
}

/// Only the board itself takes a letter as the first text of a new card.
pub(super) fn takes_text(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    super::board_focus(root).is_some_and(|board| board.is_focused(window))
        && takes_keys(root, window, cx)
        && !kit::field::typing(window)
}

/// Copy, cut and paste, also while a control beside the board has the keyboard.
pub(super) fn clipboard_key(
    root: &mut SplatRoot,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let key = &event.keystroke;
    let is = |chord: Chord| chord.is(&key.key, key.modifiers, key.modifiers.secondary(cx));
    let (copy, cut, paste) = (
        is(Chord::Ctrl("c")),
        is(Chord::Ctrl("x")),
        is(Chord::Ctrl("v")),
    );
    let free = takes_keys(root, window, cx) && !kit::field::typing(window);
    if !(copy || cut || paste) || !free {
        return false;
    }
    if !key_table::once(event, window, cx) {
        return true;
    }
    let Some(tab) = root.pages.canvas.tab_mut() else {
        return false;
    };
    if !paste {
        let id = tab
            .view
            .group(window, cx)
            .or(tab.selected())
            .map(str::to_owned);
        if let Some(id) = &id {
            super::controls::copy_cards(root, id, cut, cx);
        }
        return id.is_some();
    }
    let words = match copied(cx) {
        None => return false,
        Some(Copied::Words(words)) => words,
        Some(Copied::Cards(clip)) => {
            let over = tab.view.scroll.bounds().contains(&window.mouse_position());
            let at = tab.view.point(window.mouse_position());
            let layout = tab.view.layout.as_ref().filter(|_| over);
            let at = layout.map(|layout| layout.position(at));
            super::controls::paste_cards(root, &clip, at);
            return true;
        }
    };
    let height = super::text::height(window, CARD_WIDTH, &words);
    let site = tab.suggest((CARD_WIDTH, height.max(CARD_HEIGHT)), Default::default());
    root.pages.canvas.type_text(site, words, window);
    true
}

/// The board shows and the keyboard is not in words, so the zoom keys are the board's.
pub(crate) fn takes_zoom_keys(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    super::shown(root)
        && super::board(root).is_some()
        && !kit::field::typing(window)
        && !root.modal_open(window, cx)
}

/// Shift+1 fits the board and Shift+2 the selected cards or the group that has the keyboard. Some
/// layouts call these keys `!` and `@`.
fn fits(root: &SplatRoot, key: &gpui::Keystroke, window: &Window, cx: &gpui::App) -> Option<Zoom> {
    let held = key.modifiers;
    if held.control || held.secondary(cx) || held.alt {
        return None;
    }
    match key.key.as_str() {
        "!" => Some(Zoom::Fit),
        "1" if held.shift => Some(Zoom::Fit),
        "@" => chosen_part(root, window, cx),
        "2" if held.shift => chosen_part(root, window, cx),
        _ => None,
    }
}

fn chosen_part(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Option<Zoom> {
    let tab = root.pages.canvas.tab()?;
    let group = tab.view.group(window, cx);
    let group = group.and_then(|id| tab.board.card(id));
    let part = geometry::Part::of(group).or_else(|| {
        let cards = tab.board.cards().iter();
        geometry::Part::of(cards.filter(|card| super::chosen(root, &card.id)))
    });
    part.map(Zoom::Part)
}

pub(crate) fn zoom_key(
    root: &mut SplatRoot,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let key = &event.keystroke;
    let held = key.modifiers;
    if !takes_zoom_keys(root, window, cx)
        || (cx.has_active_drag() && root.pages.canvas.viewport().pull().is_none())
    {
        return;
    }
    let ctrl = held.control || held.secondary(cx);
    let fit = fits(root, key, window, cx);
    let act = match key.key.as_str() {
        _ if let Some(fit) = fit => fit,
        _ if !ctrl || held.alt => return,
        "0" => Zoom::Actual,
        "=" | "+" => Zoom::By(1.25),
        "-" => Zoom::By(0.8),
        _ => return,
    };
    zoom(root, act, Some(window.mouse_position()), window);
    cx.stop_propagation();
    cx.notify();
}

/// Each press and key in the window, before anything takes it. True if the canvas has the press: the
/// second one of a quick pair does not also take the word in the editor that the first one opened.
pub(crate) fn note_input(root: &mut SplatRoot, press: Option<&gpui::MouseDownEvent>) -> bool {
    let writes = writes(root);
    let Some(tab) = root.pages.canvas.tab_mut() else {
        return false;
    };
    let clicked = tab.view.clicked.take();
    tab.view.before = clicked.filter(|_| press.is_some());
    writes && tab.view.before.is_some() && press.is_some_and(|press| press.click_count == 2)
}

/// The selected card is open in an editor.
fn writes(root: &SplatRoot) -> bool {
    root.pages.canvas.editor().is_some() || matches!(root.pages.canvas.mode, Mode::Text(_))
}

/// Ctrl and Shift change where a drag lands, also while the pointer is still. The keyboard can be
/// outside the board during a drag.
pub(crate) fn drag_modifiers(
    root: &mut SplatRoot,
    _: &gpui::ModifiersChangedEvent,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(tab) = root.pages.canvas.tab() else {
        return;
    };
    if tab.view.motion.is_some() || matches!(tab.view.hand.get(), Some(Hand::Resize(_))) {
        cx.notify();
    }
}

fn card_key(event: &gpui::KeyDownEvent, cx: &gpui::App) -> Option<CardKey> {
    let (key, held) = (&event.keystroke.key, event.keystroke.modifiers);
    key_table::find(CARD_KEYS, key, held, held.secondary(cx))
}

fn card_key_down(
    root: &mut SplatRoot,
    drag: &Drag,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let (id, key) = (drag.id.as_str(), event.keystroke.key.as_str());
    if key == "escape" && root.pages.canvas.viewport().cancel_nudge() {
        return true;
    }
    if key == "enter" && !event.keystroke.modifiers.modified() {
        let state = &mut root.pages.canvas;
        let group = (state.tab().and_then(|tab| tab.board.card(id))).is_some_and(Card::is_group);
        if group && matches!(state.mode, Mode::Browse) {
            state.open_group(id);
            return true;
        }
    }
    let action = card_key(event, cx).filter(|action| !matches!(action, CardKey::Menu));
    let Some(action) = action else { return false };
    // A menu opens over the card that has the keyboard. The card stays still behind it.
    let moves = matches!(action, CardKey::Move | CardKey::Far | CardKey::Resize);
    if moves && kit::menu::any_open(window, cx) {
        return false;
    }
    let card = super::board(root).and_then(|board| board.card(id));
    // A group is never selected. These keys act on it when it has the keyboard.
    let group = card.is_some_and(Card::is_group)
        && matches!(
            action,
            CardKey::Move | CardKey::Far | CardKey::Resize | CardKey::Remove
        );
    if !matches!(action, CardKey::Neighbour) && !group && card.is_none_or(Card::is_group) {
        return false;
    }
    let busy = super::connect_mode(root) || cx.has_active_drag();
    let steps = match action {
        _ if busy => return true,
        // Tab only moves focus. Selecting here would move the card to the end of the tab order.
        _ if !group && !super::chosen(root, id) && !matches!(action, CardKey::Neighbour) => {
            return true;
        }
        CardKey::Arrow if !root.pages.canvas.free() || kit::field::typing(window) => {
            return true;
        }
        CardKey::Arrow | CardKey::Duplicate if !key_table::once(event, window, cx) => return true,
        CardKey::Arrow => {
            super::controls::draw_arrow(root, id, true, window, cx);
            return true;
        }
        CardKey::Duplicate => {
            super::controls::duplicate(root, id, drag.revision);
            return true;
        }
        CardKey::Remove => {
            if !group || !event.is_held {
                super::controls::remove(root, id, drag.revision);
            }
            return true;
        }
        CardKey::Menu | CardKey::Neighbour => {
            let next = super::board(root).and_then(|board| neighbour(board, id, key));
            if let Some(next) = next {
                super::go_to(root, &next);
            }
            return true;
        }
        CardKey::Move | CardKey::Resize => 1,
        CardKey::Far => 5,
    };
    let step = f32::from(theme::L) as i32 * steps;
    let (dx, dy) = match key {
        "left" => (-step, 0),
        "right" => (step, 0),
        "up" => (0, -step),
        _ => (0, step),
    };
    let card = super::board(root).and_then(|board| board.card(id));
    if action == CardKey::Resize {
        if !event.is_held
            && let Some(tab) = root.pages.canvas.tab()
            && tab.board.revision() == drag.revision
        {
            let sizes = all_resized(tab, id, (1, 1), (dx, dy));
            root.pages.canvas.change(|board| board.resize(&sizes));
        }
        return true;
    }
    let start = card.map(|card| (card.x, card.y));
    let (Some(start), Some(title), true) = (
        start,
        window.focused(cx),
        super::at_revision(root, drag.revision),
    ) else {
        return true;
    };
    if matches!(root.pages.canvas.mode, Mode::Search(..)) {
        root.pages.canvas.reset();
    }
    let state = root.pages.canvas.viewport();
    let moving = state.motion.as_ref().filter(|motion| motion.drag.id == id);
    let (x, y) = match moving.map(|motion| &motion.via) {
        Some(Via::Keys(_, _, to)) => *to,
        _ if event.is_held => return true,
        _ => start,
    };
    let to = (x.saturating_add(dx), y.saturating_add(dy));
    state.motion = Some(Motion {
        drag: drag.clone(),
        via: Via::Keys(title, key.to_owned(), to),
    });
    true
}

fn card_keys(
    key: Drag,
    focus: &gpui::FocusHandle,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    let focus = focus.clone();
    cx.listener(move |root, event, window, cx| {
        // A link or reading area inside the card owns its own keys.
        if focus.is_focused(window) && card_key_down(root, &key, event, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    })
}

fn key_release(
    root: &mut SplatRoot,
    event: &gpui::KeyUpEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let released = root.pages.canvas.viewport().motion.take_if(|motion| {
        matches!(&motion.via, Via::Keys(title, key, _) if event.keystroke.key == *key && title.is_focused(window))
    });
    if let Some(Motion {
        drag,
        via: Via::Keys(.., to),
    }) = released
    {
        place(root, &drag, to, false);
        cx.notify();
    }
}

/// The room of a card that its title and its edges take.
pub(super) fn card_frame() -> Pixels {
    (XS + theme::FOCUS_WIDTH) * 2. + Density::Read.control() + XS
}

/// A card with less room for its words opens in World instead of in place.
pub(super) fn least_words() -> Pixels {
    Type::Prose.line_px() * 4.
}

fn named(part: &str, id: &str) -> ElementId {
    ElementId::Name(format!("canvas-{part}-{id}").into())
}

struct Drawn<'a> {
    card: &'a Card,
    rect: Bounds<Pixels>,
    title: String,
    note: Option<usize>,
    chosen: bool,
    editing: bool,
    compact: bool,
}

impl Drawn<'_> {
    fn narrow(&self) -> bool {
        self.rect.size.width < px(160.)
    }

    fn inset(&self) -> Pixels {
        let inset = if self.narrow() { XS } else { S };
        inset.min(((self.rect.size.width - geometry::minimum()) / 2.).max(px(0.)))
    }
}

/// Where a drawn card has its words.
enum Words {
    Note(kit::markdown::CardHits),
    Text(kit::markdown::SourceProbe),
}

impl Words {
    /// The byte of the source under a point.
    fn at(&self, point: Point<Pixels>) -> Option<usize> {
        match self {
            Self::Note(hits) => Some(hits.at(point)),
            Self::Text(probe) => probe.caret(point),
        }
    }

    /// Whether the click was on a control in the words, such as a link.
    fn took_press(&self) -> bool {
        matches!(self, Self::Text(probe) if probe.took_press())
    }
}

fn card_click(
    root: &SplatRoot,
    drawn: &Drawn<'_>,
    words: Option<Words>,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let click = drawn.card.id.clone();
    let text = matches!(drawn.card.content, Content::Text(_));
    let editable = drawn.card.editable();
    let open_note = super::Subject::current(root, &click).filter(|_| drawn.compact);
    cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
        let enter = matches!(event, gpui::ClickEvent::Keyboard(key)
            if matches!(key.button, gpui::KeyboardButton::Enter));
        let mouse = matches!(event, gpui::ClickEvent::Mouse(_));
        // A link in the words has its own action. The click selects the card, and does not edit it.
        let taken = mouse && words.as_ref().is_some_and(Words::took_press);
        let before = root.pages.canvas.viewport().before.take();
        let again = before.as_ref() == Some(&click) && super::selected_alone(root, &click);
        // The system counts two quick clicks also when a key came between them.
        let edits = enter || !taken && again && (words.is_some() || event.click_count() > 1);
        let edits = edits && editable;
        if super::connect_mode(root) {
            press_card(root, &click, window, cx);
        } else if keeps_selection(event, cx) {
            toggle(root, &click);
        } else if !edits {
            root.pages.canvas.select(Some(click.clone()));
        } else if text {
            let at = words.as_ref().filter(|_| !enter);
            let at = at.and_then(|words| words.at(event.position()));
            root.pages.canvas.open_text(&click, at);
        } else if let Some(owner) = &open_note {
            owner.open(root, window, cx);
        } else if super::resolved(root, &click).is_some() {
            let at = words.as_ref().and_then(|words| words.at(event.position()));
            super::edit_card(root, &click, at);
        } else {
            super::reconnect(root, &click);
        }
        // A slow second click opens the editor. `note_input` drops a quick third press after it.
        let counts = mouse && !taken && (!edits || event.click_count() < 2);
        let first = counts && super::chosen(root, &click);
        root.pages.canvas.viewport().clicked = first.then(|| click.clone());
        cx.stop_propagation();
        cx.notify();
    })
}

/// The focus of a card. It takes the keyboard when an act asked for this card.
fn handle_focus(
    root: &mut SplatRoot,
    card: &Card,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::FocusHandle {
    let focus = kit::focus::own_stop(&named("header", &card.id), window, cx);
    let asked = |at: &mut Focus| matches!(at, Focus::Card(id) if *id == card.id);
    let state = root.pages.canvas.viewport();
    if state.keyboard.take_if(asked).is_some() {
        window.focus(&focus, cx);
    }
    if card.is_group() {
        state.groups.push((card.id.clone(), focus.downgrade()));
    }
    focus
}

fn header(
    root: &mut SplatRoot,
    drawn: &Drawn<'_>,
    layout: &geometry::Layout,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (id, title) = (&drawn.card.id, &drawn.title);
    let revision = layout.revision;
    let c = colors();
    let focus = handle_focus(root, drawn.card, window, cx);
    let connecting = super::connect_mode(root);
    let state = root.pages.canvas.viewport();
    let moving = state.motion.as_ref().filter(|motion| motion.drag.id == *id);
    let still = moving.is_some() || state.quiet.as_ref() == Some(id);
    let track = moving
        .and_then(Motion::title)
        .cloned()
        .map(|title| kit::on_prepaint(move |bounds, _, _| title.set(bounds)));
    let owner = super::Subject::current(root, id);
    let copied = root.pages.canvas.copied.as_ref();
    let copied = copied.and_then(kit::Copied::owner);
    let grip = match copied.is_some_and(|copied| Some(copied) == owner.as_ref()) {
        _ if connecting => icons::NEXT,
        true => icons::OK,
        false => icons::DRAG,
    };
    let words = match connecting && drawn.chosen {
        true => format!("Arrow from {title}"),
        false => title.clone(),
    };
    let pressed = focus.clone();
    let press = cx.listener(move |_, _: &gpui::MouseDownEvent, window, cx| {
        window.focus(&pressed, cx);
    });
    let click = card_click(root, drawn, None, cx);
    let hover = cx.listener(|root, hovered: &bool, _, cx| {
        if !hovered && root.pages.canvas.viewport().quiet.take().is_some() {
            cx.notify();
        }
    });
    let small = drawn.narrow();
    let ty = if small { Type::Small } else { Type::Strong };
    let line = match still {
        true => kit::text::still_line(ty, c.text, words),
        false => kit::text::one_line(ty, c.text, words),
    };
    let handle = kit::h_flex()
        .id(named("header", id))
        .flex_1()
        .min_w_0()
        .relative()
        .gap(XS)
        .h(Density::Read
            .control()
            .min(drawn.rect.size.height - theme::FOCUS_WIDTH * 2.))
        .rounded(theme::RADIUS_CONTROL)
        .hover(|style| style.bg(c.hover))
        .cursor_pointer()
        .when(small, |handle| {
            // Fit the ring in the card inset before taking space from the title.
            let ring = theme::FOCUS_WIDTH;
            handle.mx(-ring.min(drawn.inset())).px(ring)
        })
        .children((!small).then(|| kit::icon(grip, Type::Body, c.muted)))
        .child(line.min_w_0().flex_1())
        .on_mouse_down(MouseButton::Left, press)
        .on_click(click)
        .on_key_down(card_keys(Drag::of(layout, drawn.card), &focus, cx))
        .children(track)
        .on_hover(hover);
    let handle = if connecting {
        handle.with_tooltip(format!("Draw arrow to {title}"))
    } else {
        handle
    };
    let name = super::controls::spoken_name(root, drawn.card, window);
    let name = name.as_deref().unwrap_or(title);
    let handle = kit::named_target(handle, gpui::Role::Button, format!("Card {name}"));
    let mut handle = kit::focus::tab_stop(handle, &focus, kit::focus::Ring::Border, window, cx);
    if drawn.editing && !connecting {
        handle = draggable(handle, drawn.card, layout, cx);
    }
    let bar = kit::h_flex().w_full().flex_none().gap(XS).child(handle);
    if connecting || small || drawn.note.is_none() {
        return bar.into_any_element();
    }
    let actions = note_actions(root, drawn, revision, cx);
    bar.id(named("actions", id))
        .on_click(|_, _, cx| cx.stop_propagation())
        .children(actions.into_iter().map(|(_, button)| button))
        .into_any_element()
}

/// Every note action has a menu entry. A roomy card also shows its shortcut.
fn note_actions(
    root: &SplatRoot,
    drawn: &Drawn<'_>,
    revision: Revision,
    cx: &Context<SplatRoot>,
) -> Vec<(kit::MenuItem, AnyElement)> {
    let (id, title) = (&drawn.card.id, &drawn.title);
    let Some(owner) = super::Subject::current(root, id) else {
        let click = || {
            let card = id.clone();
            seen(cx, revision, move |root| super::reconnect(root, &card))
        };
        let button = kit::Button::secondary(named("reconnect", id), "Reconnect")
            .density(Density::Read)
            .on_click(click());
        return vec![(
            kit::MenuItem::new("Reconnect").on_click(click()),
            button.into_any_element(),
        )];
    };
    let mut actions = Vec::new();
    if drawn.editing {
        let click = || kit::clicked(cx, super::cancel);
        let button = kit::Button::quiet(named("done", id), "Done")
            .density(Density::Read)
            .on_click(click());
        actions.push((
            kit::MenuItem::new("Done").on_click(click()),
            button.into_any_element(),
        ));
    }
    let click = || {
        let owner = owner.clone();
        cx.listener(move |root, _, window, cx| owner.open(root, window, cx))
    };
    let name = format!("Open {title} in World");
    let button = kit::IconButton::new(named("open", id), icons::OPEN_OUT, name.clone())
        .hint(format!("{name}. Alt+Left returns to the canvas."))
        .on_click(click());
    let open = kit::MenuItem::new("Open in World")
        .icon(icons::OPEN_OUT)
        .on_click(click());
    let open = if drawn.compact {
        open.key("Enter")
    } else {
        open
    };
    actions.push((open, button.into_any_element()));
    if super::beside_draft(root)
        && let Some(session) = root.app.sessions.gv_selected_note()
    {
        let click = || super::actions::insert_link(root, id, cx);
        let name = format!("Insert link to {title}");
        let button = kit::IconButton::new(named("insert", id), icons::LINK, name)
            .hint(format!(
                "Insert {title} in {}",
                root.app.sessions.distinct_label(session)
            ))
            .on_click(click());
        let insert = kit::MenuItem::new("Insert link")
            .icon(icons::LINK)
            .on_click(click());
        actions.push((insert, button.into_any_element()));
    }
    actions
}

/// A click with Shift or Ctrl changes the selection card by card.
fn keeps_selection(event: &gpui::ClickEvent, cx: &gpui::App) -> bool {
    let held = event.modifiers();
    held.shift || held.secondary(cx)
}

fn toggle(root: &mut SplatRoot, id: &str) {
    let mut ids = super::selection(root)
        .map(super::Selection::members)
        .unwrap_or_default();
    if !ids.remove(id) {
        ids.insert(id.to_owned());
    }
    root.pages.canvas.mark(ids, Some(id));
}

fn draggable(
    frame: Stateful<Div>,
    card: &Card,
    layout: &geometry::Layout,
    cx: &Context<SplatRoot>,
) -> Stateful<Div> {
    let at = layout.rect(card).origin;
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, _, _| {
        let state = root.pages.canvas.viewport();
        state.grab = Some(state.point(event.position) - at);
    });
    kit::drag::in_place(
        frame.on_mouse_down(MouseButton::Left, press).cursor_grab(),
        Drag::of(layout, card),
        cx.listener(|root, drag, window, cx| begin(root, drag, None, window, cx)),
    )
}

fn begin(
    root: &mut SplatRoot,
    drag: &Drag,
    pulled: Option<Pulled>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let card = super::board(root).and_then(|board| board.card(&drag.id));
    let group = card.is_some_and(Card::is_group);
    let held = root.pages.canvas.viewport().grab.is_some();
    if pulled.is_none() && group && (window.modifiers().shift || !held) {
        // The name of a group is a part of the board. Shift draws a box there, and an arrow over it
        // takes the press. The drag starts after this call.
        return window.defer(cx, |window, cx| {
            cx.stop_active_drag(window);
        });
    }
    let revision = drag.revision;
    let timer = cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(25))
                .await;
            let step = |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
                if !cx.has_active_drag() || !super::at_revision(root, revision) {
                    return false;
                }
                root.pages
                    .canvas
                    .viewport()
                    .edge(window.mouse_position(), cx);
                true
            };
            if !this.update_in(cx, step).unwrap_or(false) {
                break;
            }
        }
    });
    root.pages.canvas.viewport().motion = Some(Motion {
        drag: drag.clone(),
        via: Via::Pointer {
            _scroll: timer,
            title: Default::default(),
            pulled,
        },
    });
}

fn press_card(root: &mut SplatRoot, id: &str, window: &mut Window, cx: &mut gpui::App) {
    if super::connect_mode(root) && super::selected(root) == Some(id) {
        kit::picker::open("canvas-cards", window, cx);
    } else {
        // The board takes the press before the window can close the list of targets.
        kit::menu::close_open_popup(window, cx);
        super::choose_card(root, id);
    }
}

/// A press that acts only on the layout that the DM saw.
fn seen(
    cx: &Context<SplatRoot>,
    revision: Revision,
    act: impl Fn(&mut SplatRoot) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root| {
        if super::at_revision(root, revision) {
            act(root);
        }
    })
}

/// The group whose name or border is at this point. A name goes before the border of another group,
/// as it does for a drag.
fn group_at<'a>(
    cards: &'a [Card],
    layout: &geometry::Layout,
    at: Point<Pixels>,
    window: &Window,
) -> Option<&'a Card> {
    let border = |card: &&Card| {
        let rect = layout.rect(card);
        card.is_group() && rect.contains(&at) && !rect.inset(S).contains(&at)
    };
    let named = group_named_at(cards, layout, at, window);
    named.or_else(|| cards.iter().rfind(border))
}

/// One row for each arrow that leaves this card or group. It opens the menu of the arrow.
fn arrow_rows(
    root: &mut SplatRoot,
    layout: &geometry::Layout,
    id: &str,
    cx: &Context<SplatRoot>,
) -> Vec<kit::MenuItem> {
    let Some(tab) = root.pages.canvas.tab() else {
        return Vec::new();
    };
    let revision = layout.revision;
    let rows = layout.outgoing(&tab.board, id).enumerate();
    let rows = rows.map(|(row, (index, edge))| {
        let (_, to) = edge.direction();
        let mut words = super::controls::card_name(root, to);
        if !edge.label.is_empty() {
            words = format!("{words} · {}", edge.label);
        }
        let words = match tab.arrow_number(&root.app, edge) {
            None => format!("Arrow to {words}…"),
            Some(count) => format!("Arrow {count} to {words}…"),
        };
        let item = arrows::menu_item(arrows::Seen { revision, index }, edge, words, cx);
        if row == 0 { item.rule_before() } else { item }
    });
    rows.collect()
}

fn group_menu(
    menu: ElementId,
    palette: ElementId,
    card: &Card,
    arrows: Vec<kit::MenuItem>,
    revision: Revision,
    cx: &Context<SplatRoot>,
) -> kit::LayerMenu {
    let (named, gone) = (card.id.clone(), card.id.clone());
    let rename = kit::MenuItem::new("Rename group…").key("Enter");
    let rename = rename.on_click(seen(cx, revision, move |root| {
        root.pages.canvas.open_group(&named);
    }));
    let color = kit::MenuItem::new("Group colour…").on_click(move |_, window, cx| {
        kit::menu::open_popup(palette.clone(), window, cx);
    });
    let remove = kit::MenuItem::new("Remove group").detail("Keep its cards");
    let remove = remove.key("Delete");
    let remove = remove.removal().rule_before();
    let remove = remove.on_click(seen(cx, revision, move |root| {
        super::controls::remove(root, &gone, revision);
    }));
    let layer = kit::LayerMenu::new(menu);
    let part = geometry::Part::of([card]).map(Zoom::Part);
    let fit = fit_item("Fit group", cx, move |_, _, _| part);
    let [copy, cut] = super::controls::clip_items(&card.id, "group", revision, cx);
    let layer = layer.item(rename).item(color).item(fit);
    let layer = layer.item(copy.rule_before()).item(cut);
    let layer = arrows.into_iter().fold(layer, kit::LayerMenu::item);
    layer.item(remove)
}

/// The type of a group's name, and its room at the sides.
fn group_caption(scale: f32) -> (Type, Pixels) {
    match scale < 1. {
        true => (Type::Small, XS),
        false => (Type::Strong, S),
    }
}

/// The place of a group's name on the board.
fn group_name(card: &Card, layout: &geometry::Layout, window: &Window) -> Option<Bounds<Pixels>> {
    let Content::Group { label, .. } = &card.content else {
        return None;
    };
    let (ty, inset) = group_caption(layout.scale);
    let rect = layout.rect(card);
    let width = kit::measure::width(window, ty, label) + inset * 2.;
    let name = gpui::size(width.min(rect.size.width), ty.line_px() + XS * 2.);
    (!label.is_empty()).then(|| Bounds::new(rect.origin, name))
}

/// The group whose name is at this point of the board.
fn group_named_at<'a>(
    cards: &'a [Card],
    layout: &geometry::Layout,
    at: Point<Pixels>,
    window: &Window,
) -> Option<&'a Card> {
    cards.iter().rfind(|card| {
        // Only a group under the point has its name measured.
        card.is_group()
            && layout.rect(card).contains(&at)
            && group_name(card, layout, window).is_some_and(|name| name.contains(&at))
    })
}

/// The six colours and none. `now` has the tick. Without it, the cards have different colours.
fn colors_menu<C>(
    menu: ElementId,
    now: Option<Option<&str>>,
    choose: impl Fn(Option<&'static str>) -> C,
) -> kit::LayerMenu
where
    C: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    let mut layer = kit::LayerMenu::new(menu);
    let choices = crate::canvas::COLORS.map(|(code, name, _)| (Some(code), name));
    for (code, name) in [(None, "No colour")].into_iter().chain(choices) {
        let item = kit::MenuItem::new(name).checked(now == Some(code));
        layer = layer.item(item.on_click(choose(code)));
    }
    layer
}

fn align_menu(
    root: &SplatRoot,
    menu: ElementId,
    id: &str,
    revision: Revision,
    cx: &Context<SplatRoot>,
) -> kit::LayerMenu {
    let two = super::selection(root).is_some_and(super::Selection::pair);
    let items = align::Align::ALL.map(|(align, name)| {
        let id = id.to_owned();
        let click = seen(cx, revision, move |root| {
            let chosen = super::group(root, &id);
            root.pages.canvas.change(|board| {
                let cards = board.cards().iter();
                let cards = cards.filter(|card| chosen.contains(&card.id)).collect();
                board.move_cards(&align.places(cards))
            });
        });
        let few = align.spaces() && two;
        let item = kit::MenuItem::new(name).on_click(click);
        let item = item.blocked(few.then_some("Select three or more cards."));
        match align {
            align::Align::Top | align::Align::Across => item.rule_before(),
            _ => item,
        }
    });
    let layer = kit::LayerMenu::new(menu);
    items.into_iter().fold(layer, kit::LayerMenu::item)
}

fn fit_item(
    name: &'static str,
    cx: &Context<SplatRoot>,
    part: impl Fn(&SplatRoot, &Window, &gpui::App) -> Option<Zoom> + 'static,
) -> kit::MenuItem {
    let item = kit::MenuItem::new(name).key("Shift+2");
    item.on_click(cx.listener(move |root, _, window, cx| {
        if let Some(part) = part(root, window, cx) {
            zoom(root, part, None, window);
        }
        cx.notify();
    }))
}

fn duplicate_item(id: &str, revision: Revision, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let id = id.to_owned();
    let item = kit::MenuItem::new("Duplicate").key("Ctrl+D");
    item.on_click(kit::clicked(cx, move |root| {
        super::controls::duplicate(root, &id, revision);
    }))
}

fn open_card_menu(
    root: &mut SplatRoot,
    id: &str,
    at: Point<Pixels>,
    menu: ElementId,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(tab) = root.pages.canvas.tab_mut() else {
        return;
    };
    let ids = tab.with_selected(id);
    let mut colors = ids.iter().filter_map(|id| Some(&tab.board.card(id)?.color));
    let color = colors
        .next()
        .filter(|first| colors.all(|other| other == *first));
    tab.view.several = Several {
        color: color.cloned(),
        blocked: tab.board.duplicate_blocked(&ids),
    };
    tab.view.menu_at = at;
    kit::menu::open_popup(menu, window, cx);
}

fn with_menu(
    root: &mut SplatRoot,
    frame: Stateful<Div>,
    drawn: &Drawn<'_>,
    layout: &geometry::Layout,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Stateful<Div> {
    let id = &drawn.card.id;
    let menu = named(&format!("menu-{:?}", layout.revision), id);
    let palette = named(&format!("colour-{:?}", layout.revision), id);
    let rect = drawn.rect;
    let group = drawn.card.is_group();
    let (pointer, keys) = (menu.clone(), menu.clone());
    let (target, card) = (id.clone(), id.clone());
    let focus = kit::focus::own_stop(&named("header", id), window, cx);
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        let state = root.pages.canvas.viewport();
        let at = state.point(event.position);
        if group {
            // Another group can have its name or its border here.
            let tab = root.pages.canvas.tab();
            let hit = tab.zip(tab.and_then(|tab| tab.view.layout.as_ref()));
            let hit = hit.and_then(|(tab, layout)| group_at(tab.board.cards(), layout, at, window));
            if hit.is_none_or(|card| card.id != target) {
                return;
            }
        }
        // A pending placement owns the pan that Escape must reverse.
        if matches!(root.pages.canvas.mode, Mode::Browse) && !super::chosen(root, &target) && !group
        {
            super::choose_card(root, &target);
        }
        window.focus(&focus, cx);
        open_card_menu(root, &target, at - rect.origin, pointer.clone(), window, cx);
        cx.stop_propagation();
    });
    let key = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        if matches!(card_key(event, cx), Some(CardKey::Menu)) {
            let at = point(S, Density::Read.control() + XS);
            open_card_menu(root, &card, at, keys.clone(), window, cx);
            cx.stop_propagation();
        }
    });
    let frame = frame
        .on_mouse_down(MouseButton::Right, press)
        .on_key_down(key);
    let revision = layout.revision;
    if kit::menu::is_open(&palette, window, cx) {
        let color = root.pages.canvas.viewport().several.color.clone();
        let color = color.as_ref().map(Option::as_deref);
        let layer = colors_menu(palette, color, |code| {
            let id = id.clone();
            seen(cx, revision, move |root| {
                let chosen = super::group(root, &id);
                let state = &mut root.pages.canvas;
                state.change(|board| board.set_color(&chosen, code));
            })
        });
        return frame.child(layer.at(root.pages.canvas.viewport().menu_at));
    }
    let align = named(&format!("align-{:?}", layout.revision), id);
    if kit::menu::is_open(&align, window, cx) {
        let layer = align_menu(root, align, id, revision, cx);
        return frame.child(layer.at(root.pages.canvas.viewport().menu_at));
    }
    let open = kit::menu::is_open(&menu, window, cx).then(|| {
        let at = root.pages.canvas.viewport().menu_at;
        if group {
            let arrows = arrow_rows(root, layout, id, cx);
            return group_menu(menu, palette, drawn.card, arrows, revision, cx).at(at);
        }
        let color = kit::MenuItem::new("Card colour…").on_click(move |_, window, cx| {
            kit::menu::open_popup(palette.clone(), window, cx);
        });
        // With several cards selected, each action is one for all of them.
        if super::selection(root).is_some_and(|s| s.contains(id) && !s.single()) {
            let blocked = root.pages.canvas.viewport().several.blocked;
            let fit = fit_item("Fit these cards", cx, chosen_part);
            let line_up = kit::MenuItem::new("Align…").on_click(move |_, window, cx| {
                kit::menu::open_popup(align.clone(), window, cx);
            });
            let copy = duplicate_item(id, revision, cx).blocked(blocked);
            let actions = vec![copy, color, line_up, fit];
            let links = std::iter::empty();
            return super::controls::card_menu(
                root, menu, drawn.card, revision, actions, links, cx,
            )
            .at(at);
        }
        let mut actions: Vec<kit::MenuItem> = if drawn.card.note() {
            note_actions(root, drawn, revision, cx)
                .into_iter()
                .map(|(item, _)| item)
                .collect()
        } else if !drawn.card.editable() {
            vec![duplicate_item(id, revision, cx)]
        } else {
            let card = id.clone();
            let source = id.clone();
            vec![
                kit::MenuItem::new("Edit text").key("Enter").on_click(seen(
                    cx,
                    revision,
                    move |root| root.pages.canvas.open_text(&card, None),
                )),
                kit::MenuItem::new("Make a World note…").on_click(seen(
                    cx,
                    revision,
                    move |root| root.pages.canvas.make_note(&source),
                )),
                duplicate_item(id, revision, cx),
            ]
        };
        let scroll = &root.pages.canvas.tab().unwrap().view.scroll;
        let view = Bounds::new(Point::default() - scroll.offset(), layout.room);
        let r = layout.rect(drawn.card);
        let (_, side) = [
            (r.left() - view.left(), Side::Left),
            (r.top() - view.top(), Side::Top),
            (view.bottom() - r.bottom(), Side::Bottom),
            (view.right() - r.right(), Side::Right),
        ]
        .into_iter()
        .max_by_key(|(room, _)| *room)
        .unwrap();
        let pull = Pull {
            source: Drag::of(layout, drawn.card),
            side,
        };
        let from = pull.clone();
        let text = kit::MenuItem::new("Add linked text");
        let text = text.on_click(cx.listener(move |root, _, window, cx| {
            match from.check(root) {
                Ok(()) => {
                    let site = from.site(root, None);
                    let state = &mut root.pages.canvas;
                    state.link_text(site, from.start(), String::new(), window);
                }
                Err(why) => super::error(root, why),
            }
            cx.notify();
        }));
        let note = kit::MenuItem::new("Add linked note…").on_click(kit::clicked(cx, move |root| {
            if let Err(why) = pull.check(root) {
                return super::error(root, why);
            }
            pull.search(root, None);
        }));
        if !drawn.compact && !drawn.editing && drawn.note.is_some() {
            let card = id.clone();
            actions.insert(
                0,
                kit::MenuItem::new("Edit note").key("Enter").on_click(seen(
                    cx,
                    revision,
                    move |root| super::edit_card(root, &card, None),
                )),
            );
        }
        let draw = super::controls::arrow_button(super::board(root).unwrap(), id, cx);
        let arrow = kit::MenuItem::from(draw).key("A");
        actions.extend([arrow, color]);
        let arrows = arrow_rows(root, layout, id, cx);
        super::controls::card_menu(
            root,
            menu,
            drawn.card,
            revision,
            actions,
            [text, note].into_iter().chain(arrows),
            cx,
        )
        .at(at)
    });
    frame.children(open)
}

fn imported(
    root: &mut SplatRoot,
    frame: Stateful<Div>,
    card: &Card,
    probe: &kit::markdown::SourceProbe,
    layout: &geometry::Layout,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Stateful<Div> {
    let id = &card.id;
    let choosing = super::connect_mode(root);
    let size = layout.rect(card).size;
    let narrow = size.width < geometry::minimum() + S * 2.;
    let image = |file: &str| {
        let index = root.app.lookup.index()?;
        let found = index.image(file);
        let crate::world::ImageFound::Found(path) = found else {
            return None;
        };
        // Markdown allows a unique suffix. JSON Canvas names a file from the campaign root.
        let (_, folder) = root.pages.canvas.owner.as_ref()?;
        if path.strip_prefix(folder).ok()? != std::path::Path::new(file) {
            return None;
        }
        let path = path.to_owned();
        // The first click selects the card. The picture of the selected card opens at full size.
        if card.is_group() {
            let picture = kit::markdown::picture(path, gpui::ObjectFit::Contain);
            return Some(picture.into_any_element());
        }
        let opens = !choosing && super::selected_alone(root, id);
        let (image, name) = (named("image", id), file.to_owned());
        Some(kit::markdown::framed_image(image, path, name, opens).into_any_element())
    };
    let frame = match &card.content {
        Content::Group { label, background } => {
            let mut group = frame.bg(colors().well.alpha(0.3));
            if let Some(preview) = background.as_deref().and_then(image) {
                group = group.child(div().absolute().inset_0().child(preview));
            }
            let (ty, inset) = group_caption(layout.scale);
            let caption = kit::text::one_line(ty, colors().text, label.clone()).px(inset);
            let caption = caption.when(ty == Type::Strong, |name| name.py(XS));
            // The name is the handle of the group.
            let caption = caption.self_start().max_w_full().id(named("name", id));
            let caption = match choosing || label.is_empty() {
                true => caption,
                false => draggable(caption, card, layout, cx),
            };
            group.child(caption)
        }
        Content::Image => match image(&card.file) {
            Some(preview) => frame.child(preview),
            None => frame.p(S).child(kit::secondary_text(format!(
                "Image not found: {}",
                card.file
            ))),
        },
        Content::Link(url) if !choosing && splat_content_ui::note_editor::web_link(url) => {
            let (url, to) = (url.clone(), id.clone());
            let link = kit::Link::new(named("url", id), url.clone());
            let link = link.on_click(cx.listener(move |root, event, _, cx| {
                if keeps_selection(event, cx) {
                    toggle(root, &to);
                } else {
                    root.pages.canvas.select(Some(to.clone()));
                    cx.open_url(&url);
                }
                cx.stop_propagation();
                cx.notify();
            }));
            if narrow || size.height < Type::Body.line_px() * 2. + S * 2. {
                frame
                    // The ring of the link takes this room. It holds its own at the right.
                    .pl(XS)
                    .justify_center()
                    .child(link.cut().small().hint(card.caption().to_owned()))
            } else {
                frame.p(S).child(link.wrap())
            }
        }
        Content::Text(text) if !narrow && size.height >= geometry::minimum() + S * 2. => {
            // Markdown can give a link the keyboard when it can scroll the link into view.
            let scroll = root.pages.canvas.viewport().reading(id, None);
            let page = kit::Markdown::new(named("words", id), text.clone());
            let page = page.read_note().compact().full_width();
            let page = page.dragged_by_host().ends_flush().source_probe(probe);
            // While an arrow waits for its target, a press on a link chooses this card.
            let to = id.clone();
            let press = cx.listener(
                move |root, _: &crate::markdown_view::LinkTarget, window, cx| {
                    press_card(root, &to, window, cx);
                    cx.notify();
                },
            );
            let words = div().w_full().child(match choosing {
                true => page.on_target(press),
                false => page.jump_in(&scroll),
            });
            #[cfg(test)]
            let words = kit::target(words, format!("Canvas text {id}"));
            // Give even the tallest note heading one whole line before reserving padding.
            let inside = size.height - theme::FOCUS_WIDTH * 2.;
            let inset = ((inside - Type::Display.line_px()) / 2.).min(S);
            frame.px(S).py(inset).child(
                kit::scroll_column(named("text", id), words)
                    .tracked(&scroll)
                    .reading(),
            )
        }
        _ => frame.px(XS).justify_center().child(kit::text::one_line(
            Type::Small,
            colors().text,
            card.caption().to_owned(),
        )),
    };
    let focus = handle_focus(root, card, window, cx);
    let frame = frame.on_key_down(card_keys(Drag::of(layout, card), &focus, cx));
    let name = super::controls::spoken_name(root, card, window);
    let name = name.as_deref().unwrap_or_else(|| card.caption());
    let frame = if choosing {
        let to = id.clone();
        let press = cx.listener(move |root, _, window, cx| {
            press_card(root, &to, window, cx);
            cx.notify();
        });
        let frame = frame.cursor_pointer().on_click(press);
        kit::named_target(frame, gpui::Role::Button, format!("Show card {name}"))
    } else {
        // Keep the links in a card as separate stops inside the group.
        frame
            .role(gpui::Role::Group)
            .aria_label(format!("Canvas item {name}"))
    };
    let frame = kit::focus::tab_stop(frame, &focus, kit::focus::Ring::Edge, window, cx);
    kit::target(frame, format!("Canvas item {}", card.caption()))
}

fn render_card(
    root: &mut SplatRoot,
    card: &Card,
    layout: &geometry::Layout,
    reveal: bool,
    endpoint: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = &card.id;
    let mut drawn = Drawn {
        card,
        rect: layout.rect(card),
        title: super::title(root, id),
        note: super::resolved(root, id),
        chosen: super::chosen(root, id),
        editing: super::editing(root, id),
        compact: false,
    };
    let connecting = super::connect_mode(root);
    if drawn.editing {
        let scroll = &root.pages.canvas.viewport().scroll;
        let view = Bounds::new(Point::default() - scroll.offset(), layout.room);
        drawn.rect = layout.editor(card, view);
    }
    let rect = drawn.rect;
    let c = colors();
    let tint = card.color().map(theme::color);
    let mut frame = kit::placed(kit::v_flex(), rect)
        .id(named("card", id))
        .children(
            (!connecting && super::selected(root) == Some(id))
                .then(|| kit::layer::keep_clear(super::controls::CARDS)),
        )
        .overflow_hidden()
        .gap(XS)
        .bg(c.raised)
        .rounded(theme::RADIUS_LAYER)
        .border(theme::FOCUS_WIDTH)
        .when(endpoint && !drawn.chosen, |frame| frame.border_dashed())
        .border_color(if drawn.chosen || endpoint {
            c.accent
        } else {
            tint.unwrap_or(c.hairline)
        });
    let stripe = tint.map(|tint| div().absolute().left_0().top_0().bottom_0().w(XS).bg(tint));
    if !card.is_group() {
        frame = frame.occlude();
    }
    let shown = || kit::reveal::reveal(kit::reveal::Align::Least);
    if !connecting && !card.is_group() && !drawn.editing {
        frame = draggable(frame, card, layout, cx);
    }
    if !card.note() {
        if !connecting {
            frame = with_menu(root, frame, &drawn, layout, window, cx);
        }
        let probe = kit::markdown::SourceProbe::default();
        if !card.is_group() && !connecting {
            let words = card.editable().then(|| Words::Text(probe.clone()));
            frame = frame.on_click(card_click(root, &drawn, words, cx));
        }
        return imported(
            root,
            frame.children(reveal.then(shown)),
            card,
            &probe,
            layout,
            window,
            cx,
        )
        .children(stripe)
        .into_any_element();
    }
    frame = frame.children(stripe);
    let kind = super::note::card_type(&root.app, card);
    let (fields, above) = super::properties::render(root, id, kind.clone(), drawn.chosen, cx);
    let width = rect.size.width - (S + theme::FOCUS_WIDTH) * 2.;
    let height = rect.size.height - card_frame() - above;
    drawn.compact = drawn.narrow() || height < least_words();
    if drawn.compact && drawn.editing {
        super::cancel(root);
        drawn.editing = false;
    }
    if !connecting {
        frame = with_menu(root, frame, &drawn, layout, window, cx);
    }
    if drawn.chosen {
        let group = kit::focus::own_handle(&named("card", id), window, cx);
        frame = kit::focus::tab_stop(frame, &group, kit::focus::Ring::None, window, cx);
    }
    let header = header(root, &drawn, layout, window, cx);
    if drawn.compact || !drawn.editing && !connecting {
        frame = frame.on_click(card_click(root, &drawn, None, cx));
    }
    if drawn.compact {
        let inset = drawn.inset();
        frame = frame.px(inset).child(header);
        let mut room = rect.size.height - theme::FOCUS_WIDTH * 2. - Density::Read.control() - XS;
        let status = match drawn.note {
            Some(_) => kind,
            None => Some("Missing note".to_owned()),
        };
        if let Some(name) = status
            && room >= Type::Small.line_px()
        {
            frame = frame.child(kit::secondary_text(name).truncate());
            room -= Type::Small.line_px() + XS;
        }
        let width = rect.size.width - (inset + theme::FOCUS_WIDTH) * 2.;
        if let Some(at) = drawn.note
            && width >= geometry::minimum()
            && room >= Type::Prose.line_px()
        {
            frame = frame.child(super::note::preview(root, at, (width, room), None, window));
        }
        let frame = frame.children(reveal.then(shown));
        return kit::target(frame, format!("Canvas card {}", drawn.title)).into_any_element();
    }
    frame = frame.px(S).py(XS).child(header);
    let body = if let Some(at) = drawn.note {
        frame = frame.children(fields);
        let mut hits = kit::markdown::CardHits::default();
        let body = super::note::render(root, id, at, (width, height), &mut hits, window, cx);
        if drawn.editing {
            body.into_any_element()
        } else {
            let click = card_click(root, &drawn, Some(Words::Note(hits)), cx);
            // The card under the pointer lays out all its words for the wheel.
            let hover = cx.listener(|_, _: &bool, _, cx| cx.notify());
            let body = body.id(named("preview", id)).cursor_grab();
            let body = body.on_hover(hover).on_click(click);
            kit::target(body, format!("Edit {}", drawn.title)).into_any_element()
        }
    } else {
        let path = kit::text::path_line(Type::Small, colors().muted, card.file.clone());
        let actions = note_actions(root, &drawn, layout.revision, cx);
        kit::v_flex()
            .flex_1()
            .min_h_0()
            .gap(XS)
            .child(kit::secondary_text("Check the note path"))
            .child(path)
            .child(
                div()
                    .id(named("repair", id))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .children(actions.into_iter().map(|(_, button)| button)),
            )
            .into_any_element()
    };
    frame = frame.child(body);
    if connecting {
        let target = id.clone();
        let cover = div().id(named("target", id)).absolute().inset_0();
        let cover = cover
            .occlude()
            .cursor_pointer()
            .hover(|style| style.border(theme::FOCUS_WIDTH).border_color(c.accent))
            .on_click(cx.listener(move |root, _, window, cx| {
                press_card(root, &target, window, cx);
                cx.notify();
            }));
        frame = frame.child(cover);
    }
    let frame = frame.children(reveal.then(shown));
    #[cfg(test)]
    let frame = kit::target(frame, format!("Canvas card {}", drawn.title));
    frame.into_any_element()
}

const ADD_MENU: &str = "canvas-add-here";

enum Copied {
    Cards(Box<Clip>),
    Words(String),
}

/// Copied cards have their JSON beside the words. Other apps give JSON Canvas as words.
fn copied(cx: &gpui::App) -> Option<Copied> {
    let item = cx.read_from_clipboard()?;
    let cards = item.metadata().and_then(|cards| Clip::read(cards));
    let words = item.text().unwrap_or_default();
    match cards.or_else(|| Clip::read(&words)) {
        Some(clip) => Some(Copied::Cards(clip.into())),
        None => (!words.is_empty()).then_some(Copied::Words(words)),
    }
}

fn background(
    root: &SplatRoot,
    window: &Window,
    hand: Rc<Cell<Option<Hand>>>,
    layout: Rc<geometry::Layout>,
    arrows: Rc<arrows::Visible>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let revision = layout.revision;
    let on_line = move |root: &mut SplatRoot, at| {
        if !matches!(root.pages.canvas.mode, Mode::Browse) {
            return None;
        }
        arrows.pressed(root.pages.canvas.viewport().point(at), revision)
    };
    let menu = kit::menu::is_open(&ADD_MENU.into(), window, cx).then(|| {
        let here = root.pages.canvas.tab().unwrap().view.menu_at;
        let at = layout.position(here);
        let site = move || Site { at, pan: None };
        let text =
            kit::MenuItem::new("Add text").on_click(cx.listener(move |root, _, window, cx| {
                root.pages.canvas.add_text(site(), String::new(), window);
                cx.notify();
            }));
        let note = kit::MenuItem::new("Add note here…").on_click(seen(cx, revision, move |root| {
            let site = site();
            super::search(root, Placement::Add { site, from: None });
        }));
        let group =
            kit::MenuItem::new("Add group here…").on_click(seen(cx, revision, move |root| {
                // Room for the name and two cards side by side.
                let mut frame = Frame {
                    x: at.0,
                    y: at.1,
                    width: CARD_WIDTH * 2 + GAP * 3,
                    height: CARD_HEIGHT + GAP * 3,
                };
                // A card in the frame would go with the group, so a new group has none.
                if let Some(tab) = root.pages.canvas.tab()
                    && tab
                        .board
                        .cards()
                        .iter()
                        .any(|card| frame.holds(card.frame()))
                {
                    (frame.x, frame.y) =
                        tab.view
                            .vacancy(&tab.board, None, (frame.width, frame.height));
                }
                super::controls::add_group(root, |board| board.add_group(frame, frame));
            }));
        let paste = kit::MenuItem::new("Paste")
            .key("Ctrl+V")
            .on_click(cx.listener(move |root, _, window, cx| {
                if !super::at_revision(root, revision) {
                    return;
                }
                match copied(cx) {
                    Some(Copied::Cards(clip)) => {
                        super::controls::paste_cards(root, &clip, Some(at));
                    }
                    Some(Copied::Words(words)) => {
                        root.pages.canvas.add_text(site(), words, window);
                    }
                    None => super::error(root, "Copy some text or cards first.".into()),
                }
                cx.notify();
            }));
        let fit = kit::MenuItem::new("Fit")
            .key("Shift+1")
            .on_click(cx.listener(|root, _, window, cx| {
                zoom(root, Zoom::Fit, None, window);
                cx.notify();
            }));
        kit::LayerMenu::new(ADD_MENU.into())
            .item(text)
            .item(note)
            .item(group)
            .item(paste)
            .item(fit)
            .at(here)
    });
    let right = on_line.clone();
    let context = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        if let Some(arrow) = right(root, event.position) {
            arrow.act(root, arrows::Action::Menu(Some(event.position)), cx);
        } else if matches!(root.pages.canvas.mode, Mode::Browse) {
            let state = root.pages.canvas.viewport();
            state.menu_at = state.point(event.position);
            kit::menu::open_popup(ADD_MENU, window, cx);
            cx.stop_propagation();
        }
    });
    let press_line = on_line.clone();
    let start = hand.clone();
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        if let Some(arrow) = press_line(root, event.position) {
            // The name of a group under the arrow had the press first.
            root.pages.canvas.viewport().grab = None;
            return arrow.act(root, arrows::Action::press(event), cx);
        }
        // The name of a group takes the press for a drag of the group.
        let canvas = &root.pages.canvas;
        if matches!(canvas.mode, Mode::Browse)
            && !event.modifiers.shift
            && let Some(tab) = canvas.tab()
            && let Some(layout) = &tab.view.layout
            && group_named_at(
                tab.board.cards(),
                layout,
                tab.view.point(event.position),
                window,
            )
            .is_some()
        {
            return;
        }
        start.set(Some(
            if event.modifiers.shift && matches!(root.pages.canvas.mode, Mode::Browse) {
                Hand::Box(event.position)
            } else {
                Hand::pan(event)
            },
        ));
        if matches!(
            root.pages.canvas.mode,
            Mode::Form(_) | Mode::Label | Mode::Text(_)
        ) {
            super::cancel(root);
            root.pages.canvas.viewport().hold_place();
            cx.notify();
        }
    });
    let add = cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
        if matches!(event, gpui::ClickEvent::Mouse(click) if (click.up.position - click.down.position).magnitude() > gpui::DRAG_THRESHOLD) {
            return;
        }
        if super::connect_mode(root) {
            super::cancel(root);
            cx.notify();
            return;
        }
        // The press already chose the arrow. A line without a label still
        // has this background under the release.
        if on_line(root, event.position()).is_some() {
            return;
        }
        let current = super::at_revision(root, layout.revision);
        let state = &mut root.pages.canvas;
        let free = matches!(state.mode, Mode::Browse) || state.adding();
        let point = state.viewport().point(window.mouse_position());
        if event.click_count() == 2
            && current
            && matches!(state.mode, Mode::Browse)
            && let Some(tab) = state.tab()
            && let Some(group) = group_named_at(tab.board.cards(), &layout, point, window)
        {
            let group = group.id.clone();
            state.open_group(&group);
            cx.notify();
        } else if event.click_count() == 2 && free && current {
            let from = match &state.mode {
                Mode::Search(placement) => placement.pull().cloned(),
                _ => None,
            };
            let mut site = Site { at: layout.position(point), pan: None };
            if state.adding() {
                super::search(root, Placement::Add { site, from });
            } else {
                // A card on another one would hide it.
                if let Some(tab) = state.tab_mut()
                    && let Some(id) = super::covered(&tab.board, site.at, CARD_HEIGHT)
                        .find(|card| !card.is_group())
                        .map(|card| card.id.clone())
                {
                    let size = (CARD_WIDTH, CARD_HEIGHT);
                    site = tab.view.suggest(&tab.board, Some(&id), size, Point::default());
                }
                state.add_text(site, String::new(), window);
            }
            cx.notify();
        } else if matches!(state.mode, Mode::Browse) && !keeps_selection(event, cx) {
            state.select(None);
            // The name or the border of a group gives it the keyboard, and shows its handles.
            let cards = state.tab().map_or(&[][..], |tab| tab.board.cards());
            let group = group_at(cards, &layout, point, window).filter(|_| current);
            if let Some(group) = group.map(|card| card.id.clone()) {
                state.viewport().resume(&group);
            }
            cx.notify();
        }
    });
    let moved = cx.listener(|root, event: &gpui::MouseMoveEvent, _, cx| {
        let state = root.pages.canvas.viewport();
        if let Some(Hand::Pan(pan)) = state.hand.get() {
            state.hand.set(Some(Hand::Pan(pan.to(event.position))));
            state.pan(event.position - pan.last);
        }
        cx.notify();
    });
    // The middle button pans over a card too. A click of it on a link still opens Lookup.
    let grab = cx.listener(|root, event: &gpui::MouseDownEvent, window, cx| {
        let free = root.pages.canvas.free() || super::connect_mode(root);
        let free = free
            && !cx.has_active_drag()
            && !kit::menu::any_open(window, cx)
            && !root.modal_open(window, cx);
        let state = root.pages.canvas.viewport();
        if free && state.scroll.bounds().contains(&event.position) {
            state.hand.set(Some(Hand::pan(event)));
        }
    });
    let release = cx.listener(|root, event: &gpui::MouseUpEvent, window, cx| {
        let Some(tab) = root.pages.canvas.tab() else {
            return;
        };
        let start = match tab.view.hand.take() {
            Some(Hand::Box(start)) => start,
            Some(Hand::Pan(pan)) => {
                if pan.to(event.position).moved && pan.button == MouseButton::Middle {
                    cx.stop_propagation();
                }
                return;
            }
            Some(Hand::Resize(grip)) => {
                if tab.view.scroll.bounds().contains(&event.position) {
                    if let Some((card, by, _)) = grip.moved(root, event.position, snaps(window, cx))
                    {
                        let sizes = all_resized(tab, &card.id, grip.axes, by);
                        root.pages.canvas.change(|board| board.resize(&sizes));
                    } else {
                        super::error(
                            root,
                            "The canvas changed on disk. Resize the card again.".into(),
                        );
                    }
                }
                cx.notify();
                return;
            }
            _ => return,
        };
        let Some(layout) = &tab.view.layout else {
            return;
        };
        let region = tab.view.box_at(start, event.position);
        let cards = tab
            .board
            .cards()
            .iter()
            .filter(|card| layout.rect(card).intersects(&region));
        let mut ids: HashSet<_> = cards.map(|card| card.id.clone()).collect();
        ids.extend(
            super::selection(root)
                .into_iter()
                .flat_map(super::Selection::members),
        );
        let selected = super::selected(root).map(str::to_owned);
        root.pages.canvas.mark(ids, selected.as_deref());
        cx.notify();
    });
    div()
        .id("canvas-background")
        .children(menu)
        .on_mouse_down(MouseButton::Right, context)
        .absolute()
        .inset_0()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, press)
        .on_click(add)
        .child(kit::on_paint(move |_, window, _| {
            let (down, moves, up) = (hand.clone(), hand.clone(), hand.clone());
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
                let middle = event.button == MouseButton::Middle;
                if phase.capture() && middle && down.get().is_none() {
                    grab(event, window, cx);
                }
            });
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                let Some(held) = moves.get().filter(|_| phase.capture()) else {
                    return;
                };
                if event.pressed_button != Some(held.button()) || cx.has_active_drag() {
                    moves.set(None);
                } else {
                    moved(event, window, cx);
                }
            });
            window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                if phase.capture() && up.get().is_some_and(|hand| hand.button() == event.button) {
                    release(event, window, cx);
                }
            });
            window.on_mouse_event(move |_: &gpui::MouseExitEvent, _, _, _| hand.set(None));
        }))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = root.app.page;
    let state = root.pages.canvas.viewport();
    let changed_page = state.host.replace(page).is_some_and(|last| last != page);
    let (scroll, gesture) = (state.scroll.clone(), state.gesture.clone());
    let hand = state.hand.clone();
    let mut request = state.reveal.take();
    state.motion.take_if(|motion| match &motion.via {
        Via::Keys(title, ..) => !title.is_focused(window),
        Via::Pointer { .. } => !cx.has_active_drag(),
    });
    let pulling = state.pull().map(|(drag, pulled)| (drag.clone(), pulled));
    let moving = state.motion.as_ref().filter(|_| pulling.is_none());
    let moving = moving.map(|motion| {
        let to = match motion.via {
            Via::Keys(.., to) => Some(to),
            Via::Pointer { .. } => None,
        };
        (motion.drag.clone(), to)
    });
    let mut guides = Vec::new();
    let moving = moving.and_then(|(drag, to)| {
        if let Some(to) = to {
            return Some((drag, to));
        }
        let (to, lines) = landing(root, &drag, window, cx)?;
        guides = lines;
        Some((drag, to))
    });
    let proposal = root.pages.canvas.proposal();
    let Some(tab) = root.pages.canvas.tab_mut() else {
        return div().into_any_element();
    };
    if changed_page && request.is_none() {
        request = tab.selected().map(|id| Reveal::Jump(id.to_owned()));
    }
    let room = scroll.bounds().size;
    let previous = &tab.view.layout;
    if previous
        .as_ref()
        .is_none_or(|layout| layout.revision != tab.board.revision() || layout.room != room)
    {
        tab.view.layout = Some(Rc::new(geometry::Layout::new(
            &tab.board,
            previous.as_deref(),
            room,
            &scroll,
        )));
    }
    let view = || Bounds::new(Point::default() - scroll.offset(), room);
    // A pan or resize can hide an automatic proposal. Move the picker and its
    // destination together before drawing. A double-click keeps its file point.
    if let Some((at, by)) = proposal
        && room.width > S * 2.
        && room.height > S * 2.
        && tab
            .view
            .layout
            .as_ref()
            .is_some_and(|layout| !layout.picker(view(), Some(at)).1)
    {
        let next = tab.suggest(PICKER, by);
        if let Mode::Search(Placement::Add { site, .. }) = &mut root.pages.canvas.mode {
            *site = next;
        }
    }
    let view = view();
    let tab = root.pages.canvas.tab().expect("the open canvas");
    let board = &tab.board;
    let layout = tab.view.layout.clone().expect("the current layout");
    let reveal = match &request {
        Some(Reveal::Jump(id)) => Some(id),
        Some(Reveal::Added(id))
            if board
                .card(id)
                .is_some_and(|card| !layout.rect(card).intersects(&view)) =>
        {
            Some(id)
        }
        _ => None,
    };
    let front = reveal.map(String::as_str).or_else(|| super::selected(root));
    let moving = moving.filter(|(drag, _)| drag.revision == layout.revision);
    let front = moving.as_ref().map(|(drag, _)| drag.id.as_str()).or(front);
    let slide = moving
        .as_ref()
        .and_then(|(drag, to)| Slide::new(root, drag, *to));
    // The cards stay, and frames show where their copies land.
    let copied = slide.filter(|_| cx.has_active_drag() && copies(window));
    let slide = slide.filter(|_| copied.is_none());
    let cards = Rc::new(layout.visible(board, view, front, slide));
    let copied = copied.into_iter().flat_map(|slide| {
        let places = cards.iter().filter_map(move |card| {
            let (x, y) = slide.position(card)?;
            Some(Frame {
                x,
                y,
                ..card.frame()
            })
        });
        places.map(|frame| layout.frame(frame))
    });
    let copied: Vec<_> = copied.collect();
    let visible = arrows::visible(
        root,
        &layout,
        view,
        slide,
        &cards,
        tab.view.point(window.mouse_position()),
        window,
    );
    let pulling = pulling.filter(|(drag, _)| drag.revision == layout.revision);
    // The keyboard chooses the target from the list, not with the pointer.
    let listed = super::controls::lists_cards(window, cx);
    let at = tab.view.point(window.mouse_position());
    let over = pulling.as_ref().and_then(|(drag, _)| {
        let target = arrows::card_at(&layout, &cards, at, window)?;
        (drag.id != target.id && view.contains(&at)).then(|| layout.rect(target))
    });
    let source = pulling
        .as_ref()
        .map(|(drag, pulled)| (drag.id.as_str(), Some(*pulled)))
        .or_else(|| {
            super::selected(root)
                .filter(|_| super::connect_mode(root))
                .map(|id| (id, None))
        })
        .and_then(|(id, pulled)| {
            let from = layout.rect(board.card(id)?);
            Some(arrows::Preview::new(board, from, pulled, over, at))
        });
    let moved = pulling.as_ref().and_then(|(_, pulled)| match pulled {
        Pulled::Moved(end) => Some(end.index),
        Pulled::New(_) => None,
    });
    let marked = over.map(|rect| {
        kit::placed(div(), rect)
            .rounded(theme::RADIUS_LAYER)
            .border(theme::FOCUS_WIDTH)
            .border_color(colors().accent)
            .bg(colors().accent.alpha(0.1))
    });
    if !visible.lines.is_empty() || super::selected(root).is_some() {
        super::controls::index_cards(root);
    }
    let mut menu_open = false;
    let mut labels = Vec::new();
    let mut targets = BTreeMap::<String, Vec<AnyElement>>::new();
    if matches!(root.pages.canvas.mode, Mode::Browse) {
        for (index, line) in visible.lines.iter().enumerate() {
            let (from, _) = line.edge(super::board(root).unwrap()).direction();
            let from = from.to_owned();
            let (stop, label, open) = arrows::target(root, &visible, index, view, window, cx);
            menu_open |= open;
            targets.entry(from).or_default().push(stop);
            labels.extend(label.filter(|_| moved != Some(line.index())));
        }
    }
    let bar = if menu_open {
        None
    } else {
        arrows::bar(root, &visible.lines, &cards, &layout, view, window, cx)
    };
    let (bar, below) = match bar {
        Some(arrows::Bar::Floating(bar, rect)) => (Some((bar, rect)), None),
        Some(arrows::Bar::Below(bar)) => (None, Some(bar)),
        None => (None, None),
    };
    // The selected arrow has its rings first, then each card its dots. The rings of the arrow under
    // the pointer take what is left.
    let ends =
        |of, taken: &[_]| arrows::ends(root, &visible, layout.revision, view, (of, taken), cx);
    let (selected_ends, mut taken) = ends(true, &[]);
    let (handles, dots) = arrows::handles(
        root,
        &layout,
        &cards,
        bar.as_ref().map(|(_, r)| *r),
        (&visible, &taken),
        window,
        cx,
    );
    taken.extend(dots);
    let (hot_ends, _) = ends(false, &taken);
    let board = super::board(root).unwrap();
    let name = format!("Canvas {}", board.name());
    let empty = board.cards().is_empty() && matches!(root.pages.canvas.mode, Mode::Browse);
    let state = root.pages.canvas.viewport();
    let at = state.point(window.mouse_position());
    state.pointed = arrows::card_at(&layout, &cards, at, window)
        .filter(|_| view.contains(&at))
        .map(|card| card.id.clone());
    if room.width == Pixels::ZERO {
        state.reveal = request.clone();
    }
    let drawing = source.is_some();
    let preview = source.filter(|_| !listed);
    let preview = preview.map(|line| arrows::preview(line, at, view, window));
    let preview = preview.into_iter().flatten();
    let mut arrows = Some(arrows::paint(visible.clone(), drawing, moved));
    let start = "Type or double-click to add text, or choose Add note.";
    let selection = match hand.get() {
        Some(Hand::Box(start)) => vec![state.box_at(start, window.mouse_position())],
        Some(Hand::Resize(grip)) => {
            let tab = root.pages.canvas.tab();
            let mouse = window.mouse_position();
            let moved = tab.and_then(|_| grip.moved(root, mouse, snaps(window, cx)));
            let moved = moved.map(|(lead, by, lines)| {
                guides = lines;
                (lead, by)
            });
            // The other cards are out of view. They change on release.
            let all = moved.into_iter().flat_map(|(lead, (dx, dy))| {
                let others = tab.and_then(|tab| tab.selection_with(&lead.id));
                let seen = cards.iter().filter(move |card| {
                    card.id == lead.id || others.is_some_and(|others| others.contains(&card.id))
                });
                seen.map(move |card| resized(card, grip.axes, dx, dy))
            });
            all.map(|frame| layout.frame(frame)).collect()
        }
        _ => Vec::new(),
    }
    .into_iter()
    .chain(copied)
    .map(|rect| {
        let rect = kit::placed(div(), rect)
            .bg(colors().accent.alpha(0.12))
            .border(theme::HAIRLINE_WIDTH)
            .border_color(colors().accent);
        #[cfg(test)]
        let rect = kit::target(rect, "Selection preview");
        rect
    });
    // Leave room for the full offset when layout snaps the plane to pixels.
    let mut plane = div()
        .absolute()
        .top_0()
        .left_0()
        .right(-view.origin.x.ceil())
        .bottom(-view.origin.y.ceil())
        .min_w(layout.extent.width)
        .min_h(layout.extent.height)
        .child(background(
            root,
            window,
            hand,
            layout.clone(),
            visible.clone(),
            cx,
        ))
        .children(empty.then(|| {
            kit::placed(kit::v_flex(), view)
                .items_center()
                .justify_center()
                .p(theme::L)
                .child(kit::body_text(start))
        }));
    root.pages.canvas.viewport().groups.clear();
    for groups in [true, false] {
        if !groups {
            let group = root.pages.canvas.viewport().group(window, cx);
            let group = cards.iter().find(|card| Some(card.id.as_str()) == group);
            // A card in the group keeps its own targets.
            let grips =
                group.and_then(|card| grips(root, &layout, card, (&cards, &visible), window, cx));
            let grips = grips.map(|(edges, corners)| edges.into_iter().chain(corners));
            plane = plane.children(grips.into_iter().flatten());
            plane = plane.children(arrows.take());
        }
        for card in cards.iter().filter(|c| c.is_group() == groups) {
            if matches!(&root.pages.canvas.mode,Mode::Text(v) if v.card.id==card.id) {
                continue;
            }
            let reveal = reveal == Some(&card.id);
            let endpoint = visible.endpoint(root.pages.canvas.tab().unwrap(), &card.id);
            plane = plane
                .child(render_card(
                    root, card, &layout, reveal, endpoint, window, cx,
                ))
                .children(targets.remove(&card.id).into_iter().flatten());
        }
    }
    let card = super::selected(root).and_then(|id| cards.iter().find(|card| card.id == id));
    let grips = card.and_then(|card| grips(root, &layout, card, (&cards, &visible), window, cx));
    let (edges, corners) = grips.unzip();
    plane = plane
        .children(targets.into_values().flatten())
        .children(edges.into_iter().flatten())
        .children(handles)
        .children(labels)
        .children(selected_ends)
        .children(hot_ends)
        .children(marked)
        .children(preview)
        .children(corners.into_iter().flatten())
        .children(selection)
        .children(guides.into_iter().map(|line| {
            let line = kit::placed(div(), layout.line(line)).bg(colors().accent);
            kit::target(line, "Alignment line")
        }));
    let help = "Alt+wheel pans vertically. Alt+Shift+wheel pans horizontally.";
    let plane = kit::scroll::plane("canvas-scroll", &scroll, &gesture, true, help, S, plane);
    let scroll = scroll.clone();
    let settle = kit::on_paint(move |_, window, _| {
        let now = Bounds::new(Point::default() - scroll.offset(), scroll.bounds().size);
        if now != view {
            kit::refresh_next_frame(window);
        }
    });
    // Over the cards, so that a card can land on another one.
    let drop = div().id("canvas-drop").absolute().inset_0();
    let revision = layout.revision;
    let drop = kit::drag::target_with_feedback(
        drop,
        move |drag: &Drag, _| (drag.revision == revision).then_some(kit::drag::Mark::Into),
        cx.listener(|root, drag: &Drag, window, cx| {
            let Some((to, _)) = landing(root, drag, window, cx) else {
                return;
            };
            place(root, drag, to, copies(window));
            if super::chosen(root, &drag.id) {
                let state = root.pages.canvas.viewport();
                state.resume(&drag.id);
                state.quiet = state
                    .motion
                    .as_ref()
                    .and_then(Motion::title)
                    .filter(|title| title.get().contains(&window.mouse_position()))
                    .map(|_| drag.id.clone());
            }
            cx.notify();
        }),
    );
    let drop = arrows::landing(drop, layout.clone(), cards, super::connect_mode(root), cx);
    let notes = cx.has_active_drag().then(|| note_drop(layout.clone(), cx));
    let focus = kit::focus::own_handle(&"canvas-area".into(), window, cx);
    root.pages.canvas.board_focus = Some(focus.clone());
    kit::pane_step::home(focus.clone(), window, cx);
    let state = root.pages.canvas.viewport();
    match state.keyboard.take() {
        Some(Focus::Board | Focus::Arrow(_) | Focus::ArrowMenu(..)) => window.focus(&focus, cx),
        Some(Focus::Restored(id)) => {
            // The result may have gone. Judge visibility after this layout.
            let scroll = state.scroll.clone();
            let board = focus.clone();
            let title = kit::focus::own_stop(&named("header", &id), window, cx);
            let rect = super::board(root)
                .and_then(|board| board.card(&id))
                .map(|card| layout.rect(card));
            window.defer(cx, move |window, cx| {
                let visible = rect.is_some_and(|rect| State::visible(&scroll, rect));
                window.focus(if visible { &title } else { &board }, cx);
            });
        }
        pending => state.keyboard = pending,
    }
    let board_focus = focus.clone();
    // Listen before the plane and its nested scroll areas take the wheel.
    let pulling = pulling.is_some();
    let gesture =
        move |root: &mut SplatRoot, at, factor, window: &Window, cx: &mut Context<SplatRoot>| {
            if !root.modal_open(window, cx)
                && root.pages.canvas.viewport().scroll.bounds().contains(&at)
            {
                if !cx.has_active_drag() || pulling {
                    zoom(root, Zoom::By(factor), Some(at), window);
                    cx.notify();
                }
                cx.stop_propagation();
            }
        };
    let wheel = cx.listener(move |root, event: &gpui::ScrollEvent, window, cx| {
        if event.modifiers.control || event.modifiers.secondary(cx) {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            let by = (f32::from(delta) / 100.).clamp(-1., 1.).exp();
            gesture(root, event.position, by, window, cx);
        }
    });
    let capture = kit::on_paint(move |_, window, _| {
        window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
            if phase.capture() {
                wheel(event, window, cx);
            }
        });
    });
    let area = div()
        .id("canvas-area")
        .role(gpui::Role::Group)
        .aria_label(name)
        .capture_pinch(
            cx.listener(move |root, event: &gpui::PinchEvent, window, cx| {
                gesture(root, event.position, 1. + event.delta, window, cx);
            }),
        )
        .on_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                let held = key.modifiers;
                let ctrl = held.secondary(cx);
                if !event.is_held && takes_text(root, window, cx) {
                    let menu = matches!(card_key(event, cx), Some(CardKey::Menu));
                    let typed = key.key_char.clone().filter(|typed| {
                        let first = typed.chars().next();
                        first.is_some_and(|c| !c.is_whitespace() && !c.is_control())
                            && !(held.control || held.alt || held.platform || held.function)
                            && fits(root, key, window, cx).is_none()
                    });
                    if menu || typed.is_some() {
                        if menu {
                            let state = root.pages.canvas.viewport();
                            state.menu_at = state.point(state.scroll.bounds().center());
                            kit::menu::open_popup(ADD_MENU, window, cx);
                        } else {
                            if let Some(words) = typed
                                && let Some(tab) = root.pages.canvas.tab_mut()
                            {
                                let words_height = super::text::height(window, CARD_WIDTH, &words);
                                let size = (CARD_WIDTH, words_height.max(CARD_HEIGHT));
                                let site = tab.suggest(size, Default::default());
                                let state = &mut root.pages.canvas;
                                state.type_text(site, words, window);
                            }
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                }
                if takes_keys(root, window, cx)
                    && Chord::Ctrl("a").is(&key.key, held, ctrl)
                    && let Some(board) = super::board(root)
                {
                    let ids = board.cards().iter().map(|card| card.id.clone()).collect();
                    let selected = super::selected(root).map(str::to_owned);
                    root.pages.canvas.mark(ids, selected.as_deref());
                    cx.stop_propagation();
                    cx.notify();
                }
                if empty
                    && board_focus.is_focused(window)
                    && event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.modified()
                {
                    super::add_note(root);
                    cx.stop_propagation();
                    cx.notify();
                }
            }),
        )
        .capture_key_up(cx.listener(key_release))
        .w_full()
        .flex_1()
        .min_h_0()
        .relative()
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().well)
        .bg(colors().well)
        .rounded(theme::RADIUS_CONTROL)
        .child(capture)
        .child(plane)
        .child(settle)
        .child(drop)
        .children(bar.map(|(bar, _)| bar))
        .children(floating(root, &layout, view, window, cx))
        .children(notes);
    let area = kit::focus::tab_stop(area, &focus, kit::focus::Ring::None, window, cx);
    let area = kit::target(area, "Canvas area");
    if let Some(bar) = below {
        kit::v_flex()
            .flex_1()
            .min_h_0()
            .gap(XS)
            .child(area)
            .child(kit::h_flex().flex_none().justify_center().child(bar))
            .into_any_element()
    } else {
        area.into_any_element()
    }
}

/// The place for a note from Lookup. It is over an open form or text card too, because a release
/// there also adds the card. An open note takes the release first, as a link.
fn note_drop(layout: Rc<geometry::Layout>, cx: &Context<SplatRoot>) -> impl IntoElement + use<> {
    let entity = cx.weak_entity();
    let mark = move |file: &kit::drag::Entry, cx: &gpui::App| {
        let root = entity.upgrade()?;
        let root = root.read(cx);
        let canvas = &root.pages.canvas;
        let free = canvas.read_error.is_none() && !canvas.name_waits() && !canvas.takes_link(cx);
        let lands = free && super::placeable(root, file).is_ok();
        lands.then_some(kit::drag::Mark::Into)
    };
    let land = move |root: &mut SplatRoot,
                     file: &kit::drag::Entry,
                     window: &Window,
                     cx: &mut Context<SplatRoot>| {
        let at = root.pages.canvas.viewport().point(window.mouse_position());
        super::drop_note(root, file, layout.position(at), window);
        cx.notify();
    };
    let (mark_whole, land_whole) = (mark.clone(), land.clone());
    let area = kit::drag::target_with_feedback(
        div().id("canvas-note-drop").absolute().inset_0(),
        mark,
        cx.listener(move |root, file, window, cx| land(root, file, window, cx)),
    );
    kit::drag::target_with_feedback(
        area,
        move |note: &kit::drag::WholeNote, cx| mark_whole(&note.0, cx),
        cx.listener(move |root, note: &kit::drag::WholeNote, window, cx| {
            land_whole(root, &note.0, window, cx);
        }),
    )
}

fn floating(
    root: &mut SplatRoot,
    layout: &geometry::Layout,
    view: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let raised = |rect: Bounds<Pixels>| {
        let raised = kit::menu::raised().absolute();
        let raised = raised.left(rect.left()).top(rect.top());
        raised.w(rect.size.width).occlude().p(S)
    };
    if let Some((at, editor)) = super::text::editor(root, window, cx)
        && let Mode::Text(v) = &root.pages.canvas.mode
    {
        let rect = text_editor(layout, view, at, v.size);
        let done = kit::Button::primary("canvas-text-done", "Done")
            .density(Density::Read)
            .on_click(kit::clicked(cx, super::cancel));
        // Keep Done still when a card near the right edge starts or finishes a save.
        use crate::design::SaveWord;
        let word = |state: SaveWord| kit::measure::width(window, Type::Small, state.words());
        let width =
            kit::status::ICON_WIDTH + XS + word(SaveWord::Edited).max(word(SaveWord::Saved));
        let left = rect
            .left()
            .min(view.size.width - S - done.width(window) - S - width - XS * 2.)
            .max(S);
        let status = v.status().map(|word| {
            let state = kit::status(&kit::Status::of(&word.status()))
                .id("canvas-text-state")
                .bg(colors().raised)
                .rounded(theme::RADIUS_CONTROL)
                .px(XS)
                .py(XS);
            kit::named_target(
                state,
                gpui::Role::Status,
                format!("Text card · {}", word.words()),
            )
        });
        // The first save draws the arrow of the file.
        let board = super::board(root).filter(|board| board.card(&v.card.id).is_none());
        let line = board.zip(v.card.from.as_ref()).and_then(|(board, from)| {
            let source = layout.rect(board.card(&from.0)?) - view.origin;
            Some(arrows::to_new_card((source, Some(from.1)), rect))
        });
        let line = div().absolute().inset_0().overflow_hidden().children(line);
        let field = kit::placed(kit::menu::raised(), rect)
            .occlude()
            .border(theme::FOCUS_WIDTH)
            .border_color(colors().accent)
            .child(editor);
        // Keep card text covered even when a dialog takes the primary fill.
        let done = kit::button::flush_line([done])
            .bg(colors().raised)
            .rounded(theme::RADIUS_CONTROL);
        let actions = kit::h_flex()
            .gap(S)
            .child(done)
            .children(status)
            .absolute()
            .occlude()
            .left(left)
            .top(rect.bottom() + XS);
        return Some(
            div()
                .absolute()
                .inset_0()
                .child(line)
                .child(field)
                .child(actions)
                .into_any_element(),
        );
    }
    if let Mode::Search(placement) = &root.pages.canvas.mode {
        let position = match placement {
            Placement::Add { site, .. } => Some(site.at),
            Placement::Reconnect(_) => None,
        };
        let (rect, over) = layout.picker(view, position);
        let inset = S + theme::HAIRLINE_WIDTH;
        let search = super::actions::render(root, rect.size.width - inset * 2., window, cx);
        let picker = raised(rect).h(rect.size.height).child(search);
        let picker = match over {
            true => kit::target(picker.border_color(colors().accent), "New card position"),
            false => picker,
        };
        let picker = kit::target(picker, "Canvas note picker");
        return Some(picker.into_any_element());
    }
    let (form, from, to) = super::controls::arrow_form(root, cx)?;
    let rect = layout.label(view, super::board(root)?, &from, &to);
    let form = kit::scroll_column("canvas-arrow-form", form).fit();
    let label = raised(rect).max_h(rect.size.height).flex().flex_col();
    let label = label.child(form);
    Some(label.into_any_element())
}
