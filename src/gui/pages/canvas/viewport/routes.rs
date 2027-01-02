//! Paths in zoomed board coordinates. A pan moves the view, never the paths.
use super::*;
use gpui::size;
use std::collections::HashMap;
type Rect = Bounds<Pixels>;
type P = Point<Pixels>;

/// The dot at an end that moves.
pub const DOT: Pixels = px(12.);

#[derive(Clone)]
pub struct Route {
    pub(super) edge: usize,
    pub(super) lane: P,
    pub(super) width: Pixels,
    pub controls: [P; 2],
    pub points: [P; 17],
    pub(super) fits: bool,
    pub(super) bounds: Rect,
}

pub fn end(rect: Rect, side: Option<Side>, other: Rect) -> (P, P) {
    let d = other.center() - rect.center();
    let side = side.unwrap_or_else(|| {
        Side::facing(
            d.x.into(),
            d.y.into(),
            (rect.size.width + other.size.width).into(),
            (rect.size.height + other.size.height).into(),
        )
    });
    let c = rect.center();
    match side {
        Side::Left => (point(rect.left(), c.y), point(px(-1.), px(0.))),
        Side::Right => (point(rect.right(), c.y), point(px(1.), px(0.))),
        Side::Top => (point(c.x, rect.top()), point(px(0.), px(-1.))),
        Side::Bottom => (point(c.x, rect.bottom()), point(px(0.), px(1.))),
    }
}

/// The ends of an arrow and its two control points.
pub fn curve(from: (Rect, Option<Side>), to: (Rect, Option<Side>), lane: P) -> [P; 4] {
    let (a, da) = end(from.0, from.1, to.0);
    let (b, db) = end(to.0, to.1, from.0);
    let d = b - a;
    let reach = (d.magnitude() as f32 * 0.4).clamp(12., 180.);
    let push = if d.x.abs() >= d.y.abs() {
        point(px(0.), lane.y)
    } else {
        point(lane.x, px(0.))
    } * (4. / 3.);
    [a, a + da * reach + push, b + db * reach + push, b]
}

impl Route {
    pub(super) fn shape(&mut self, board: &Board, layout: &geometry::Layout, slide: Option<Slide>) {
        let edge = &board.edges()[self.edge];
        let card = |id: &str| {
            let card = board.card(id).unwrap();
            let mut r = layout.rect(card) - layout.shift;
            if let Some(at) = slide.and_then(|s| s.position(card)) {
                r.origin = point(px(at.0 as f32), px(at.1 as f32)) * layout.scale;
            }
            r
        };
        let from = (card(&edge.from), edge.from_side);
        let to = (card(&edge.to), edge.to_side);
        let [a, p, q, b] = curve(from, to, self.lane);
        self.controls = [p, q];
        self.points = std::array::from_fn(|i| on_curve([a, p, q, b], i as f32 / 16.));
        self.fits = self.length() >= f64::from(f32::from(self.width + S));
        let first = self.points[0];
        let (lo, hi) = self
            .points
            .iter()
            .fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        self.bounds = Rect::from_corners(lo, hi).dilate(theme::MIN_TARGET / 2.);
        if self.fits {
            let half = point(self.width, theme::MIN_TARGET) * 0.5;
            self.bounds = self.bounds.union(&Rect::from_corners(
                self.points[8] - half,
                self.points[8] + half,
            ));
        }
    }

    fn length(&self) -> f64 {
        let steps = self.points.windows(2);
        steps.map(|p| (p[0] - p[1]).magnitude()).sum()
    }

    /// The point on the curve at this distance from its start or its end.
    fn along(&self, start: bool, mut distance: f64) -> P {
        let mut points = self.points;
        if !start {
            points.reverse();
        }
        for p in points.windows(2) {
            let step = p[1] - p[0];
            let length = step.magnitude();
            if length >= distance {
                return p[0] + step * (distance / length.max(0.01)) as f32;
            }
            distance -= length;
        }
        points[16]
    }

    /// The visible part nearest the middle. A long segment can cross the
    /// entire window between two samples, even with both cards out of view.
    fn anchor(&self, room: Rect) -> Option<P> {
        if room.is_empty() {
            return None;
        }
        let middle = self.points[8];
        if room.contains(&middle) {
            return Some(middle);
        }
        let nearest = self
            .points
            .iter()
            .copied()
            .filter(|p| room.contains(p))
            .min_by(|a, b| {
                (*a - middle)
                    .magnitude()
                    .total_cmp(&(*b - middle).magnitude())
            });
        nearest.or_else(|| {
            self.points.windows(2).find_map(|pair| {
                let (a, d) = (pair[0], pair[1] - pair[0]);
                let (mut first, mut last) = (0_f32, 1_f32);
                for (start, step, low, high) in [
                    (a.x, d.x, room.left(), room.right()),
                    (a.y, d.y, room.top(), room.bottom()),
                ] {
                    if step == Pixels::ZERO {
                        if start < low || start > high {
                            return None;
                        }
                        continue;
                    }
                    let (lo, hi) = ((low - start) / step, (high - start) / step);
                    first = first.max(lo.min(hi));
                    last = last.min(lo.max(hi));
                }
                (first <= last).then(|| a + d * ((first + last) / 2.))
            })
        })
    }

    pub(super) fn distance(&self, at: P) -> f64 {
        self.points
            .windows(2)
            .map(|p| {
                let d = p[1] - p[0];
                let r = at - p[0];
                let dot =
                    |a: P, b: P| f32::from(a.x) * f32::from(b.x) + f32::from(a.y) * f32::from(b.y);
                let t = (dot(r, d) / dot(d, d).max(0.01)).clamp(0., 1.);
                (d * t - r).magnitude()
            })
            .fold(f64::INFINITY, f64::min)
    }
}

// Partition the boxes once. An arrow may cross the view with both cards off screen.
pub(super) struct Tree {
    // File order gives reveal and Undo direct access to the very same paths as paint.
    routes: Vec<Route>,
    root: Region,
}

struct Region {
    bounds: Rect,
    children: Children,
}

enum Children {
    Pair(Box<[Region; 2]>),
    Routes(Vec<usize>),
}

impl Tree {
    pub(super) fn new(board: &Board, layout: &geometry::Layout, window: &Window) -> Self {
        let mut pairs = HashMap::<_, Vec<_>>::new();
        let mut routes = Vec::with_capacity(board.edges().len());
        for (edge, e) in board.edges().iter().enumerate() {
            let mut key = [&e.from, &e.to];
            key.sort();
            pairs.entry(key).or_default().push(edge);
            routes.push(Route {
                edge,
                lane: P::default(),
                width: kit::measure::width(window, Type::Small, &e.label) + S * 2.,
                controls: Default::default(),
                points: Default::default(),
                fits: false,
                bounds: Default::default(),
            });
        }
        for pair in pairs.values() {
            let gap = theme::MIN_TARGET + XS;
            let step = point(
                pair.iter()
                    .map(|&i| routes[i].width + XS)
                    .max()
                    .unwrap()
                    .max(gap),
                gap,
            );
            for (n, &i) in pair.iter().enumerate() {
                routes[i].lane = step * (n as f32 - (pair.len() - 1) as f32 / 2.);
                routes[i].shape(board, layout, None);
            }
        }
        let root = Region::split(&routes, (0..routes.len()).collect());
        Self { routes, root }
    }

    pub(super) fn bounds(&self) -> Rect {
        self.root.bounds
    }

    pub(super) fn visit(&self, view: Rect, see: &mut impl FnMut(&Route)) {
        self.root.visit(view, &mut |index| see(&self.routes[index]));
    }

    /// No motion when a segment is already in sight, even on a very long line.
    pub(super) fn reveal(&self, index: usize, room: Rect) -> Option<P> {
        let route = self.routes.get(index)?;
        if room.is_empty() {
            return None;
        }
        if route.anchor(room).is_some() {
            return Some(P::default());
        }
        route
            .points
            .into_iter()
            .map(|p| p.clamp(&room.origin, &room.bottom_right()) - p)
            .min_by(|a, b| a.magnitude().total_cmp(&b.magnitude()))
    }
}

impl Region {
    fn split(routes: &[Route], mut indices: Vec<usize>) -> Self {
        let bounds = indices
            .iter()
            .map(|&i| routes[i].bounds)
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default();
        let children = if indices.len() <= 8 {
            Children::Routes(indices)
        } else {
            let mid = indices.len() / 2;
            indices.select_nth_unstable_by_key(mid, |&i| {
                let p = routes[i].points[8];
                if bounds.size.width > bounds.size.height {
                    p.x
                } else {
                    p.y
                }
            });
            let right = indices.split_off(mid);
            Children::Pair(Box::new([
                Self::split(routes, indices),
                Self::split(routes, right),
            ]))
        };
        Self { bounds, children }
    }

    fn visit(&self, view: Rect, see: &mut impl FnMut(usize)) {
        if self.bounds.intersects(&view) {
            match &self.children {
                Children::Pair(children) => {
                    for child in children.iter() {
                        child.visit(view, see)
                    }
                }
                Children::Routes(indices) => indices.iter().copied().for_each(see),
            }
        }
    }
}

pub struct Line {
    pub route: Route,
    pub label: Rect,
    pub show: bool,
    /// The colour that the DM gave it.
    pub color: Option<gpui::Hsla>,
    /// Selected, under the pointer, or an arrow of a selected card.
    pub lit: bool,
    /// At the start and at the end.
    pub heads: [bool; 2],
}

/// Hover and presses use the same revealed label in this frame.
pub struct Visible {
    pub lines: Vec<Line>,
    pub(super) revealed: Option<usize>,
    /// The line that the pointer lights up.
    pub hot: Option<usize>,
}

impl Line {
    /// Of the line, when it is not lit.
    pub fn quiet(&self) -> gpui::Hsla {
        self.color.unwrap_or(colors().muted)
    }
    /// Of the words. The accent is readable beside any colour of the line.
    pub fn ink(&self) -> gpui::Hsla {
        if self.lit {
            colors().accent
        } else {
            self.quiet()
        }
    }
    pub fn index(&self) -> usize {
        self.route.edge
    }
    pub fn edge<'a>(&self, board: &'a Board) -> &'a Edge {
        &board.edges()[self.route.edge]
    }
    /// The curve stays clickable when hovering reveals a label away from it.
    pub(super) fn curve_target(&self) -> Rect {
        Rect::centered_at(
            self.route.points[8],
            size(theme::MIN_TARGET, theme::MIN_TARGET),
        )
    }

    pub fn target(&self) -> Rect {
        if self.show {
            self.label
        } else {
            self.curve_target()
        }
    }

    /// Keep the menu and its bar together when the midpoint leaves the board.
    pub fn actions_at(&self, view: Rect) -> Option<Rect> {
        let room = view.inset(S);
        let target = self.target();
        if room.contains(&target.center()) {
            return Some(target);
        }
        let anchor = self.route.anchor(room)?;
        Some(Rect::centered_at(anchor, self.curve_target().size))
    }

    /// The Small line has XS padding on each side. The press target reserves S.
    pub fn words(&self) -> Rect {
        self.words_at(self.label)
    }

    pub(super) fn words_at(&self, label: Rect) -> Rect {
        let width = (self.route.width - (S - XS) * 2.).min(label.size.width);
        Rect::centered_at(label.center(), size(width, Type::Small.line_px()))
    }
}

pub fn title_box(layout: &geometry::Layout, card: &Card) -> Rect {
    let mut title = layout.rect(card);
    title.size.height = title.size.height.min(Density::Read.control() + XS * 2.);
    title
}

pub fn wings(tip: P, from: P) -> [P; 2] {
    let d = tip - from;
    let back = d * (f32::from(S) / (d.magnitude() as f32).max(0.01));
    let wing = point(-back.y, back.x) * 0.6;
    [tip - back + wing, tip - back - wing]
}

/// The side of a card nearest to a point in it.
pub fn side_at(rect: Rect, at: P) -> Side {
    let sides = [
        (at.x - rect.left(), Side::Left),
        (rect.right() - at.x, Side::Right),
        (at.y - rect.top(), Side::Top),
        (rect.bottom() - at.y, Side::Bottom),
    ];
    let nearest = sides.into_iter().min_by_key(|(distance, _)| *distance);
    nearest.expect("four sides").1
}

/// From the card to the middle of a ring that is clear of the dot of the card.
pub const PAST_DOT: [f64; 1] = [36.];
/// Nearer to the card, where the ring takes the place of the dot.
pub const ON_DOT: [f64; 7] = [12., 10., 8., 6., 4., 2., 0.];

/// The whole targets at the start and the end of an arrow, inside the board and apart from each
/// other. Beside the card, the arrowhead and the title of the card stay clear. On a short arrow a
/// target goes nearer to its card.
pub fn end_targets(
    route: &Route,
    distances: &[f64],
    view: Rect,
    blocked: impl Fn(&Rect) -> bool,
    words: Option<Rect>,
) -> [Option<Rect>; 2] {
    let square = |at, side| Rect::centered_at(at, size(side, side));
    let half = route.length() / 2.;
    let spots = |start| {
        let mut spots = Vec::new();
        for (step, &by) in distances.iter().enumerate() {
            // Past the middle, a target would stand at the other end.
            if by > half {
                continue;
            }
            let at = square(route.along(start, by), theme::MIN_TARGET);
            if !at.intersects(&view) {
                continue;
            }
            spots.push((step, inside(at, view)));
        }
        spots
    };
    let apart = |a: &(usize, Rect), b: &(usize, Rect)| !a.1.inset(px(0.5)).intersects(&b.1);
    let [mut starts, mut ends] = [true, false].map(spots);
    let both = !starts.is_empty() && !ends.is_empty();
    if both && !starts.iter().any(|a| ends.iter().any(|b| apart(a, b))) {
        // Too short for two, also when something else is in the way of one.
        return [None; 2];
    }
    for spots in [&mut starts, &mut ends] {
        // Prefer a whole target clear of the label. In a tight gap the transparent
        // margin may reach this arrow’s words, but the ring must never do so.
        spots.retain_mut(|(step, at)| {
            if blocked(at) {
                return false;
            }
            if let Some(words) = words.filter(|r| r.intersects(at)) {
                *step += distances.len();
                return !words.intersects(&square(at.center(), DOT));
            }
            true
        });
    }
    if starts.is_empty() || ends.is_empty() {
        let best = |spots: Vec<(usize, Rect)>| spots.into_iter().min_by_key(|s| s.0).map(|s| s.1);
        return [best(starts), best(ends)];
    }
    let pairs = starts.iter().flat_map(|a| ends.iter().map(move |b| (a, b)));
    pairs
        .filter(|(a, b)| apart(a, b))
        .min_by_key(|(a, b)| (a.0.max(b.0), a.0 + b.0))
        .map_or([None; 2], |(a, b)| [Some(a.1), Some(b.1)])
}

/// The place of the words while an end moves: near the middle of the curve or else above or below
/// it, inside the board and clear of the dot.
pub fn label_place(curve: [P; 4], size: gpui::Size<Pixels>, dot: Rect, view: Rect) -> Rect {
    let near = [8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14];
    let on_curve = near.map(|i| Rect::centered_at(on_curve(curve, i as f32 / 16.), size));
    let middle = inside(on_curve[0], view);
    let rows = [0., -1., 1., -2., 2., -3., 3.];
    let rows = rows.map(|n| inside(middle + point(px(0.), (size.height + XS) * n), view));
    let mut places = on_curve.into_iter().chain(rows);
    places
        .find(|at| inside(*at, view) == *at && !at.intersects(&dot))
        .unwrap_or(middle)
}

/// Over a card, the dot stands beside it as after the drop.
pub fn landing_dot([_, _, q, b]: [P; 4]) -> P {
    b + unit(q - b) * f32::from(theme::MIN_TARGET / 2.)
}

/// Move a part that the edge of the board would cut.
pub fn inside(rect: Rect, view: Rect) -> Rect {
    let last = (view.bottom_right() - rect.size.into()).max(&view.origin);
    Rect::new(rect.origin.clamp(&view.origin, &last), rect.size)
}

pub fn unit(d: P) -> P {
    d * (1. / (d.magnitude() as f32).max(0.01))
}

pub(super) fn on_curve([a, p, q, b]: [P; 4], t: f32) -> P {
    let u = 1. - t;
    a * (u * u * u) + p * (3. * u * u * t) + q * (3. * u * t * t) + b * (t * t * t)
}
