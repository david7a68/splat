//! Where the cards of a canvas lie on its scrolling plane. The file has signed places: the plane
//! starts at the first card. An index in cells as large as the largest card finds the cards of a
//! view, which reach only into the next cell.
use super::{CARD_HEIGHT, CARD_WIDTH};
use crate::canvas::{Board, Card, Edge};
use crate::design::memo::Revision;
use crate::gui::theme::{self, S};
use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use std::collections::{BTreeSet, HashMap};

type Rect = Bounds<Pixels>;

pub(super) struct Layout {
    pub revision: Revision,
    pub view: View,
    pub extent: Size<Pixels>,
    scale: f32,
    shift: Point<Pixels>,
    cell: Size<Pixels>,
    cards: HashMap<(i32, i32), Vec<usize>>,
    edges: HashMap<String, Vec<usize>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum View {
    /// Cards are not wider than this.
    Reading(Pixels),
    Overview(Size<Pixels>),
}

fn bounds(card: &Card, view: View) -> Rect {
    let mut width = px(card.width.max(CARD_WIDTH) as f32);
    if let View::Reading(limit) = view {
        width = width.min(limit);
    }
    let height = px(card.height.max(CARD_HEIGHT) as f32);
    Bounds::new(
        point(px(card.x as f32), px(card.y as f32)),
        size(width, height),
    )
}

impl Layout {
    pub fn new(board: &Board, view: View) -> Self {
        let first = board
            .cards()
            .first()
            .filter(|_| matches!(view, View::Overview(_)));
        let mut spread = first.map(|card| bounds(card, view)).unwrap_or_default();
        let mut cell = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        for card in board.cards() {
            let rect = bounds(card, view);
            spread = spread.union(&rect);
            cell = cell.max(&rect.size);
        }
        // An overview fits the canvas, but its words stay large enough to read.
        let scale = match view {
            View::Reading(_) => 1.,
            View::Overview(room) => ((room.width - S * 2.) / spread.size.width)
                .min((room.height - S * 2.) / spread.size.height)
                .clamp(0.25, 0.60),
        };
        let scaled = |of: Size<Pixels>| size(of.width * scale, of.height * scale);
        let extent = scaled(spread.size);
        let mut layout = Self {
            revision: board.revision(),
            view,
            scale,
            extent: size(extent.width + S * 2., extent.height + S * 2.),
            shift: point(S, S) - spread.origin * scale,
            cell: scaled(cell),
            cards: HashMap::new(),
            edges: HashMap::new(),
        };
        for (at, card) in board.cards().iter().enumerate() {
            let cell = layout.cell_of(layout.rect(card).origin);
            layout.cards.entry(cell).or_default().push(at);
        }
        for (at, edge) in board.edges().iter().enumerate() {
            for id in BTreeSet::from([&edge.from, &edge.to]) {
                layout.edges.entry(id.clone()).or_default().push(at);
            }
        }
        layout
    }

    fn cell_of(&self, at: Point<Pixels>) -> (i32, i32) {
        (
            (at.x / self.cell.width) as i32,
            (at.y / self.cell.height) as i32,
        )
    }

    pub fn rect(&self, card: &Card) -> Rect {
        let rect = bounds(card, self.view);
        let of = size(rect.size.width * self.scale, rect.size.height * self.scale);
        Rect::new(rect.origin * self.scale + self.shift, of)
    }

    /// The place in the file of a point on the plane.
    pub fn position(&self, at: Point<Pixels>) -> (i32, i32) {
        let at = (at - self.shift) * (1. / self.scale);
        (
            f32::from(at.x).round() as i32,
            f32::from(at.y).round() as i32,
        )
    }

    /// The box of the note search in the view: over the new card's place, or in the top right
    /// corner. The answer says whether it is over that place.
    pub fn picker(&self, view: Rect, position: Option<(i32, i32)>) -> (Rect, bool) {
        let room = view.inset(S);
        let card = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        let size = card.min(&room.size).max(&Size::default());
        let last = room.bottom_right() - size.into();
        let place = position.map(|(x, y)| point(px(x as f32), px(y as f32)) + self.shift);
        let at = place
            .filter(|at| Rect::new(*at, size).intersects(&view))
            .unwrap_or(point(last.x, room.top()))
            .clamp(&room.origin, &last);
        (Rect::new(at - view.origin, size), place == Some(at))
    }

    /// The box of the label's form in the view, beside the target or else the source.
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

    /// The cards to draw, in the file's order with `front` on top, and the ends of their arrows.
    /// `front` is drawn even outside the view, so that it can come into view.
    pub fn visible(
        &self,
        board: &Board,
        view: Rect,
        front: Option<&str>,
        moving: Option<&Card>,
    ) -> (Vec<Card>, Vec<(Rect, Rect)>) {
        let (x, y) = self.cell_of(view.origin);
        let (right, bottom) = self.cell_of(view.bottom_right());
        let cells = (y - 1..=bottom).flat_map(|row| (x - 1..=right).map(move |col| (col, row)));
        let mut order: Vec<_> = cells
            .filter_map(|cell| self.cards.get(&cell))
            .flatten()
            .collect();
        order.sort_unstable();
        let front = moving.map(|card| card.id.as_str()).or(front);
        let card_at = |id: &str| {
            moving
                .filter(|card| card.id == id)
                .or_else(|| board.card(id))
        };
        let cards: Vec<_> = order
            .into_iter()
            .map(|at| &board.cards()[*at])
            .filter(|card| front != Some(&card.id) && self.rect(card).intersects(&view))
            .chain(front.and_then(card_at))
            .cloned()
            .collect();
        let edges = cards
            .iter()
            .filter_map(|card| self.edges.get(&card.id))
            .flatten();
        let lines = edges.collect::<BTreeSet<_>>().into_iter().filter_map(|at| {
            let edge = &board.edges()[*at];
            Some((
                self.rect(card_at(&edge.from)?),
                self.rect(card_at(&edge.to)?),
            ))
        });
        let lines = lines.collect();
        (cards, lines)
    }

    pub fn outgoing<'a>(&'a self, board: &'a Board, id: &'a str) -> impl Iterator<Item = &'a Edge> {
        let edges = self
            .edges
            .get(id)
            .into_iter()
            .flatten()
            .map(|at| &board.edges()[*at]);
        edges.filter(move |edge| edge.from == id)
    }
}

/// An arrow from the middle of one card to the border of another.
pub(super) fn arrow(path: &mut gpui::PathBuilder, from: Rect, to: Rect) {
    let delta = to.center() - from.center();
    let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
    let (width, height) = (f32::from(to.size.width), f32::from(to.size.height));
    let inset = (width / dx.abs()).min(height / dy.abs()) / 2.;
    if inset >= 1. {
        return;
    }
    let tip = to.center() - delta * inset;
    let back = delta * (f32::from(theme::S) / dx.hypot(dy));
    let wing = point(-back.y, back.x) * 0.6;
    path.move_to(from.center());
    path.line_to(tip);
    path.move_to(tip - back + wing);
    path.line_to(tip);
    path.line_to(tip - back - wing);
}
