//! Screen positions = file positions × zoom + plane shift + scroll offset.
//! The grid stays in file coordinates when the DM pans or zooms.
use super::{CARD_HEIGHT, CARD_WIDTH};
use gpui::{Bounds, Pixels, Point, ScrollHandle, Size, point, px, size};
use splat_canvas::{Board, Card, Edge, Frame};
use splat_design::design::memo::Revision;
use splat_gui_kit::gui::kit;
use splat_gui_kit::gui::theme::{self, S, Type, TypeFace};
use std::collections::HashMap;
use std::rc::Rc;

type Rect = Bounds<Pixels>;

pub fn minimum() -> Pixels {
    theme::MIN_TARGET + theme::FOCUS_WIDTH * 2.
}

/// The height of the actions that float beside the selected cards.
pub fn bar() -> Pixels {
    kit::IconButton::SIZE + theme::HAIRLINE_WIDTH * 2.
}

#[derive(Clone)]
pub struct Layout {
    pub revision: Revision,
    pub extent: Size<Pixels>,
    pub scale: f32,
    pub room: Size<Pixels>,
    pub shift: Point<Pixels>,
    pub(super) routes: Rc<std::cell::OnceCell<super::routes::Tree>>,
    /// Board edge whose short label the pointer revealed in this layout.
    pub(super) hovered_arrow: std::cell::Cell<Option<usize>>,
    grid: Rc<Grid>,
    #[cfg(any(test, feature = "test-support"))]
    pub examined: std::cell::Cell<usize>,
    /// The cards that the last snap looked at.
    #[cfg(any(test, feature = "test-support"))]
    pub snapped: std::cell::Cell<usize>,
    #[cfg(any(test, feature = "test-support"))]
    pub arrow_checks: std::cell::Cell<usize>,
}

/// The room that some cards take in the file.
#[derive(Clone, Copy, Default)]
pub struct Part {
    spread: Rect,
    /// The furthest left and top edges. At a low zoom a card there keeps its minimum size.
    last: Point<Pixels>,
}

impl Part {
    pub fn of<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Option<Self> {
        let parts = cards.into_iter().map(|card| {
            let spread = bounds(card);
            let last = spread.origin;
            Self { spread, last }
        });
        parts.reduce(|a, b| Self {
            spread: a.spread.union(&b.spread),
            last: a.last.max(&b.last),
        })
    }

    /// The largest zoom that shows all of it in this room, up to 100%.
    fn scale(&self, room: Size<Pixels>) -> f32 {
        let last = self.last - self.spread.origin;
        (room.width / self.spread.size.width)
            .min(room.height / self.spread.size.height)
            .min((room.width - minimum()) / last.x)
            .min((room.height - minimum()) / last.y)
            .min(1.)
    }

    /// As drawn at this zoom, before the shift of the plane.
    fn drawn(&self, scale: f32) -> Rect {
        let last = self.last * scale + point(minimum(), minimum());
        let end = (self.spread.bottom_right() * scale).max(&last);
        Rect::from_corners(self.spread.origin * scale, end)
    }
}

struct Grid {
    all: Part,
    cell: Size<Pixels>,
    cards: HashMap<(i32, i32), Vec<usize>>,
    groups: Vec<usize>,
    edges: HashMap<String, Vec<usize>>,
}

fn bounds(card: &Card) -> Rect {
    in_file(card.frame())
}

fn in_file(frame: Frame) -> Rect {
    Bounds::new(
        point(px(frame.x as f32), px(frame.y as f32)),
        size(px(frame.width as f32), px(frame.height as f32)),
    )
}

impl Grid {
    fn new(board: &Board) -> Self {
        let mut cell = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        for card in board.cards() {
            let rect = bounds(card);
            if !card.is_group() {
                cell = cell.max(&rect.size);
            }
        }
        let mut layout = Self {
            all: Part::of(board.cards()).unwrap_or_default(),
            cell,
            cards: HashMap::new(),
            groups: Vec::new(),
            edges: HashMap::new(),
        };
        for (at, card) in board.cards().iter().enumerate() {
            if card.is_group() {
                layout.groups.push(at);
                continue;
            }
            let cell = layout.cell_of(bounds(card).origin);
            layout.cards.entry(cell).or_default().push(at);
        }
        for (at, edge) in board.edges().iter().enumerate() {
            let (from, _) = edge.direction();
            layout.edges.entry(from.to_owned()).or_default().push(at);
        }
        layout
    }

    fn cell_of(&self, at: Point<Pixels>) -> (i32, i32) {
        let at = at - self.all.spread.origin;
        (
            (at.x / self.cell.width) as i32,
            (at.y / self.cell.height) as i32,
        )
    }
}

impl Layout {
    pub fn new(
        board: &Board,
        previous: Option<&Self>,
        room: Size<Pixels>,
        scroll: &ScrollHandle,
    ) -> Self {
        let grid = previous
            .filter(|old| old.revision == board.revision())
            .map(|old| old.grid.clone())
            .unwrap_or_else(|| Rc::new(Grid::new(board)));
        let origin = match previous {
            Some(old) => old.origin(scroll),
            None => point(S, S) - board.cards().first().map(bounds).unwrap_or_default().origin,
        };
        let scale = previous.map_or(1., |old| old.scale);
        let mut layout = Self {
            routes: previous
                .filter(|old| old.revision == board.revision())
                .map(|old| old.routes.clone())
                .unwrap_or_default(),
            grid,
            revision: board.revision(),
            hovered_arrow: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            examined: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            snapped: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            arrow_checks: Default::default(),
            room,
            scale,
            shift: Point::default(),
            extent: Size::default(),
        };
        layout.place(origin, scale, scroll);
        layout
    }

    pub fn origin(&self, scroll: &ScrollHandle) -> Point<Pixels> {
        self.shift + scroll.offset()
    }

    /// The same extent for scrolling and Fit, including minimum-size cards
    /// and routes that leave the outer sides of the board.
    fn drawn(&self) -> Rect {
        let cards = self.grid.all.drawn(self.scale);
        match self.routes.get() {
            Some(tree) if !self.grid.edges.is_empty() => cards.union(&tree.bounds()),
            _ => cards,
        }
    }

    pub fn place(&mut self, origin: Point<Pixels>, scale: f32, scroll: &ScrollHandle) {
        if self.scale != scale {
            self.routes = Default::default();
        }
        self.scale = scale;
        let margin = point(S, S);
        let drawn = self.drawn();
        self.shift = (margin - drawn.origin).max(&origin);
        let end = drawn.bottom_right() + self.shift + margin;
        self.extent = end.into();
        scroll.set_offset(origin - self.shift);
    }

    pub fn zoom(&mut self, act: super::Zoom, anchor: Point<Pixels>, scroll: &ScrollHandle) {
        use super::Zoom;
        let room = |around: Pixels| {
            let room = self.room.map(|side| side - (S + around) * 2.);
            room.map(|side| side.max(minimum() + px(1.)))
        };
        let all = self.grid.all;
        let fit = all.scale(room(px(0.)));
        let under = self.world(anchor - scroll.offset());
        let scale = match act {
            Zoom::Fit => fit,
            // Leave room for the actions of cards and the handles of a group. Without it the
            // actions take a line of their own under the board, and the board gets smaller.
            Zoom::Part(part) => part.scale(room(bar())),
            Zoom::Actual => 1.,
            Zoom::By(factor) => (self.scale * factor).clamp(0.25_f32.min(fit).min(self.scale), 1.),
        };
        let origin = match act {
            Zoom::Fit => point(S, S) - all.spread.origin * scale,
            Zoom::Part(part) => {
                let drawn = part.drawn(scale);
                let middle = Rect::new(Point::default(), self.room).center();
                middle - Point::from(drawn.size) * 0.5 - drawn.origin
            }
            _ => anchor - under * scale,
        };
        self.place(origin, scale, scroll);
    }

    pub fn fit_arrows(&mut self, board: &Board, window: &gpui::Window, scroll: &ScrollHandle) {
        if board.edges().is_empty() {
            return;
        }
        // Card sizes scale, but the label, arrowhead and separation do not.
        // Measure the actual routes again if the outermost one needs more room.
        let room = self.room.map(|v| (v - S * 2.).max(minimum()));
        for attempt in 0..3 {
            self.routes
                .get_or_init(|| super::routes::Tree::new(board, self, window));
            let all = self.drawn();
            let shrink = (room.width / all.size.width).min(room.height / all.size.height);
            if shrink >= 1. || attempt == 2 {
                self.place(point(S, S) - all.origin, self.scale, scroll);
                return;
            }
            self.place(point(S, S), self.scale * shrink * 0.98, scroll);
        }
    }

    /// The move needed to show this arrow, or zero if it already crosses the view.
    pub fn arrow_shift(&self, index: usize, scroll: &ScrollHandle) -> Option<Point<Pixels>> {
        let view = Bounds::new(Point::default() - self.origin(scroll), self.room);
        self.routes.get()?.reveal(index, view.inset(S))
    }

    pub fn rect(&self, card: &Card) -> Rect {
        self.frame(card.frame())
    }

    pub fn frame(&self, frame: Frame) -> Rect {
        let rect = in_file(frame);
        let of = rect.size.map(|v| (v * self.scale).max(minimum()));
        Rect::new(rect.origin * self.scale + self.shift, of)
    }

    /// A guide has no width of its own.
    pub fn line(&self, line: Frame) -> Rect {
        let rect = in_file(line);
        let size = (rect.size.map(|v| v * self.scale))
            .max(&size(theme::HAIRLINE_WIDTH, theme::HAIRLINE_WIDTH));
        Rect::new(rect.origin * self.scale + self.shift, size)
    }

    /// An open editor uses the original card size. At an edge bring the editor
    /// inside the viewport without moving its card in the document.
    pub fn editor(&self, card: &Card, view: Rect) -> Rect {
        let mut rect = self.rect(card);
        let room = view.inset(S);
        if room.size.width > Pixels::ZERO && room.size.height > Pixels::ZERO {
            let visible = rect.intersects(&view);
            rect.size = bounds(card).size.min(&room.size);
            if visible {
                let last = room.bottom_right() - rect.size.into();
                rect.origin = rect.origin.clamp(&room.origin, &last.max(&room.origin));
            }
        }
        rect
    }

    pub fn world(&self, at: Point<Pixels>) -> Point<Pixels> {
        (at - self.shift) * (1. / self.scale)
    }

    pub fn position(&self, at: Point<Pixels>) -> (i32, i32) {
        let at = self.world(at);
        (
            f32::from(at.x).round() as i32,
            f32::from(at.y).round() as i32,
        )
    }

    /// Search screen space, with a full-size picker and the actual card sharing
    /// their top left. A gap narrower than the picker cannot hold the form.
    /// The view can show less than the whole card.
    pub fn vacancy(
        &self,
        board: &Board,
        selected: Option<&str>,
        view: Rect,
        card: (i32, i32),
    ) -> (i32, i32) {
        let room = view.inset(S);
        if board.cards().is_empty() {
            return self.position(room.origin);
        }
        let shown = self.overlay(view, None, card).0.size;
        let size = gpui::size(px(card.0 as f32), px(card.1 as f32));
        let size = size.map(|v| v * self.scale.max(1.)).max(&shown);
        let occupied: Vec<_> = board
            .cards()
            .iter()
            .map(|card| self.rect(card).dilate(S))
            .collect();
        let last = room.bottom_right() - shown.into();
        let free = |at| {
            let rect = Rect::new(at, size);
            at.x >= room.left()
                && at.y >= room.top()
                && at.x <= last.x
                && at.y <= last.y
                && !occupied.iter().any(|other| rect.intersects(other))
        };
        if let Some(card) = selected.and_then(|id| board.card(id)) {
            let rect = self.rect(card);
            let gap = |gap: i32| (px(gap as f32) * self.scale).max(S * 2.);
            for at in [
                point(rect.right() + gap(super::ARROW_GAP), rect.top()),
                point(rect.right() + gap(super::GAP), rect.top()),
                point(rect.left(), rect.bottom() + gap(super::GAP)),
            ] {
                if free(at) {
                    return self.position(at);
                }
            }
        }
        let centre = (room.origin + last) * 0.5;
        let mut best = None;
        // Each scan line is bounded by the window height, independent of card count.
        let mut by_x = occupied;
        by_x.sort_by_key(|rect| rect.left());
        let mut y = room.top();
        loop {
            let mut x = room.left();
            let mut consider = |x: Pixels| {
                let at = point(x, y);
                let distance = (x > last.x, (at - centre).magnitude());
                if best.is_none_or(|(d, _)| distance < d) {
                    best = Some((distance, at));
                }
            };
            for other in &by_x {
                if other.bottom() <= y || other.top() >= y + size.height {
                    continue;
                }
                let end = other.left() - size.width;
                if x <= end {
                    consider(centre.x.clamp(x, end));
                }
                x = x.max(other.right());
            }
            consider(centre.x.min(last.x).max(x));
            if y >= last.y {
                break;
            }
            y = (y + S).min(last.y);
        }
        self.position(best.unwrap().1)
    }

    pub fn picker(&self, view: Rect, position: Option<(i32, i32)>) -> (Rect, bool) {
        self.overlay(view, position, super::PICKER)
    }

    pub fn overlay(
        &self,
        view: Rect,
        position: Option<(i32, i32)>,
        (width, height): (i32, i32),
    ) -> (Rect, bool) {
        let room = view.inset(S);
        let inset = (S + theme::FOCUS_WIDTH) * 2.;
        let card = size(
            px(width as f32).max(inset + theme::MIN_TARGET + theme::SCROLL_BAR_WIDTH),
            px(height as f32).max(inset + Type::Body.line_px()),
        );
        let size = card.min(&room.size).max(&Size::default());
        let last = room.bottom_right() - size.into();
        let place =
            position.map(|(x, y)| point(px(x as f32), px(y as f32)) * self.scale + self.shift);
        let at = place
            .filter(|at| Rect::new(*at, size).intersects(&view))
            .unwrap_or(point(last.x, room.top()))
            .clamp(&room.origin, &last);
        (
            Rect::new(at - view.origin, size),
            place.is_some_and(|p| (p - at).magnitude() < 1.),
        )
    }

    pub fn label(&self, view: Rect, board: &Board, from: &str, to: &str) -> Rect {
        let (mut rect, _) = self.picker(view, None);
        let room = view.inset(S);
        let mut cards = [to, from]
            .into_iter()
            .filter_map(|id| Some(self.rect(board.card(id)?)));
        if let Some(card) = cards.find(|card| card.intersects(&room)) {
            let last = room.bottom_right() - rect.size.into();
            let (left, right) = (card.left() - S - rect.size.width, card.right() + S);
            let x = if right <= last.x || left < room.left() {
                right
            } else {
                left
            };
            rect.origin = point(x, card.top()).clamp(&room.origin, &last) - view.origin;
        }
        rect
    }

    fn candidates(&self, view: Rect, order: &mut Vec<usize>) {
        let view = view.dilate(minimum());
        let (x, y) = self.grid.cell_of(self.world(view.origin));
        let (right, bottom) = self.grid.cell_of(self.world(view.bottom_right()));
        let cards = &self.grid.cards;
        let (rows, cols) = (y - 1..=bottom, x - 1..=right);
        // At Fit the gaps between distant islands can cover millions of empty cells.
        if rows.size_hint().0.saturating_mul(cols.size_hint().0) > cards.len() {
            for ((col, row), ids) in cards {
                if rows.contains(row) && cols.contains(col) {
                    order.extend_from_slice(ids);
                }
            }
        } else {
            let cells = rows.flat_map(|row| cols.clone().map(move |col| (col, row)));
            order.extend(cells.filter_map(|cell| cards.get(&cell)).flatten().copied());
        }
    }

    pub fn visible(
        &self,
        board: &Board,
        view: Rect,
        front: Option<&str>,
        slide: Option<super::Slide>,
    ) -> Vec<Card> {
        // Keep only the visible groups, in file order. A group that moves can come into view.
        let mut order: Vec<_> = self
            .grid
            .groups
            .iter()
            .copied()
            .filter(|&at| {
                let card = &board.cards()[at];
                let moves = slide.is_some_and(|slide| slide.position(card).is_some());
                moves || self.rect(card).intersects(&view)
            })
            .collect();
        let groups = order.len();
        self.candidates(view, &mut order);
        if let Some(slide) = &slide {
            let offset = point(px(slide.dx as f32), px(slide.dy as f32)) * self.scale;
            self.candidates(view - offset, &mut order);
        }
        order[groups..].sort_unstable();
        if slide.is_some() {
            order.dedup();
        }
        #[cfg(any(test, feature = "test-support"))]
        self.examined.set(order.len());
        let shown = |card: &Card| {
            let mut card = card.clone();
            if let Some(at) = slide.as_ref().and_then(|slide| slide.position(&card)) {
                (card.x, card.y) = at;
            }
            card
        };
        order
            .into_iter()
            .map(|at| shown(&board.cards()[at]))
            .filter(|card| front != Some(&card.id) && self.rect(card).intersects(&view))
            .chain(front.and_then(|id| board.card(id)).map(shown))
            .collect()
    }

    pub fn outgoing<'a>(
        &'a self,
        board: &'a Board,
        id: &'a str,
    ) -> impl Iterator<Item = (usize, &'a Edge)> {
        self.grid
            .edges
            .get(id)
            .into_iter()
            .flatten()
            .map(|at| (*at, &board.edges()[*at]))
    }
}
