//! The file uses signed coordinates. A translation puts the whole board in
//! one scrolling plane. Index origins in cells at least as big as a card,
//! so a card can only reach into its cell and the next one on each axis.
use super::{CARD_HEIGHT, CARD_WIDTH};
use crate::canvas::{Board, Card, Edge};
use crate::design::memo::Revision;
use crate::gui::theme::{self, S};
use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use std::collections::{BTreeSet, HashMap};

type Rect = Bounds<Pixels>;

fn bounds(card: &Card, limit: Pixels) -> Rect {
    Bounds::new(
        point(px(card.x as f32), px(card.y as f32)),
        size(
            px(card.width.max(CARD_WIDTH) as f32).min(limit),
            px(card.height.max(CARD_HEIGHT) as f32),
        ),
    )
}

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
    Reading(Pixels),
    Overview(Size<Pixels>),
}

impl View {
    fn limit(self) -> Pixels {
        match self {
            Self::Reading(limit) => limit,
            Self::Overview(_) => px(i32::MAX as f32),
        }
    }
}

impl Layout {
    pub fn new(board: &Board, view: View) -> Self {
        let limit = view.limit();
        // Fit the cards themselves, even on imported boards far from (0, 0).
        let mut spread = match view {
            View::Overview(_) => board
                .cards()
                .first()
                .map(|c| bounds(c, limit))
                .unwrap_or_default(),
            View::Reading(_) => Rect::default(),
        };
        let mut cell = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        for card in board.cards() {
            let rect = bounds(card, limit);
            spread = spread.union(&rect);
            cell.width = cell.width.max(rect.size.width);
            cell.height = cell.height.max(rect.size.height);
        }
        // Scale positions and frames together. Keep type and targets usable
        // on large boards, where the DM can still pan and use Cards.
        let scale = match view {
            View::Reading(_) => 1.,
            View::Overview(room) => ((room.width - S * 2.) / spread.size.width)
                .min((room.height - S * 2.) / spread.size.height)
                .clamp(0.25, 0.60),
        };
        let shift = point(S, S) - spread.origin * scale;
        let mut layout = Self {
            revision: board.revision(),
            view,
            scale,
            extent: size(
                spread.size.width * scale + S * 2.,
                spread.size.height * scale + S * 2.,
            ),
            shift,
            cell: size(cell.width * scale, cell.height * scale),
            cards: HashMap::new(),
            edges: HashMap::new(),
        };
        for (i, card) in board.cards().iter().enumerate() {
            let cell = layout.cell_of(layout.rect(card).origin);
            layout.cards.entry(cell).or_default().push(i);
        }
        for (i, edge) in board.edges().iter().enumerate() {
            for id in std::iter::once(&edge.from).chain((edge.from != edge.to).then_some(&edge.to))
            {
                layout.edges.entry(id.clone()).or_default().push(i);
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
        let rect = bounds(card, self.view.limit());
        Rect::new(
            rect.origin * self.scale + self.shift,
            size(rect.size.width * self.scale, rect.size.height * self.scale),
        )
    }

    pub fn position(&self, at: Point<Pixels>) -> (i32, i32) {
        let world = at - self.shift;
        (
            (f32::from(world.x) / self.scale).round() as i32,
            (f32::from(world.y) / self.scale).round() as i32,
        )
    }

    /// The picker floats above the board. Near an edge, move only the
    /// picker, leaving the chosen point and scroll position intact.
    pub fn picker(&self, view: Rect, position: Option<(i32, i32)>) -> (Rect, bool) {
        let room = view.inset(S);
        let card = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        let size = card.min(&room.size).max(&Size::default());
        let last = room.bottom_right() - size.into();
        let destination = position.map(|(x, y)| point(px(x as f32), px(y as f32)) + self.shift);
        let at = destination
            .filter(|at| Rect::new(*at, size).intersects(&view))
            .unwrap_or(point(last.x, room.top()))
            .clamp(&room.origin, &last);
        (Rect::new(at - view.origin, size), destination == Some(at))
    }

    /// Prefer the target, then the source, without moving the plane. Leave
    /// a card's height for the longer recovery choices at the bottom edge.
    pub fn label(&self, view: Rect, board: &Board, from: &str, to: &str) -> Rect {
        let (mut rect, _) = self.picker(view, None);
        let room = view.inset(S);
        if let Some(card) = [to, from]
            .into_iter()
            .filter_map(|id| board.card(id))
            .map(|card| self.rect(card))
            .find(|rect| rect.intersects(&room))
        {
            let last = room.bottom_right() - rect.size.into();
            let left = card.left() - S - rect.size.width;
            let right = card.right() + S;
            let x = if right <= last.x || left < room.left() {
                right
            } else {
                left
            };
            rect.origin = point(x, card.top()).clamp(&room.origin, &last) - view.origin;
        }
        rect
    }

    /// Keep the file's stacking order, with the selected card on top. A card
    /// picked by name must be drawn for the reveal even if it is out of view.
    pub fn visible(
        &self,
        board: &Board,
        view: Rect,
        selected: Option<&str>,
        moving: Option<&Card>,
    ) -> (Vec<Card>, Vec<(Rect, Rect)>) {
        let (x, y) = self.cell_of(view.origin);
        let (right, bottom) = self.cell_of(view.bottom_right());
        let mut order = Vec::new();
        for row in y - 1..=bottom {
            for col in x - 1..=right {
                if let Some(indices) = self.cards.get(&(col, row)) {
                    order.extend_from_slice(indices);
                }
            }
        }
        order.sort_unstable();
        let front = moving.map(|card| card.id.as_str()).or(selected);
        let card_at = |id: &str| {
            moving
                .filter(|card| card.id == id)
                .or_else(|| board.card(id))
        };
        let cards: Vec<_> = order
            .into_iter()
            .map(|i| &board.cards()[i])
            .filter(|card| front != Some(&card.id) && self.rect(card).intersects(&view))
            .chain(front.and_then(card_at))
            .cloned()
            .collect();
        let lines = cards
            .iter()
            .flat_map(|card| self.edges.get(&card.id).into_iter().flatten())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|i| {
                let edge = &board.edges()[*i];
                let from = self.rect(card_at(&edge.from)?);
                let to = self.rect(card_at(&edge.to)?);
                Some((from, to))
            })
            .collect();
        (cards, lines)
    }

    pub fn outgoing<'a>(&'a self, board: &'a Board, id: &'a str) -> impl Iterator<Item = &'a Edge> {
        self.edges
            .get(id)
            .into_iter()
            .flatten()
            .map(|i| &board.edges()[*i])
            .filter(move |edge| edge.from == id)
    }
}

/// Stop at the target's border. Source and intervening cards paint on top
/// of the line. Overlapping cards still show the outgoing label on the source.
pub(super) fn arrow(path: &mut gpui::PathBuilder, from: Rect, to: Rect) {
    let delta = to.center() - from.center();
    let dx = f32::from(delta.x);
    let dy = f32::from(delta.y);
    let span = dx.hypot(dy);
    let inset =
        (f32::from(to.size.width) / dx.abs()).min(f32::from(to.size.height) / dy.abs()) / 2.;
    if inset >= 1. {
        return;
    }
    let tip = to.center() - delta * inset;
    let back = delta * (f32::from(theme::S) / span);
    let wing = point(-back.y, back.x) * 0.6;
    path.move_to(from.center());
    path.line_to(tip);
    path.move_to(tip - back + wing);
    path.line_to(tip);
    path.line_to(tip - back - wing);
}
