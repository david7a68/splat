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
    pub limit: Pixels,
    pub extent: Size<Pixels>,
    shift: Point<Pixels>,
    cell: Size<Pixels>,
    cards: HashMap<(i32, i32), Vec<usize>>,
    edges: HashMap<String, Vec<usize>>,
}

impl Layout {
    pub fn new(board: &Board, limit: Pixels) -> Self {
        let mut left = px(0.);
        let mut top = px(0.);
        let mut right = px(0.);
        let mut bottom = px(0.);
        let mut cell = size(px(CARD_WIDTH as f32), px(CARD_HEIGHT as f32));
        for card in board.cards() {
            let rect = bounds(card, limit);
            left = left.min(rect.left());
            top = top.min(rect.top());
            right = right.max(rect.right());
            bottom = bottom.max(rect.bottom());
            cell.width = cell.width.max(rect.size.width);
            cell.height = cell.height.max(rect.size.height);
        }
        let shift = point(S - left, S - top);
        let mut layout = Self {
            revision: board.revision(),
            limit,
            extent: size(right + shift.x + S, bottom + shift.y + S),
            shift,
            cell,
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
        bounds(card, self.limit) + self.shift
    }

    /// Keep the file's stacking order, with the selected card on top. A card
    /// picked by name must be drawn for the reveal even if it is out of view.
    pub fn visible(
        &self,
        board: &Board,
        view: Rect,
        selected: Option<&str>,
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
        let cards: Vec<_> = order
            .into_iter()
            .map(|i| &board.cards()[i])
            .filter(|card| selected != Some(&card.id) && self.rect(card).intersects(&view))
            .chain(selected.and_then(|id| board.card(id)))
            .cloned()
            .collect();
        let lines = cards
            .iter()
            .flat_map(|card| self.edges.get(&card.id).into_iter().flatten())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|i| {
                let edge = &board.edges()[*i];
                let from = self.rect(board.card(&edge.from)?);
                let to = self.rect(board.card(&edge.to)?);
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
