//! Where cards line up: the snap of a drag, and the commands for several cards.
use super::{ARROW_GAP, GAP};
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
        self.least_move(self.moves(own, down))
    }

    fn moves(&self, own: impl IntoIterator<Item = Line>, down: bool) -> impl Iterator<Item = i32> {
        own.into_iter().flat_map(move |own| {
            let others = self
                .frames
                .iter()
                .flat_map(move |frame| self.lines(*frame, down));
            let others = others.filter(move |line| line.middle == own.middle);
            others.map(move |line| line.at.saturating_sub(own.at))
        })
    }

    fn least_move(&self, moves: impl Iterator<Item = i32>) -> i32 {
        let near = moves.filter(|by| by.saturating_abs() <= self.reach);
        near.min_by_key(|by| by.abs()).unwrap_or(0)
    }

    /// The least move of a whole frame, to a line or to a gap.
    pub(super) fn snap_all(&self, frame: Frame, down: bool) -> i32 {
        let lines = self.moves(self.lines(frame, down), down);
        self.least_move(lines.chain(self.beside(frame, down).moves()))
    }

    /// The frames before and after this one in its row, or in its column.
    fn beside(&self, frame: Frame, down: bool) -> Beside {
        let own = Span::of(frame, down);
        let across = Span::of(frame, !down);
        let row: Vec<_> = (self.frames.iter())
            .filter(|other| Span::of(**other, !down).meets(across).is_some())
            .map(|other| (Span::of(*other, down), *other))
            .filter(|(span, _)| span.size() >= self.least)
            .collect();
        let last = |to: i32| {
            let before = row.iter().filter(move |(span, _)| span.end <= to);
            before.max_by_key(|(span, _)| span.end).copied()
        };
        let next = |from: i32| {
            let after = row.iter().filter(move |(span, _)| span.start >= from);
            after.min_by_key(|(span, _)| span.start).copied()
        };
        // A frame that is only just over the edge of another one is still beside it.
        let small = own.size() < self.least;
        let before = last(own.start.saturating_add(self.reach)).filter(|_| !small);
        let after = next(own.end.saturating_sub(self.reach)).filter(|_| !small);
        Beside {
            own: (own, frame),
            down,
            mark: self.reach,
            before,
            after,
            last: before.and_then(|(span, _)| last(span.start)),
            next: after.and_then(|(span, _)| next(span.end)),
        }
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
        let mut guides = if edges.is_empty() { of(true) } else { edges };
        guides.extend(self.beside(frame, down).guides());
        guides
    }
}

/// The two ends of a frame on one axis.
#[derive(Clone, Copy)]
struct Span {
    start: i32,
    end: i32,
}

impl Span {
    fn of(frame: Frame, down: bool) -> Self {
        let (start, end) = match down {
            true => (frame.y, frame.bottom()),
            false => (frame.x, frame.right()),
        };
        Self { start, end }
    }

    fn size(self) -> i32 {
        self.end.saturating_sub(self.start)
    }

    fn meets(self, other: Self) -> Option<Self> {
        let (start, end) = (self.start.max(other.start), self.end.min(other.end));
        (start < end).then_some(Self { start, end })
    }
}

type Placed = (Span, Frame);

/// A frame that moves, and the two frames on each side of it.
struct Beside {
    own: Placed,
    down: bool,
    /// Half the length of a mark at the end of a gap.
    mark: i32,
    last: Option<Placed>,
    before: Option<Placed>,
    after: Option<Placed>,
    next: Option<Placed>,
}

/// The space from one frame to the next, if they stand apart.
fn gap(from: Option<Placed>, to: Option<Placed>) -> Option<i32> {
    let gap = to?.0.start.saturating_sub(from?.0.end);
    (gap > 0).then_some(gap)
}

impl Beside {
    /// To the gap that a new card gets, to the gap that the row has already, and to the middle.
    fn moves(&self) -> impl Iterator<Item = i32> + use<> {
        let own = self.own.0;
        let start = |at: i32| at.saturating_sub(own.start);
        let end = |at: i32| at.saturating_sub(own.end);
        let arrow = (!self.down).then_some(ARROW_GAP);
        let after_last = self.before.into_iter().flat_map(move |(before, _)| {
            let gaps = [Some(GAP), arrow, gap(self.last, self.before)];
            gaps.into_iter()
                .flatten()
                .map(move |gap| start(before.end.saturating_add(gap)))
        });
        let before_next = self.after.into_iter().flat_map(move |(after, _)| {
            let gaps = [Some(GAP), arrow, gap(self.after, self.next)];
            gaps.into_iter()
                .flatten()
                .map(move |gap| end(after.start.saturating_sub(gap)))
        });
        let room = gap(self.before, self.after).filter(|room| *room > own.size());
        let middle = room.zip(self.before);
        let middle = middle
            .map(|(room, (before, _))| start(before.end.saturating_add((room - own.size()) / 2)));
        let all: Vec<_> = after_last.chain(before_next).chain(middle).collect();
        all.into_iter()
    }

    /// A line across each gap that is the same as another one, or that a new card gets.
    fn guides(&self) -> Vec<Frame> {
        let own = Some(self.own);
        let (left, right) = (gap(self.before, own), gap(own, self.after));
        let usual = |gap| gap == Some(GAP) || !self.down && gap == Some(ARROW_GAP);
        // The middle of an odd space is one unit off.
        let same = |one: Option<i32>, other: Option<i32>, off| {
            one.zip(other)
                .is_some_and(|(one, other)| (one - other).abs() <= off)
        };
        let middle = same(left, right, 1);
        let after_last = same(gap(self.last, self.before), left, 0);
        let before_next = same(gap(self.after, self.next), right, 0);
        let lines = [
            (after_last, self.last, self.before),
            (middle || after_last || usual(left), self.before, own),
            (middle || before_next || usual(right), own, self.after),
            (before_next, self.after, self.next),
        ];
        let line = |(shown, from, to): (bool, Option<Placed>, Option<Placed>)| {
            let ((from, one), (to, other)) = from.zip(to).filter(|_| shown)?;
            let across = Span::of(one, !self.down).meets(Span::of(other, !self.down));
            // Cards of one row can each reach another part of the frame that moves.
            let across = across.unwrap_or(Span::of(one, !self.down));
            let at = across.start.saturating_add(across.size() / 2);
            let size = to.start.saturating_sub(from.end);
            // The marks at its ends tell it from an arrow.
            let mark = |along: i32| (along, at.saturating_sub(self.mark), 0, self.mark * 2);
            let lines = [(from.end, at, size, 0), mark(from.end), mark(to.start)];
            Some(lines.map(|(along, across, long, wide)| match self.down {
                true => Frame {
                    x: across,
                    y: along,
                    width: wide,
                    height: long,
                },
                false => Frame {
                    x: along,
                    y: across,
                    width: long,
                    height: wide,
                },
            }))
        };
        lines.into_iter().filter_map(line).flatten().collect()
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
