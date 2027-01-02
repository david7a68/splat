//! Paths in zoomed board coordinates. A pan moves the view, never the paths.
use super::{ARROW_GAP, Selection, Slide, geometry};
use gpui::{Bounds, Pixels, Point, Window, point, px, size};
use splat_canvas::{Board, Card, Edge, Side};
use splat_gui_kit::gui::{
    kit,
    theme::{self, Density, S, Type, TypeFace, XS, colors},
};
use std::collections::HashMap;
use std::rc::Rc;

type Rect = Bounds<Pixels>;
type P = Point<Pixels>;

/// The dot at an end that moves.
pub const DOT: Pixels = px(12.);

#[derive(Clone)]
pub struct Route {
    edge: usize,
    lane: P,
    width: Pixels,
    pub controls: [P; 2],
    pub points: [P; 17],
    fits: bool,
    bounds: Rect,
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
    #[cfg(feature = "test-support")]
    pub fn for_test(curve: [P; 4]) -> Self {
        Self {
            edge: 0,
            lane: P::default(),
            width: px(0.),
            controls: [curve[1], curve[2]],
            points: std::array::from_fn(|i| on_curve(curve, i as f32 / 16.)),
            fits: false,
            bounds: Rect::default(),
        }
    }

    fn shape(&mut self, board: &Board, layout: &geometry::Layout, slide: Option<Slide>) {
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

    fn distance(&self, at: P) -> f64 {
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

    fn visit(&self, view: Rect, see: &mut impl FnMut(&Route)) {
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
    revealed: Option<usize>,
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
    fn curve_target(&self) -> Rect {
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

    fn words_at(&self, label: Rect) -> Rect {
        let width = (self.route.width - (S - XS) * 2.).min(label.size.width);
        Rect::centered_at(label.center(), size(width, Type::Small.line_px()))
    }
}

pub fn title_box(layout: &geometry::Layout, card: &Card) -> Rect {
    let mut title = layout.rect(card);
    title.size.height = title.size.height.min(Density::Read.control() + XS * 2.);
    title
}

/// Index visible rectangles so a dense canvas never compares every arrow to every card.
fn place_labels(
    lines: &mut [Line],
    board: &Board,
    layout: &geometry::Layout,
    cards: &[Card],
    view: Rect,
) {
    if lines.iter().all(|line| line.edge(board).label.is_empty()) {
        return;
    }
    let cells = |rect: Rect| {
        let cell = |p: Pixels| (p / theme::MIN_TARGET).floor() as i32;
        let xs = cell(rect.left())..=cell(rect.right());
        (cell(rect.top())..=cell(rect.bottom())).flat_map(move |y| xs.clone().map(move |x| (x, y)))
    };
    let mut taken = HashMap::new();
    let mut bodies = HashMap::new();
    let reserve = |taken: &mut HashMap<_, Rect>, rect: Rect| {
        let rect = rect.intersect(&view);
        if !rect.is_empty() {
            for cell in cells(rect) {
                taken
                    .entry(cell)
                    .and_modify(|r| *r = r.union(&rect))
                    .or_insert(rect);
            }
        }
    };
    let clear = |taken: &HashMap<_, Rect>, r: Rect| {
        !cells(r).any(|cell| taken.get(&cell).is_some_and(|used| used.intersects(&r)))
    };
    for card in cards {
        reserve(&mut taken, title_box(layout, card));
        if !card.is_group() {
            reserve(&mut bodies, layout.rect(card));
        }
    }
    let free = |taken: &HashMap<_, Rect>, r| clear(taken, r) && clear(&bodies, r);
    // A label can fit between two cards but leave no room for a handle, even at
    // the very end of the curve. Keep other parallel labels in place.
    let (to_move, fixed): (Vec<_>, Vec<_>) = lines
        .iter_mut()
        .filter(|line| !line.edge(board).label.is_empty() && line.label.intersects(&view))
        .partition(|line| {
            let margin = line.words().dilate(theme::MIN_TARGET / 2.);
            !free(&taken, line.label)
                || margin.contains(&line.route.points[0])
                || margin.contains(&line.route.points[16])
        });
    if to_move.is_empty() {
        return;
    }
    for line in fixed {
        reserve(&mut taken, line.label);
    }
    let room = view.inset(theme::FOCUS_WIDTH);
    for line in to_move {
        let size = line.label.size;
        let last = (room.bottom_right() - size.into()).max(&room.origin);
        // Place the words and their target together, before a hover reveals either handle.
        let handles = end_targets(&line.route, &ON_DOT, view, |_| false, None);
        // Without a ring the painted head is the only indication of direction.
        let heads = [0, 1].map(|i| {
            (line.heads[i] && handles[i].is_none()).then(|| {
                let tip = line.route.points[i * 16];
                let [a, b] = wings(tip, line.route.controls[i]);
                Rect::from_corners(tip.min(&a).min(&b), tip.max(&a).max(&b))
                    .dilate(theme::FOCUS_WIDTH)
            })
        });
        let clear_heads = |r: &Rect| {
            !heads
                .iter()
                .flatten()
                .any(|head| head.intersects(&line.words_at(*r)))
        };
        let clear_ends = |r: &Rect| !handles.iter().flatten().any(|hit| hit.intersects(r));
        // A gap can be near either end of the curve. If no gap can hold the words,
        // keep them near the middle and clear of titles and other labels.
        let near = [8, 7, 9, 6, 10, 5, 11, 4, 12].map(|i| line.route.points[i]);
        let ends = [3, 13, 2, 14, 1, 15].map(|i| line.route.points[i]);
        let by = [-1., 1., -2., 2.].map(|n| near[0] + point(px(0.), (size.height + XS) * n));
        // Keep a long label centred instead of sending its far end across the next card.
        let beside = [-1., 1.]
            .into_iter()
            .filter(|_| size.width <= px(ARROW_GAP as f32))
            .map(|n| near[0] + point(((size.width + theme::MIN_TARGET) / 2. + XS) * n, px(0.)));
        let place = |point| {
            let at = Rect::centered_at(point, size).origin;
            Rect::new(at.clamp(&room.origin, &last), size)
        };
        let on_curve = || near.into_iter().chain(ends).map(place).filter(clear_heads);
        let nearby = || near.into_iter().chain(by).map(place).filter(clear_heads);
        if let Some(at) = on_curve()
            .chain(
                by.into_iter()
                    .take(2)
                    .chain(beside)
                    .map(place)
                    .filter(clear_heads),
            )
            .filter(clear_ends)
            .find(|r| free(&taken, *r))
            .or_else(|| {
                // Keep the words in a gap if both rings can still show. Use the same
                // test as the drag targets, including their transparent margins.
                let gap = on_curve().find(|r| free(&taken, *r));
                if let Some(at) = gap {
                    let words = line.words_at(at);
                    let with_words =
                        end_targets(&line.route, &ON_DOT, view, |_| false, Some(words));
                    if handles
                        .iter()
                        .zip(with_words)
                        .all(|(before, after)| before.is_none() || after.is_some())
                    {
                        return gap;
                    }
                }
                nearby()
                    .filter(clear_ends)
                    .find(|r| clear(&taken, *r))
                    .or(gap)
            })
            // Keep titles clear even if a handle has to give way.
            .or_else(|| nearby().find(|r| clear(&taken, *r)))
        {
            line.label = at;
            reserve(&mut taken, at);
        }
    }
}

/// What the desktop has selected, and where the pointer is in this frame.
pub struct Highlights<'a> {
    pub arrow: Option<&'a str>,
    pub cards: Option<Selection<'a>>,
    pub mouse: P,
}

pub fn visible(
    board: &Board,
    layout: &geometry::Layout,
    view: Rect,
    slide: Option<Slide>,
    cards: &[Card],
    highlights: Highlights,
    window: &Window,
) -> Rc<Visible> {
    let mouse = highlights.mouse;
    let chosen = |id: &str| highlights.cards.is_some_and(|cards| cards.contains(id));
    let tree = layout
        .routes
        .get_or_init(|| Tree::new(board, layout, window));
    let mut lines = Vec::new();
    let room = view - layout.shift;
    let query = slide.map_or(room, |s| {
        room.union(&(room - point(px(s.dx as f32), px(s.dy as f32)) * layout.scale))
    });
    #[cfg(any(test, feature = "test-support"))]
    layout.arrow_checks.set(0);
    tree.visit(query, &mut |cached| {
        #[cfg(any(test, feature = "test-support"))]
        layout.arrow_checks.set(layout.arrow_checks.get() + 1);
        if !cached.bounds.intersects(&query) {
            return;
        }
        let mut route = cached.clone();
        let edge = &board.edges()[route.edge];
        if let Some(s) = slide
            && [&edge.from, &edge.to]
                .iter()
                .any(|id| s.position(board.card(id).unwrap()).is_some())
        {
            route.shape(board, layout, slide);
        }
        if !route.bounds.intersects(&room) {
            return;
        }
        for p in route.points.iter_mut().chain(&mut route.controls) {
            *p += layout.shift;
        }
        let active = highlights.arrow == Some(&edge.id);
        let lit = active || chosen(&edge.from) || chosen(&edge.to);
        let show = !edge.label.is_empty() && (active || route.fits);
        let width = route
            .width
            .min(view.size.width - S * 2.)
            .max(theme::MIN_TARGET);
        let label = Rect::centered_at(route.points[8], size(width, theme::MIN_TARGET));
        let line = Line {
            route,
            label,
            show,
            color: edge.color().map(theme::color),
            lit,
            heads: edge.heads(),
        };
        lines.push(line);
    });
    lines.sort_unstable_by_key(|l| l.route.edge);
    place_labels(&mut lines, board, layout, cards, view);
    let revealed = layout
        .hovered_arrow
        .take()
        .and_then(|edge| lines.binary_search_by_key(&edge, |l| l.route.edge).ok());
    let mut arrows = Visible {
        lines,
        revealed,
        hot: None,
    };
    let hover = view.contains(&mouse).then(|| arrows.hover(mouse)).flatten();
    arrows.revealed = None;
    if let Some(i) = hover {
        let line = &mut arrows.lines[i];
        if revealed == Some(i)
            || (line.show && line.label.contains(&mouse))
            || !cards
                .iter()
                .any(|c| !c.is_group() && layout.rect(c).contains(&mouse))
        {
            arrows.hot = Some(i);
            line.lit = true;
            line.show = !line.edge(board).label.is_empty();
            if line.show && !line.route.fits {
                layout.hovered_arrow.set(Some(line.route.edge));
                arrows.revealed = Some(i);
            }
        }
    }
    Rc::new(arrows)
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

impl Visible {
    /// Trace one relationship even when another line shares its port.
    pub fn endpoint(&self, board: &Board, arrow: Option<&str>, id: &str) -> bool {
        self.hot
            .map(|index| self.lines[index].edge(board))
            .or_else(|| board.edge(arrow?))
            .is_some_and(|edge| edge.from == id || edge.to == id)
    }

    /// Painted words win in draw order. Between two transparent margins,
    /// keep the label the pointer revealed on its way to the words.
    pub fn label_at(&self, at: P) -> Option<usize> {
        let mut margin = None;
        for (i, line) in self.lines.iter().enumerate().rev() {
            let revealed = self.revealed == Some(i);
            if (line.show || revealed) && line.label.contains(&at) {
                if line.words().contains(&at) {
                    return Some(i);
                }
                if revealed || margin.is_none() {
                    margin = Some(i);
                }
            }
        }
        margin
    }

    fn hit(&self, at: P) -> Option<usize> {
        if let Some(i) = self.label_at(at) {
            return Some(i);
        }
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let distance = line.route.distance(at);
                (distance <= 6. || line.curve_target().contains(&at)).then_some((i, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn pressed(&self, at: P) -> Option<&Line> {
        self.hit(at).map(|i| &self.lines[i])
    }

    /// Only hover carries a revealed label across the gap. A real target there wins.
    pub fn hover(&self, at: P) -> Option<usize> {
        self.hit(at).or_else(|| {
            self.revealed.filter(|&i| {
                let line = &self.lines[i];
                let middle = Rect::new(line.route.points[8], Default::default());
                line.label.union(&middle).contains(&at)
            })
        })
    }
}

/// From the fixed card to the moving end.
pub fn preview_curve(
    from: (Rect, Option<Side>),
    landing: Option<(Rect, Side)>,
    moved: bool,
    mouse: P,
) -> [P; 4] {
    if let Some((rect, side)) = landing {
        return curve(from, (rect, Some(side)), P::default());
    }
    let (start, dir) = end(from.0, from.1, Rect::new(mouse, Default::default()));
    let mut stop = mouse;
    if moved {
        // The dot is under the pointer, and the arrowhead points at it.
        let by = mouse - start;
        let length = by.magnitude() as f32;
        stop = start + by * (1. - f32::from(DOT) / 2. / length.max(f32::from(DOT)));
    }
    [
        start,
        start + dir * f32::from(theme::MIN_TARGET),
        start,
        stop,
    ]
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

fn on_curve([a, p, q, b]: [P; 4], t: f32) -> P {
    let u = 1. - t;
    a * (u * u * u) + p * (3. * u * u * t) + q * (3. * u * t * t) + b * (t * t * t)
}
