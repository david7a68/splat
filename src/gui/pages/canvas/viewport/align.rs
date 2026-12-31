//! Where cards line up: the snap of a drag, and the commands for several cards.
use super::GAP;
use crate::canvas::{Card, Frame};
use std::collections::BTreeMap;

/// A line of a frame on one axis. A middle snaps to a middle only.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Line {
    pub at: i32,
    pub middle: bool,
}

/// The frames that a card can line up with, in file units at the zoom of the view.
#[derive(Default)]
pub(super) struct Neighbours {
    pub frames: Vec<Frame>,
    /// How near is near.
    pub reach: i32,
    /// A smaller card is drawn larger than it is, from its left and top edges. Its other lines
    /// are not where the DM sees them.
    pub least: i32,
}

impl Neighbours {
    /// The start, the middle and the end of a frame.
    fn lines(&self, frame: Frame, down: bool) -> impl Iterator<Item = Line> + use<> {
        let (at, size) = match down {
            true => (frame.y, frame.height),
            false => (frame.x, frame.width),
        };
        let line = |by, middle| Line {
            at: at.saturating_add(by),
            middle,
        };
        let all = [line(0, false), line(size / 2, true), line(size, false)];
        let shown = if size < self.least { 1 } else { 3 };
        all.into_iter().take(shown)
    }

    /// The edge that a resize moves.
    pub(super) fn edge(&self, frame: Frame, down: bool, axis: i32) -> Option<Line> {
        let mut lines = self.lines(frame, down);
        match axis {
            0 => None,
            -1 => lines.next(),
            _ => lines.nth(2),
        }
    }

    /// The least move that puts one of these lines on a line of another frame.
    pub(super) fn snap(&self, own: impl IntoIterator<Item = Line>, down: bool) -> i32 {
        let moves = own.into_iter().flat_map(|own| {
            let others = self
                .frames
                .iter()
                .flat_map(|frame| self.lines(*frame, down));
            let others = others.filter(move |line| line.middle == own.middle);
            others.map(move |line| line.at.saturating_sub(own.at))
        });
        let near = moves.filter(|by| by.saturating_abs() <= self.reach);
        near.min_by_key(|by| by.abs()).unwrap_or(0)
    }

    pub(super) fn snap_all(&self, frame: Frame, down: bool) -> i32 {
        self.snap(self.lines(frame, down), down)
    }

    /// A line without a width through this frame and each other one that has a line there.
    pub(super) fn guide(&self, frame: Frame, down: bool, line: Line) -> Option<Frame> {
        let on = |other: &&Frame| self.lines(**other, down).any(|other| other == line);
        let with = Frame::around(self.frames.iter().filter(on).copied())?;
        let around = Frame::around([frame, with])?;
        Some(match down {
            true => Frame {
                y: line.at,
                height: 0,
                ..around
            },
            false => Frame {
                x: line.at,
                width: 0,
                ..around
            },
        })
    }

    /// The guides of a frame that moves. The middles show only if no edges line up.
    pub(super) fn guides(&self, frame: Frame, down: bool) -> Vec<Frame> {
        let of = |middle| {
            let lines = self.lines(frame, down);
            let lines = lines.filter(move |line| line.middle == middle);
            lines
                .filter_map(|line| self.guide(frame, down, line))
                .collect()
        };
        let edges: Vec<_> = of(false);
        if edges.is_empty() { of(true) } else { edges }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Align {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
    Across,
    Down,
}

impl Align {
    pub(super) const ALL: [(Self, &str); 8] = [
        (Self::Left, "Left edges"),
        (Self::Centre, "Centres"),
        (Self::Right, "Right edges"),
        (Self::Top, "Top edges"),
        (Self::Middle, "Middles"),
        (Self::Bottom, "Bottom edges"),
        (Self::Across, "Space evenly across"),
        (Self::Down, "Space evenly down"),
    ];

    pub(super) fn spaces(self) -> bool {
        matches!(self, Self::Across | Self::Down)
    }

    /// The new place of each card. The space around all of them stays the same, except where
    /// cards that overlap need more room to stand apart.
    pub(super) fn places(self, mut cards: Vec<&Card>) -> BTreeMap<String, (i32, i32)> {
        let Some(all) = Frame::around(cards.iter().map(|card| card.frame())) else {
            return BTreeMap::new();
        };
        let down = self == Self::Down;
        let along = |card: &Card| {
            if down {
                (card.y, card.height)
            } else {
                (card.x, card.width)
            }
        };
        cards.sort_by_key(|card| along(card));
        let sizes: i64 = cards.iter().map(|card| i64::from(along(card).1)).sum();
        let (mut next, room) = if down {
            (all.y, all.height)
        } else {
            (all.x, all.width)
        };
        let gaps = (cards.len() as i64 - 1).max(1);
        let gap = match (i64::from(room) - sizes) / gaps {
            gap if gap < 0 => GAP,
            gap => gap as i32,
        };
        let place = |card: &Card| {
            let f = card.frame();
            let to = match self {
                Self::Left => (all.x, f.y),
                Self::Centre => (all.x + (all.width - f.width) / 2, f.y),
                Self::Right => (all.right().saturating_sub(f.width), f.y),
                Self::Top => (f.x, all.y),
                Self::Middle => (f.x, all.y + (all.height - f.height) / 2),
                Self::Bottom => (f.x, all.bottom().saturating_sub(f.height)),
                Self::Across | Self::Down => {
                    let at = next;
                    next = next.saturating_add(along(card).1).saturating_add(gap);
                    if down { (f.x, at) } else { (at, f.y) }
                }
            };
            (card.id.clone(), to)
        };
        cards.into_iter().map(place).collect()
    }
}
