//! Where cards line up: the snap of a drag, and the commands for several cards.
use super::{ARROW_GAP, Axes, GAP, Slide, resized};
use splat_canvas::{Board, Card, Frame};
use std::collections::BTreeMap;

/// A line of a frame on one axis. A middle snaps to a middle only.
#[derive(Clone, Copy, PartialEq)]
struct Line {
    at: i32,
    middle: bool,
}

/// The frames that a card can line up with, in file units at the zoom of the view.
#[derive(Default)]
pub struct Neighbours {
    pub frames: Vec<Frame>,
    /// How near is near.
    pub reach: i32,
    /// A smaller card is drawn larger than it is, from its left and top edges. Its other lines
    /// are not where the DM sees them.
    pub least: i32,
}

/// The frame around the cards that move.
#[derive(Clone, Copy)]
struct Held {
    frame: Frame,
    /// Whether the right and the bottom edge are where the DM sees them.
    whole: (bool, bool),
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
    /// Snap the frame of all moving cards, except along a locked axis.
    pub fn landing(
        &self,
        board: &Board,
        slide: Slide,
        to: (i32, i32),
        free: [bool; 2],
    ) -> ((i32, i32), Vec<Frame>) {
        let card = slide.lead;
        let around = slide.around(board, |frame| frame);
        let drawn = slide.around(board, |frame| self.drawn(frame));
        let around = self.held(around, drawn);
        let frame = |to: (i32, i32)| Held {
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
                .saturating_add(self.snap_all(frame((held.0, y)), false)),
            false => held.0,
        };
        let down = |x| match free[1] {
            true => held
                .1
                .saturating_add(self.snap_all(frame((x, held.1)), true)),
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
        let to = settled.unwrap_or_else(|| (across(held.1), held.1));
        let axes = [false, true]
            .into_iter()
            .zip(free)
            .filter(|(_, free)| *free);
        let guides = axes.flat_map(|(down, _)| self.guides(frame(to), down));
        (to, guides.collect())
    }

    /// Snap the edges that move and show their guides at the final size.
    pub fn resize(&self, card: &Card, axes: Axes, by: (i32, i32)) -> ((i32, i32), Vec<Frame>) {
        let mut guides = Vec::new();
        let axis = |down| if down { axes.1 } else { axes.0 };
        let frame = |by: (i32, i32)| resized(card, axes, by.0, by.1);
        let edge = |by, down| self.edge(frame(by), down, axis(down));
        // A snap must not make the card so small that its edge is no longer where it is drawn.
        let snapped = |by: (i32, i32), down| {
            let more = self.snap(edge(by, down), down);
            let to = match down {
                true => (by.0, by.1.saturating_add(more)),
                false => (by.0.saturating_add(more), by.1),
            };
            edge(to, down).map_or(by, |_| to)
        };
        let by = snapped(snapped(by, false), true);
        let frame = frame(by);
        for down in [false, true] {
            let edge = self.edge(frame, down, axis(down));
            guides.extend(edge.and_then(|edge| self.guide(frame, down, edge)));
        }

        (by, guides)
    }

    /// The frame that the DM sees.
    fn drawn(&self, frame: Frame) -> Frame {
        Frame {
            width: frame.width.max(self.least),
            height: frame.height.max(self.least),
            ..frame
        }
    }

    fn held(&self, frame: Frame, drawn: Frame) -> Held {
        let whole = (drawn.width == frame.width, drawn.height == frame.height);
        Held { frame, whole }
    }

    fn lines(&self, frame: Frame, down: bool) -> impl Iterator<Item = Line> + use<> {
        self.held(frame, self.drawn(frame)).lines(down)
    }

    /// The edge that a resize moves.
    fn edge(&self, frame: Frame, down: bool, axis: i32) -> Option<Line> {
        let mut lines = self.lines(frame, down);
        match axis {
            0 => None,
            -1 => lines.next(),
            _ => lines.nth(2),
        }
    }

    /// The least move that puts one of these lines on a line of another frame.
    fn snap(&self, own: impl IntoIterator<Item = Line>, down: bool) -> i32 {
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
    fn snap_all(&self, held: Held, down: bool) -> i32 {
        let line = self.least_move(held.lines(down), down);
        let mut gaps = self.beside(held, down).moves();
        gaps.retain(|by| {
            let by = by.saturating_abs();
            by <= self.reach && line.is_none_or(|line| by < line.abs())
        });
        gaps.sort_by_key(|by| (by.abs(), *by));
        gaps.dedup();
        let shows = |by: &i32| !self.beside(held.moved(*by, down), down).guides().is_empty();
        gaps.into_iter().find(shows).or(line).unwrap_or(0)
    }

    /// The other frames of the row of this one, or of its column.
    fn beside(&self, held: Held, down: bool) -> Beside<'_> {
        let own = Placed::of(held, down);
        let others = self.frames.iter().map(|frame| {
            let drawn = self.drawn(*frame);
            Placed::of(self.held(*frame, drawn), down)
        });
        Beside {
            near: self,
            own,
            down,
            row: others.filter(|other| other.meets(own).is_some()).collect(),
        }
    }

    /// A line without a width through this frame and each other one that has a line there.
    fn guide(&self, frame: Frame, down: bool, line: Line) -> Option<Frame> {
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
    fn guides(&self, held: Held, down: bool) -> Vec<Frame> {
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

/// A frame on the axis of a gap.
#[derive(Clone, Copy)]
struct Placed {
    along: Span,
    across: Span,
    /// Whether its end is where the DM sees it. Its start always is.
    whole: bool,
}

impl Placed {
    fn of(held: Held, down: bool) -> Self {
        Self {
            along: Span::of(held.frame, down),
            across: Span::of(held.frame, !down),
            whole: held.whole(down),
        }
    }

    /// The part of the row that both are in.
    fn meets(self, other: Self) -> Option<Span> {
        self.across.meets(other.across)
    }

    /// The space from this frame to the next, if they stand apart.
    fn gap(self, to: Self) -> Option<i32> {
        let gap = to.along.start.saturating_sub(self.along.end);
        (gap > 0).then_some(gap)
    }
}

/// A gap that can show: its size, and the line across it.
type Gap = (i32, Frame);

/// A frame that moves, and the others of its row.
struct Beside<'a> {
    near: &'a Neighbours,
    own: Placed,
    down: bool,
    row: Vec<Placed>,
}

impl Beside<'_> {
    /// A frame that is only just over the edge of another one is still beside it.
    fn before(&self) -> impl Iterator<Item = Placed> {
        let to = self.own.along.start.saturating_add(self.near.reach);
        let row = self.row.iter().copied();
        row.filter(move |other| other.along.end <= to)
    }

    fn after(&self) -> impl Iterator<Item = Placed> {
        let from = self.own.along.end.saturating_sub(self.near.reach);
        let row = self.row.iter().copied();
        row.filter(move |other| other.along.start >= from)
    }

    /// The nearest frame before this one.
    fn last(&self, of: Placed) -> Option<Placed> {
        let row = self.row.iter().copied();
        let row = row.filter(|other| other.along.end <= of.along.start);
        let row = row.filter(|other| other.meets(of).is_some());
        row.max_by_key(|other| other.along.end)
    }

    fn next(&self, of: Placed) -> Option<Placed> {
        let row = self.row.iter().copied();
        let row = row.filter(|other| other.along.start >= of.along.end);
        let row = row.filter(|other| other.meets(of).is_some());
        row.min_by_key(|other| other.along.start)
    }

    /// To the gap that a new card gets, to the gap that the row has already, and to the middle.
    fn moves(&self) -> Vec<i32> {
        let own = self.own.along;
        let start = |at: i32| at.saturating_sub(own.start);
        let end = |at: i32| at.saturating_sub(own.end);
        let arrow = (!self.down).then_some(ARROW_GAP);
        let mut moves = Vec::new();
        for before in self.before() {
            let same = self.last(before).and_then(|last| last.gap(before));
            let gaps = [Some(GAP), arrow, same].into_iter().flatten();
            moves.extend(gaps.map(|gap| start(before.along.end.saturating_add(gap))));
            let rooms = self.after().filter_map(|after| before.gap(after));
            let rooms = rooms.filter(|room| *room > own.size());
            moves.extend(
                rooms.map(|room| start(before.along.end.saturating_add((room - own.size()) / 2))),
            );
        }
        for after in self.after() {
            let same = self.next(after).and_then(|next| after.gap(next));
            let gaps = [Some(GAP), arrow, same].into_iter().flatten();
            moves.extend(gaps.map(|gap| end(after.along.start.saturating_sub(gap))));
        }
        moves
    }

    /// The gap between two frames of one row. Both its ends show, and no other card is in it.
    fn open(&self, from: Placed, to: Placed) -> Option<Gap> {
        let size = from.gap(to).filter(|_| from.whole)?;
        let across = from.meets(to)?;
        let room = Span {
            start: from.along.end,
            end: to.along.start,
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
        Some((size, self.line(room.start, at, size, 0)))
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
        let own = self.own;
        let left = self.before().filter_map(|before| {
            let last = self.last(before).and_then(|last| self.open(last, before));
            Some((self.open(before, own)?, last))
        });
        let right = self.after().filter_map(|after| {
            let next = self.next(after).and_then(|next| self.open(after, next));
            Some((self.open(own, after)?, next))
        });
        let (left, right): (Vec<_>, Vec<_>) = (left.collect(), right.collect());
        let usual = |size| size == GAP || !self.down && size == ARROW_GAP;
        let shown = |side: &[(Gap, Option<Gap>)], other: &[(Gap, Option<Gap>)]| {
            let mut shown = Vec::new();
            for (gap, beyond) in side {
                let same = beyond.filter(|beyond| beyond.0 == gap.0);
                // The middle of an odd space is one unit off.
                let middle = other.iter().any(|(other, _)| (other.0 - gap.0).abs() <= 1);
                if same.is_some() || middle || usual(gap.0) {
                    shown.push(*gap);
                }
                shown.extend(same);
            }
            shown
        };
        let shown = [shown(&left, &right), shown(&right, &left)].concat();
        let shown = shown.into_iter();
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
pub enum Align {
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
    pub const ALL: [(Self, &str); 8] = [
        (Self::Left, "Left edges"),
        (Self::Centre, "Centres"),
        (Self::Right, "Right edges"),
        (Self::Top, "Top edges"),
        (Self::Middle, "Middles"),
        (Self::Bottom, "Bottom edges"),
        (Self::Across, "Space evenly across"),
        (Self::Down, "Space evenly down"),
    ];

    pub fn spaces(self) -> bool {
        matches!(self, Self::Across | Self::Down)
    }

    /// The new place of each card. The space around all of them stays the same, except where
    /// cards that overlap need more room to stand apart.
    pub fn places(self, mut cards: Vec<&Card>) -> BTreeMap<String, (i32, i32)> {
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
