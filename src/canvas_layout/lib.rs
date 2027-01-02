//! Placement of cards on a canvas. The desktop owns the selection and applies the moves.
use splat_canvas::{Board, Card, Frame};
use std::collections::HashSet;

#[path = "../gui/pages/canvas/viewport/align.rs"]
pub mod align;
#[path = "../gui/pages/canvas/viewport/geometry.rs"]
pub mod geometry;
#[path = "../gui/pages/canvas/viewport/routes.rs"]
pub mod routes;

#[derive(Clone, Copy)]
pub enum Zoom {
    Fit,
    /// This part of the board, in the middle of the view.
    Part(geometry::Part),
    Actual,
    By(f32),
}

pub const CARD_WIDTH: i32 = 276;
pub const CARD_HEIGHT: i32 = 280;
/// A new card takes the height of its words, up to this.
pub const CARD_MOST: i32 = 400;
/// The room of the search for a note.
pub const PICKER: (i32, i32) = (CARD_WIDTH, CARD_HEIGHT);
pub const GAP: i32 = 36;
/// The space at the left of a new card, when it is free: the words of an arrow have room in it.
pub const ARROW_GAP: i32 = 120;

/// Borrow the selected card IDs without copying the set for each drag frame.
#[derive(Clone, Copy)]
pub struct Selection<'a> {
    pub primary: &'a String,
    pub others: Option<&'a HashSet<String>>,
}

impl<'a> Selection<'a> {
    pub fn contains(self, id: &str) -> bool {
        self.primary == id || self.others.is_some_and(|ids| ids.contains(id))
    }

    pub fn ids(self) -> impl Iterator<Item = &'a String> {
        self.others.into_iter().flatten().chain([self.primary])
    }
}

pub fn neighbour(board: &Board, id: &str, direction: &str) -> Option<String> {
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
pub struct Slide<'a> {
    lead: &'a Card,
    group: Option<Selection<'a>>,
    pub dx: i32,
    pub dy: i32,
}

impl<'a> Slide<'a> {
    pub fn new(start: &'a Card, selected: Option<Selection<'a>>, (x, y): (i32, i32)) -> Self {
        Self {
            lead: start,
            group: selected.filter(|s| s.contains(&start.id)),
            dx: x.saturating_sub(start.x),
            dy: y.saturating_sub(start.y),
        }
    }

    /// The frame around all the cards that move, before they move, with `of` as the frame of each.
    /// A group has its cards inside it.
    fn around(&self, board: &Board, of: impl Fn(Frame) -> Frame) -> Frame {
        let selected = self.group.into_iter().flat_map(Selection::ids);
        let cards = selected.filter_map(|id| board.card(id));
        let around = Frame::around(cards.map(|card| of(card.frame())));
        around.unwrap_or_else(|| of(self.lead.frame()))
    }

    pub fn position(&self, card: &Card) -> Option<(i32, i32)> {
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

/// The edges that move: -1 is the left or the top one, 1 the right or the bottom one. A corner
/// moves two.
pub type Axes = (i32, i32);

/// The other edges stay where they are.
pub fn resized(card: &Card, axes: Axes, dx: i32, dy: i32) -> Frame {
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
