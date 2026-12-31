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

/// The frame around the cards that move.
#[derive(Clone, Copy)]
pub(super) struct Held {
    pub frame: Frame,
    /// Whether the right and the bottom edge are where the DM sees them.
    pub whole: (bool, bool),
}

impl Held {
    fn moved(self, by: i32, down: bool) -> Self {
        let mut frame = self.frame;
        let at = if down { &mut frame.y } else { &mut frame.x };
        *at = at.saturating_add(by);
        Self { frame, ..self }
    }

    fn whole(self, down: bool) -> bool {
        if down { self.whole.1 } else { self.whole.0 }
    }

    /// The start, the middle and the end.
    fn lines(self, down: bool) -> impl Iterator<Item = Line> + use<> {
        let (at, size) = match down {
            true => (self.frame.y, self.frame.height),
            false => (self.frame.x, self.frame.width),
        };
        let line = |by, middle| Line {
            at: at.saturating_add(by),
            middle,
        };
        let all = [line(0, false), line(size / 2, true), line(size, false)];
        all.into_iter().take(if self.whole(down) { 3 } else { 1 })
    }
}

impl Neighbours {
    /// The frame that the DM sees.
    pub(super) fn drawn(&self, frame: Frame) -> Frame {
        Frame {
            width: frame.width.max(self.least),
            height: frame.height.max(self.least),
            ..frame
        }
    }

    pub(super) fn held(&self, frame: Frame, drawn: Frame) -> Held {
        let whole = (drawn.width == frame.width, drawn.height == frame.height);
        Held { frame, whole }
    }

    fn lines(&self, frame: Frame, down: bool) -> impl Iterator<Item = Line> + use<> {
        self.held(frame, self.drawn(frame)).lines(down)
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
        self.least_move(own, down).unwrap_or(0)
    }

    fn least_move(&self, own: impl IntoIterator<Item = Line>, down: bool) -> Option<i32> {
        let moves = own.into_iter().flat_map(move |own| {
            let others = self
                .frames
                .iter()
                .flat_map(move |frame| self.lines(*frame, down));
            let others = others.filter(move |line| line.middle == own.middle);
            others.map(move |line| line.at.saturating_sub(own.at))
        });
        let near = moves.filter(|by| by.saturating_abs() <= self.reach);
        near.min_by_key(|by| by.abs())
    }

    /// The least move of a whole frame, to a line or to a gap. A gap counts only if it shows there.
    pub(super) fn snap_all(&self, held: Held, down: bool) -> i32 {
        let line = self.least_move(held.lines(down), down);
        let mut gaps = self.beside(held, down).moves();
        gaps.retain(|by| {
            let by = by.saturating_abs();
            by <= self.reach && line.is_none_or(|line| by < line.abs())
        });
        gaps.sort_by_key(|by| by.abs());
        let shows = |by: &i32| !self.beside(held.moved(*by, down), down).guides().is_empty();
        gaps.into_iter().find(shows).or(line).unwrap_or(0)
    }

    /// The frames before and after this one in its row, or in its column.
    fn beside(&self, held: Held, down: bool) -> Beside<'_> {
        let frame = held.frame;
        let own = Span::of(frame, down);
        let across = Span::of(frame, !down);
        let row: Vec<_> = (self.frames.iter())
            .filter(|other| Span::of(**other, !down).meets(across).is_some())
            .map(|other| (Span::of(*other, down), *other))
            .filter(|(span, _)| span.size() >= self.least)
            .collect();
        let meets = |one: Frame, other: Frame| {
            let across = Span::of(one, !down).meets(Span::of(other, !down));
            across.is_some()
        };
        let last = |to: i32, of: Frame| {
            let before = row.iter().filter(|(span, _)| span.end <= to);
            let before = before.filter(|(_, other)| meets(*other, of));
            before.max_by_key(|(span, _)| span.end).copied()
        };
        let next = |from: i32, of: Frame| {
            let after = row.iter().filter(|(span, _)| span.start >= from);
            let after = after.filter(|(_, other)| meets(*other, of));
            after.min_by_key(|(span, _)| span.start).copied()
        };
        // A frame that is only just over the edge of another one is still beside it.
        let whole = held.whole(down);
        let before = last(own.start.saturating_add(self.reach), frame).filter(|_| whole);
        let after = next(own.end.saturating_sub(self.reach), frame).filter(|_| whole);
        Beside {
            near: self,
            own: (own, frame),
            down,
            before,
            after,
            last: before.and_then(|(span, before)| last(span.start, before)),
            next: after.and_then(|(span, after)| next(span.end, after)),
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
    pub(super) fn guides(&self, held: Held, down: bool) -> Vec<Frame> {
        let of = |middle| {
            let lines = held.lines(down);
            let lines = lines.filter(move |line| line.middle == middle);
            lines
                .filter_map(|line| self.guide(held.frame, down, line))
                .collect()
        };
        let edges: Vec<_> = of(false);
        let mut guides = if edges.is_empty() { of(true) } else { edges };
        guides.extend(self.beside(held, down).guides());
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
struct Beside<'a> {
    near: &'a Neighbours,
    own: Placed,
    down: bool,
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

impl Beside<'_> {
    /// To the gap that a new card gets, to the gap that the row has already, and to the middle.
    fn moves(&self) -> Vec<i32> {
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
        after_last.chain(before_next).chain(middle).collect()
    }

    /// The gap between two frames of one row, with where its line goes. No other card is in it.
    fn open(&self, from: Option<Placed>, to: Option<Placed>) -> Option<(i32, Frame)> {
        let size = gap(from, to)?;
        let ((before, one), (after, other)) = from.zip(to)?;
        let across = Span::of(one, !self.down).meets(Span::of(other, !self.down))?;
        let room = Span {
            start: before.end,
            end: after.start,
        };
        let inside = |frame: &Frame| {
            let frame = self.near.drawn(*frame);
            Span::of(frame, self.down).meets(room).is_some()
                && Span::of(frame, !self.down).meets(across).is_some()
        };
        if self.near.frames.iter().any(inside) {
            return None;
        }
        let at = across.start.saturating_add(across.size() / 2);
        Some((size, self.line(before.end, at, size, 0)))
    }

    fn line(&self, along: i32, across: i32, long: i32, wide: i32) -> Frame {
        match self.down {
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
        }
    }

    /// A line across each gap that is the same as another one, or that a new card gets.
    fn guides(&self) -> Vec<Frame> {
        let own = Some(self.own);
        let last = self.open(self.last, self.before);
        let left = self.open(self.before, own);
        let right = self.open(own, self.after);
        let next = self.open(self.after, self.next);
        let size = |gap: Option<(i32, Frame)>| gap.map(|(size, _)| size);
        let usual = |gap| size(gap) == Some(GAP) || !self.down && size(gap) == Some(ARROW_GAP);
        // The middle of an odd space is one unit off.
        let same = |one, other, off| {
            let sizes = size(one).zip(size(other));
            sizes.is_some_and(|(one, other)| (one - other).abs() <= off)
        };
        let middle = same(left, right, 1);
        let after_last = same(last, left, 0);
        let before_next = same(next, right, 0);
        let lines = [
            (after_last, last),
            (middle || after_last || usual(left), left),
            (middle || before_next || usual(right), right),
            (before_next, next),
        ];
        let shown = lines
            .into_iter()
            .filter_map(|(shown, gap)| gap.filter(|_| shown));
        // The marks at its ends tell it from an arrow.
        let mark = self.near.reach;
        let marked = shown.flat_map(|(size, line)| {
            let (from, at) = match self.down {
                true => (line.y, line.x),
                false => (line.x, line.y),
            };
            let mark = |along| self.line(along, at.saturating_sub(mark), 0, mark * 2);
            [line, mark(from), mark(from.saturating_add(size))]
        });
        marked.collect()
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
