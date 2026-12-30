//! Where cards line up: the snap of a drag, and the commands for several cards.
use super::GAP;
use crate::canvas::{Card, Frame};
use std::collections::BTreeMap;

/// The start, the middle and the end of a frame on one axis. A middle snaps to a middle only.
fn lines(frame: Frame, down: bool) -> [(bool, i32); 3] {
    let (at, end) = match down {
        true => (frame.y, frame.bottom()),
        false => (frame.x, frame.right()),
    };
    let middle = at.saturating_add(end.saturating_sub(at) / 2);
    [(false, at), (true, middle), (false, end)]
}

/// The least move that puts one of these lines on a line of another frame.
pub(super) fn snap(own: &[(bool, i32)], others: &[Frame], down: bool, reach: i32) -> i32 {
    let others = others.iter().flat_map(|other| lines(*other, down));
    let moves = others.flat_map(|(middle, to)| {
        let same = own.iter().filter(move |(own, _)| *own == middle);
        same.map(move |(_, at)| to.saturating_sub(*at))
    });
    let near = moves.filter(|by| by.saturating_abs() <= reach);
    near.min_by_key(|by| by.abs()).unwrap_or(0)
}

pub(super) fn snap_all(frame: Frame, others: &[Frame], down: bool, reach: i32) -> i32 {
    snap(&lines(frame, down), others, down, reach)
}

/// A line without a width through this frame and each other one that has a line there.
pub(super) fn guide(
    frame: Frame,
    others: &[Frame],
    down: bool,
    (middle, at): (bool, i32),
) -> Option<Frame> {
    let on = |other: &&Frame| lines(**other, down).contains(&(middle, at));
    let with = Frame::around(others.iter().filter(on).copied())?;
    let around = Frame::around([frame, with])?;
    Some(match down {
        true => Frame {
            y: at,
            height: 0,
            ..around
        },
        false => Frame {
            x: at,
            width: 0,
            ..around
        },
    })
}

/// The guides of a frame that moves. The middles show only if no edges line up.
pub(super) fn guides(frame: Frame, others: &[Frame], down: bool) -> Vec<Frame> {
    let guide = |line| guide(frame, others, down, line);
    let [start, middle, end] = lines(frame, down);
    let edges: Vec<_> = [start, end].into_iter().filter_map(guide).collect();
    match edges.is_empty() {
        true => guide(middle).into_iter().collect(),
        false => edges,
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
