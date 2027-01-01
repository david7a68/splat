//! Paths in zoomed board coordinates. A pan moves the view, never the paths.
use super::*;
use crate::canvas::Heads;
use crate::gui::pages::canvas as page;
use gpui::size;
use std::collections::HashMap;
type Rect = Bounds<Pixels>;
type P = Point<Pixels>;

/// The dot at an end that moves.
const DOT: Pixels = px(12.);

#[derive(Clone)]
struct Route {
    edge: usize,
    lane: P,
    width: Pixels,
    controls: [P; 2],
    points: [P; 17],
    fits: bool,
    bounds: Rect,
}

fn end(rect: Rect, side: Option<Side>, other: Rect) -> (P, P) {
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
fn curve(from: (Rect, Option<Side>), to: (Rect, Option<Side>), lane: P) -> [P; 4] {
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

pub(super) struct Line {
    route: Route,
    label: Rect,
    show: bool,
    /// The colour that the DM gave it.
    color: Option<gpui::Hsla>,
    /// Selected, under the pointer, or an arrow of a selected card.
    lit: bool,
    /// At the start and at the end.
    heads: [bool; 2],
}

/// Hover and presses use the same revealed label in this frame.
pub(super) struct Visible {
    pub(super) lines: Vec<Line>,
    revealed: Option<usize>,
    /// The line that the pointer lights up.
    hot: Option<usize>,
}

impl Line {
    /// Of the line, when it is not lit.
    fn quiet(&self) -> gpui::Hsla {
        self.color.unwrap_or(colors().muted)
    }
    /// Of the words. The accent is readable beside any colour of the line.
    fn ink(&self) -> gpui::Hsla {
        if self.lit {
            colors().accent
        } else {
            self.quiet()
        }
    }
    fn seen(&self, revision: Revision) -> Seen {
        let index = self.route.edge;
        Seen { revision, index }
    }
    pub(super) fn index(&self) -> usize {
        self.route.edge
    }
    pub(super) fn edge<'a>(&self, board: &'a Board) -> &'a Edge {
        &board.edges()[self.route.edge]
    }
    /// The curve stays clickable when hovering reveals a label away from it.
    fn curve_target(&self) -> Rect {
        Rect::centered_at(
            self.route.points[8],
            size(theme::MIN_TARGET, theme::MIN_TARGET),
        )
    }

    fn target(&self) -> Rect {
        if self.show {
            self.label
        } else {
            self.curve_target()
        }
    }

    /// Keep the menu and its bar together when the midpoint leaves the board.
    fn actions_at(&self, view: Rect) -> Option<Rect> {
        let room = view.inset(S);
        let target = self.target();
        if room.contains(&target.center()) {
            return Some(target);
        }
        let anchor = self.route.anchor(room)?;
        Some(Rect::centered_at(anchor, self.curve_target().size))
    }

    /// The Small line has XS padding on each side. The press target reserves S.
    fn words(&self) -> Rect {
        self.words_at(self.label)
    }

    fn words_at(&self, label: Rect) -> Rect {
        let width = (self.route.width - (S - XS) * 2.).min(label.size.width);
        Rect::centered_at(label.center(), size(width, Type::Small.line_px()))
    }
}

fn title_box(layout: &geometry::Layout, card: &Card) -> Rect {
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

pub(super) fn visible(
    root: &SplatRoot,
    layout: &geometry::Layout,
    view: Rect,
    slide: Option<Slide>,
    cards: &[Card],
    mouse: P,
    window: &Window,
) -> Rc<Visible> {
    let tab = root.pages.canvas.tab().unwrap();
    let board = &tab.board;
    let tree = layout
        .routes
        .get_or_init(|| Tree::new(board, layout, window));
    let mut lines = Vec::new();
    let room = view - layout.shift;
    let query = slide.map_or(room, |s| {
        room.union(&(room - point(px(s.dx as f32), px(s.dy as f32)) * layout.scale))
    });
    #[cfg(test)]
    layout.arrow_checks.set(0);
    tree.visit(query, &mut |cached| {
        #[cfg(test)]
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
        let active = tab.arrow() == Some(&edge.id);
        let lit = active || page::chosen(root, &edge.from) || page::chosen(root, &edge.to);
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

fn stroke(curve: [P; 4], offset: P, tint: gpui::Hsla, heads: [bool; 2], window: &mut Window) {
    stroke_as(theme::FOCUS_WIDTH, curve, offset, tint, heads, window);
}

/// An arrow that is lit keeps its own colour inside an accent outline. Without one it is accent.
fn stroke_lit(
    curve: [P; 4],
    offset: P,
    color: Option<gpui::Hsla>,
    heads: [bool; 2],
    window: &mut Window,
) {
    let accent = colors().accent;
    if color.is_some() {
        stroke_as(
            theme::FOCUS_WIDTH * 3.,
            curve,
            offset,
            accent,
            heads,
            window,
        );
    }
    stroke(curve, offset, color.unwrap_or(accent), heads, window);
}

fn wings(tip: P, from: P) -> [P; 2] {
    let d = tip - from;
    let back = d * (f32::from(S) / (d.magnitude() as f32).max(0.01));
    let wing = point(-back.y, back.x) * 0.6;
    [tip - back + wing, tip - back - wing]
}

fn stroke_as(
    width: Pixels,
    [a, p, q, b]: [P; 4],
    offset: P,
    tint: gpui::Hsla,
    heads: [bool; 2],
    window: &mut Window,
) {
    let mut path = gpui::PathBuilder::stroke(width);
    path.move_to(a + offset);
    let tip = b + offset;
    path.cubic_bezier_to(tip, p + offset, q + offset);
    for (at, from) in [(a, p), (b, q)]
        .into_iter()
        .zip(heads)
        .filter_map(|(end, head)| head.then_some(end))
    {
        let [left, right] = wings(at, from);
        path.move_to(left + offset);
        path.line_to(at + offset);
        path.line_to(right + offset);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, tint);
    }
}

pub(super) fn card_at<'a>(
    layout: &geometry::Layout,
    cards: &'a [Card],
    at: P,
    window: &Window,
) -> Option<&'a Card> {
    let card = |card: &&Card| !card.is_group() && layout.rect(card).contains(&at);
    let card = cards.iter().rfind(card);
    card.or_else(|| group_at(cards, layout, at, window))
}

pub(super) fn landing(
    drop: Stateful<Div>,
    layout: Rc<geometry::Layout>,
    cards: Rc<Vec<Card>>,
    connecting: bool,
    cx: &Context<SplatRoot>,
) -> Stateful<Div> {
    if connecting {
        return drop.on_click(
            cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
                if !matches!(event, gpui::ClickEvent::Mouse(click) if (click.up.position - click.down.position).magnitude() <= gpui::DRAG_THRESHOLD)
                    || !page::connect_mode(root)
                    || !page::at_revision(root, layout.revision)
                {
                    return;
                }
                let at = root.pages.canvas.viewport().point(event.position());
                if let Some(card) = card_at(&layout, &cards, at, window) {
                    press_card(root, &card.id, window, cx);
                } else {
                    page::cancel(root);
                }
                cx.stop_propagation();
                cx.notify();
            }),
        );
    }
    let drop = {
        let (layout, cards) = (layout.clone(), cards.clone());
        kit::drag::target_with_feedback(
            drop,
            |_: &EndDrag, _| None,
            cx.listener(move |root, drag: &EndDrag, window, cx| {
                drag.land(root, &layout, &cards, window);
                cx.notify();
            }),
        )
    };
    kit::drag::target_with_feedback(
        drop,
        |_: &Pull, _| None,
        cx.listener(move |root, from: &Pull, window, cx| {
            let mouse = window.mouse_position();
            if !matches!(root.pages.canvas.mode, Mode::Browse)
                || !root
                    .pages
                    .canvas
                    .viewport()
                    .scroll
                    .bounds()
                    .contains(&mouse)
            {
                return;
            }
            let at = root.pages.canvas.viewport().point(mouse);
            if let Err(why) = from.check(root) {
                page::error(root, why);
            } else if let Some(target) = card_at(&layout, &cards, at, window) {
                if target.id != from.source.id {
                    root.pages.canvas.select(Some(from.source.id.clone()));
                    from.connect(root, &target.id);
                }
            } else {
                from.search(root, Some(layout.position(at)));
            }
            cx.notify();
        }),
    )
}

/// One end of an arrow on its way to a card. The card of the other end stays.
#[derive(Clone)]
struct EndDrag {
    other: Drag,
    end: End,
}

impl EndDrag {
    fn land(
        &self,
        root: &mut SplatRoot,
        layout: &geometry::Layout,
        cards: &[Card],
        window: &Window,
    ) {
        let mouse = window.mouse_position();
        let state = root.pages.canvas.viewport();
        let (inside, at) = (state.scroll.bounds().contains(&mouse), state.point(mouse));
        if !inside || !matches!(root.pages.canvas.mode, Mode::Browse) {
            return;
        }
        // On empty space and on the card of its other end, the arrow goes back.
        let target = card_at(layout, cards, at, window)
            .filter(|card| card.id != self.other.id)
            .map(|card| (card.id.as_str(), side_at(layout.rect(card), at)));
        self.end.move_to(root, self.other.revision, target);
    }
}

/// The side of a card nearest to a point in it.
fn side_at(rect: Rect, at: P) -> Side {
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
const PAST_DOT: [f64; 1] = [36.];
/// Nearer to the card, where the ring takes the place of the dot.
const ON_DOT: [f64; 7] = [12., 10., 8., 6., 4., 2., 0.];

/// The whole targets at the start and the end of an arrow, inside the board and apart from each
/// other. Beside the card, the arrowhead and the title of the card stay clear. On a short arrow a
/// target goes nearer to its card.
fn end_targets(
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

/// The handles that move the ends of the selected arrow or else of the one under the pointer, and
/// their places. They stay clear of `taken`.
pub(super) fn ends(
    root: &SplatRoot,
    arrows: &Visible,
    revision: Revision,
    view: Rect,
    (of_selected, taken): (bool, &[Rect]),
    cx: &Context<SplatRoot>,
) -> (Vec<AnyElement>, Vec<Rect>) {
    let state = &root.pages.canvas;
    let tab = state.tab().unwrap();
    if !state.free() || tab.view.motion.is_some() {
        return Default::default();
    }
    let selected = tab.arrow();
    let chosen = |line: &Line| selected == Some(&line.edge(&tab.board).id);
    // A dot shows when the pointer comes near its card. Under the pointer, a ring in its place
    // would change a new arrow into a move of this one. Selection asks for the move.
    let (line, distances) = if of_selected {
        let line = arrows.lines.iter().find(|l| chosen(l));
        (line, [&PAST_DOT[..], &ON_DOT].concat())
    } else {
        let hot = arrows.hot.map(|i| &arrows.lines[i]);
        (hot.filter(|line| !chosen(line)), PAST_DOT.to_vec())
    };
    let mut handles = Vec::new();
    let mut places = Vec::new();
    if let Some(line) = line {
        // The visible words of another arrow keep the press.
        let blocked = |hit: &Rect| {
            let mut others = arrows.lines.iter().filter(|l| l.index() != line.index());
            others.any(|other| other.show && other.words().intersects(hit))
                || taken.iter().any(|other| other.intersects(hit))
        };
        let words = line.show.then(|| line.words());
        let targets = end_targets(&line.route, &distances, view, blocked, words);
        places.extend(targets.into_iter().flatten());
        let edge = line.edge(&tab.board);
        for (start, at) in [true, false].into_iter().zip(targets) {
            let Some(at) = at else { continue };
            let other = if start { &edge.to } else { &edge.from };
            let drag = EndDrag {
                other: Drag {
                    revision,
                    id: other.clone(),
                },
                end: End {
                    index: line.index(),
                    start,
                },
            };
            let arrow = line.seen(revision);
            let press = cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
                let action = match event.button {
                    MouseButton::Left => Action::press(event),
                    MouseButton::Right => Action::Menu(Some(event.position)),
                    _ => return,
                };
                arrow.act(root, action, cx);
            });
            let part = if start { "start" } else { "end" };
            let tip = line.route.points[if start { 0 } else { 16 }];
            let i = usize::from(!start);
            let handle = kit::placed(kit::h_flex(), at)
                .id(named(&format!("edge-{part}"), &edge.id))
                .occlude()
                .items_center()
                .justify_center()
                .cursor_grab()
                .on_any_mouse_down(press)
                .child(end_dot(line.heads[i], tip - line.route.controls[i]));
            #[cfg(test)]
            let handle = kit::target(
                handle,
                format!(
                    "Move the {part} of {} → {}",
                    page::title(root, &edge.from),
                    page::title(root, &edge.to)
                ),
            );
            let begin = cx.listener(|root, drag: &EndDrag, window, cx| {
                begin(root, &drag.other, Some(Pulled::Moved(drag.end)), window, cx);
            });
            handles.push(kit::drag::in_place(handle, drag, begin).into_any_element());
        }
    }
    (handles, places)
}

fn hovered(layout: &geometry::Layout, cards: &[Card], at: P) -> Option<usize> {
    cards.iter().rposition(|card| {
        !card.is_group() && layout.rect(card).dilate(theme::MIN_TARGET).contains(&at)
    })
}

/// A dot at the middle of each edge, where a new arrow starts. An arrow that is there already goes
/// under the dot, and a click on the dot still selects it. Gives the dots and their targets.
pub(super) fn handles(
    root: &SplatRoot,
    layout: &Rc<geometry::Layout>,
    cards: &Rc<Vec<Card>>,
    bar: Option<Rect>,
    (arrows, rings): (&Rc<Visible>, &[Rect]),
    window: &Window,
    cx: &Context<SplatRoot>,
) -> (Vec<AnyElement>, Vec<Rect>) {
    let mut dots = Vec::new();
    let mut places = Vec::new();
    let state = &root.pages.canvas;
    let tab = state.tab().unwrap();
    if !state.free() || tab.view.motion.is_some() {
        return (dots, places);
    }
    let view = Rect::new(P::default() - tab.view.scroll.offset(), layout.room);
    let hot = hovered(layout, cards, tab.view.point(window.mouse_position()));
    let target = theme::MIN_TARGET;
    let square = size(target, target);
    let names = cards
        .iter()
        .filter_map(|card| group_name(card, layout, window));
    let names: Vec<_> = names.collect();
    for (n, card) in cards.iter().enumerate() {
        if card.is_group() || (Some(n) != hot && tab.selected() != Some(&card.id)) {
            continue;
        }
        let rect = layout.rect(card);
        for (side, label) in [
            (Side::Top, "top"),
            (Side::Right, "right"),
            (Side::Bottom, "bottom"),
            (Side::Left, "left"),
        ] {
            let (at, d) = end(rect, Some(side), rect);
            // The dot looks the same at each edge. At the top its target keeps clear of the title.
            let outside = if matches!(side, Side::Top)
                || rect.size.height < (Density::Read.control() + S) * 2.
            {
                target / 2.
            } else {
                XS
            };
            let hit = Rect::centered_at(at + d * f32::from(outside), square);
            let shown = Rect::centered_at(at + d * f32::from(XS), size(DOT, DOT));
            // Two whole targets can touch, also after GPUI rounds them to pixels.
            let own = hit.inset(px(0.5));
            let clear = view.contains(&hit.origin)
                && view.contains(&hit.bottom_right())
                && !bar.is_some_and(|r| r.intersects(&hit))
                && !names.iter().any(|name| name.intersects(&hit))
                && !rings.iter().any(|ring| ring.intersects(&own))
                && !cards.iter().any(|other| {
                    other.id != card.id
                        && !other.is_group()
                        && layout.rect(other).intersects(&hit)
                })
                // Reserve the words even before the line lights up.
                && !arrows.lines.iter().any(|line| {
                    !line.edge(&tab.board).label.is_empty() && line.words().intersects(&hit)
                });
            if !clear {
                continue;
            }
            places.push(own);
            let revision = layout.revision;
            let seen = arrows.clone();
            let click = cx.listener(move |root, event: &gpui::ClickEvent, _, cx| {
                let at = root.pages.canvas.viewport().point(event.position());
                if let Some(arrow) = seen.pressed(at, revision) {
                    let edit = event.click_count() > 1;
                    arrow.act(root, if edit { Action::Edit } else { Action::Select }, cx);
                }
            });
            let seen = arrows.clone();
            let menu = cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
                let at = root.pages.canvas.viewport().point(event.position);
                if let Some(arrow) = seen.pressed(at, revision) {
                    arrow.act(root, Action::Menu(Some(event.position)), cx);
                }
            });
            let dot = div()
                .id(named(label, &card.id))
                .absolute()
                .occlude()
                .cursor_pointer()
                .size(target)
                .left(hit.left())
                .top(hit.top())
                .on_click(click)
                .on_mouse_down(MouseButton::Right, menu)
                .child(
                    kit::placed(div(), shown - hit.origin)
                        .rounded_full()
                        .bg(colors().accent)
                        .border(theme::FOCUS_WIDTH)
                        .border_color(colors().raised),
                );
            #[cfg(test)]
            let dot = kit::target(
                dot,
                format!("Drag from {label} of {}", page::title(root, &card.id)),
            );
            let pull = Pull {
                source: Drag::of(layout, card),
                side,
            };
            dots.push(
                kit::drag::in_place(
                    dot,
                    pull,
                    cx.listener(|root, pull: &Pull, window, cx| {
                        let pulled = Pulled::New(pull.side);
                        begin(root, &pull.source, Some(pulled), window, cx)
                    }),
                )
                .into_any_element(),
            );
        }
    }
    let layout = layout.clone();
    let cards = cards.clone();
    dots.push(
        kit::on_paint(move |bounds, window, _| {
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, _| {
                if phase.capture()
                    && hovered(&layout, &cards, event.position - bounds.origin) != hot
                {
                    window.refresh();
                }
            });
        })
        .into_any_element(),
    );
    (dots, places)
}

/// The preview takes the place of an arrow whose end moves.
pub(super) fn paint(arrows: Rc<Visible>, drawing: bool, moved: Option<usize>) -> impl IntoElement {
    kit::on_paint(move |bounds, window, _| {
        for line in &arrows.lines {
            if moved == Some(line.index()) {
                continue;
            }
            let [p, q] = line.route.controls;
            let points = &line.route.points;
            let curve = [points[0], p, q, points[16]];
            match line.lit {
                true => stroke_lit(curve, bounds.origin, line.color, line.heads, window),
                false => stroke(curve, bounds.origin, line.quiet(), line.heads, window),
            }
        }
        let hover = move |mouse| arrows.hover(mouse - bounds.origin);
        let was = hover(window.mouse_position());
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, _| {
            if phase.capture() && (drawing || hover(event.position) != was) {
                window.refresh();
            }
        });
    })
}

/// An arrow that is not on the board yet, to its new card.
pub(super) fn to_new_card(from: (Rect, Option<Side>), to: Rect) -> impl IntoElement {
    kit::on_paint(move |bounds, window, _| {
        let line = curve(from, (to, None), P::default());
        stroke(line, bounds.origin, colors().accent, [false, true], window);
    })
}

/// The line from a card to the pointer, or to the side where a moved end would land.
pub(super) struct Preview {
    from: Rect,
    side: Option<Side>,
    landing: Option<(Rect, Side)>,
    /// The end that moves, of an arrow on the board.
    moved: Option<End>,
    /// At the start and at the end of the arrow.
    heads: [bool; 2],
    color: Option<gpui::Hsla>,
    label: String,
}

impl Preview {
    pub(super) fn new(
        board: &Board,
        from: Rect,
        pulled: Option<Pulled>,
        over: Option<Rect>,
        at: P,
    ) -> Self {
        let mut preview = Self {
            from,
            side: None,
            landing: None,
            moved: None,
            heads: [false, true],
            color: None,
            label: String::new(),
        };
        match pulled {
            None => {}
            Some(Pulled::New(side)) => preview.side = Some(side),
            Some(Pulled::Moved(end)) => {
                let edge = &board.edges()[end.index];
                preview.side = if end.start {
                    edge.to_side
                } else {
                    edge.from_side
                };
                preview.landing = over.map(|rect| (rect, side_at(rect, at)));
                preview.moved = Some(end);
                preview.heads = edge.heads();
                preview.color = edge.color().map(theme::color);
                preview.label.clone_from(&edge.label);
            }
        }
        preview
    }

    /// From the fixed card to the moving end.
    fn curve(&self, mouse: P) -> [P; 4] {
        let from = (self.from, self.side);
        if let Some((rect, side)) = self.landing {
            return curve(from, (rect, Some(side)), P::default());
        }
        let (start, dir) = end(self.from, self.side, Rect::new(mouse, Default::default()));
        let mut stop = mouse;
        if self.moved.is_some() {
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
}

/// The place of the words while an end moves: near the middle of the curve or else above or below
/// it, inside the board and clear of the dot.
fn label_place(curve: [P; 4], size: gpui::Size<Pixels>, dot: Rect, view: Rect) -> Rect {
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
fn landing_dot([_, _, q, b]: [P; 4]) -> P {
    b + unit(q - b) * f32::from(theme::MIN_TARGET / 2.)
}

/// Move a part that the edge of the board would cut.
fn inside(rect: Rect, view: Rect) -> Rect {
    let last = (view.bottom_right() - rect.size.into()).max(&view.origin);
    Rect::new(rect.origin.clamp(&view.origin, &last), rect.size)
}

fn unit(d: P) -> P {
    d * (1. / (d.magnitude() as f32).max(0.01))
}

fn on_curve([a, p, q, b]: [P; 4], t: f32) -> P {
    let u = 1. - t;
    a * (u * u * u) + p * (3. * u * u * t) + q * (3. * u * t * t) + b * (t * t * t)
}

/// A short arrow can put the whole head under a handle. Repeat its direction inside the ring.
fn end_dot(head: bool, direction: P) -> Div {
    let ring = div()
        .size(DOT)
        .rounded_full()
        .bg(colors().raised)
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().accent);
    if !head {
        return ring;
    }
    ring.child(kit::on_paint(move |bounds, window, _| {
        let centre = bounds.center();
        let d = unit(direction) * f32::from(DOT / 2. - theme::FOCUS_WIDTH);
        let wing = point(-d.y, d.x) * 0.8;
        let mut path = gpui::PathBuilder::fill();
        path.move_to(centre + d);
        path.line_to(centre - d * 0.5 + wing);
        path.line_to(centre - d * 0.5 - wing);
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, colors().accent);
        }
    }))
}

fn label_words(words: String, tint: gpui::Hsla) -> Div {
    kit::text::one_line(Type::Small, tint, words)
        .bg(colors().well)
        .px(XS)
        .rounded(theme::RADIUS_CONTROL)
}

pub(super) fn preview(line: Preview, mouse: P, view: Rect, window: &Window) -> Vec<AnyElement> {
    let mut parts = Vec::new();
    if let Some(end) = line.moved {
        let curve = line.curve(mouse);
        let at = match line.landing {
            Some(_) => landing_dot(curve),
            None => mouse,
        };
        let dot = inside(Rect::centered_at(at, size(DOT, DOT)), view);
        if !line.label.is_empty() {
            let width = kit::measure::width(window, Type::Small, &line.label) + XS * 2.;
            let width = width.min(view.size.width - S * 2.);
            let at = label_place(curve, size(width, Type::Small.line_px()), dot, view);
            let words = label_words(line.label.clone(), colors().accent);
            let words = kit::placed(div(), at).child(words);
            #[cfg(test)]
            let words = kit::target(words, "Moving label");
            parts.push(words.into_any_element());
        }
        let head = line.heads[usize::from(!end.start)];
        let dot = kit::placed(div(), dot).child(end_dot(head, curve[3] - curve[2]));
        #[cfg(test)]
        let dot = kit::target(dot, "Moving end");
        parts.push(dot.into_any_element());
    }
    let stroke = kit::on_paint(move |bounds, window, _| {
        let mouse = window.mouse_position() - bounds.origin;
        if line.moved.is_none() && line.from.contains(&mouse) {
            return;
        }
        let mut curve = line.curve(mouse);
        if line.moved.is_some_and(|end| end.start) {
            curve.reverse();
        }
        stroke_lit(curve, bounds.origin, line.color, line.heads, window);
    });
    parts.insert(0, stroke.into_any_element());
    parts
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Select,
    Edit,
    Follow,
    Reverse,
    Remove,
    Color(Option<&'static str>),
    Heads(Heads),
    Menu(Option<P>),
}

impl Action {
    pub(super) fn press(event: &gpui::MouseDownEvent) -> Self {
        if event.click_count > 1 {
            Self::Edit
        } else {
            Self::Select
        }
    }
}

const ACTIONS: [(&str, &str, Action); 3] = [
    ("Edit label", icons::EDIT, Action::Edit),
    ("Go to target", icons::NEXT, Action::Follow),
    ("Remove arrow", icons::REMOVE, Action::Remove),
];

/// The open menu of one arrow, including its colours, heads and sides.
fn open_menu(
    root: &SplatRoot,
    arrow: Seen,
    edge: &Edge,
    menu: ElementId,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<kit::LayerMenu> {
    let act =
        |action| cx.listener(move |root, _: &gpui::ClickEvent, _, cx| arrow.act(root, action, cx));
    let part = |part: &str| named(&format!("edge-{part}-{:?}", arrow.revision), &edge.id);
    let [colors, heads, start, end] = ["colour", "heads", "start", "end"].map(part);
    for (id, start, side) in [(&start, true, edge.from_side), (&end, false, edge.to_side)] {
        if kit::menu::is_open(id, window, cx) {
            let tip = kit::secondary_text("Choose a side, then a card.")
                .px(S)
                .py(XS);
            let layer = kit::LayerMenu::new(id.clone()).top(tip);
            let items = page::controls::SIDES.into_iter().flatten().map(|choice| {
                let item = kit::MenuItem::new(page::controls::side_name(choice));
                let moving = MoveEnd {
                    revision: arrow.revision,
                    end: End {
                        index: arrow.index,
                        start,
                    },
                    side: choice,
                };
                item.checked(side == Some(choice)).on_click(cx.listener(
                    move |root, _, window, cx| {
                        root.pages.canvas.viewport().move_picker = Some(moving);
                        kit::picker::open(page::controls::MOVE, window, cx);
                        cx.notify();
                    },
                ))
            });
            return Some(items.fold(layer, kit::LayerMenu::item));
        }
    }
    if kit::menu::is_open(&colors, window, cx) {
        let choose = |code| act(Action::Color(code));
        return Some(colors_menu(colors, Some(edge.color.as_deref()), choose));
    }
    if kit::menu::is_open(&heads, window, cx) {
        let choices = [
            ("One end", Heads::One),
            ("Both ends", Heads::Both),
            ("No heads", Heads::No),
        ];
        let items = choices.map(|(name, heads)| {
            let item = kit::MenuItem::new(name).checked(Heads::of(edge) == heads);
            item.on_click(act(Action::Heads(heads)))
        });
        let layer = kit::LayerMenu::new(heads);
        return Some(items.into_iter().fold(layer, kit::LayerMenu::item));
    }
    if !kit::menu::is_open(&menu, window, cx) {
        return None;
    }
    let [edit, follow, remove] =
        ACTIONS.map(|(label, _, action)| kit::MenuItem::new(label).on_click(act(action)));
    let next = |label, menu: ElementId| {
        kit::MenuItem::new(label).on_click(move |_, window, cx| {
            kit::menu::open_popup(menu.clone(), window, cx);
        })
    };
    let items = [
        edit.key("Enter"),
        follow.detail(page::controls::card_name(root, edge.direction().1)),
        kit::MenuItem::new("Reverse").on_click(act(Action::Reverse)),
        next("Arrow colour…", colors),
        next("Heads…", heads),
        next("Move start…", start).detail(page::controls::card_name(root, &edge.from)),
        next("Move end…", end).detail(page::controls::card_name(root, &edge.to)),
        remove.key("Delete").removal().rule_before(),
    ];
    let layer = kit::LayerMenu::new(menu);
    Some(items.into_iter().fold(layer, kit::LayerMenu::item))
}

/// A row of a card's menu that opens the menu of one arrow.
pub(super) fn menu_item(
    arrow: Seen,
    edge: &Edge,
    words: String,
    cx: &Context<SplatRoot>,
) -> kit::MenuItem {
    let open = cx.listener(move |root, _: &gpui::ClickEvent, _, cx| {
        arrow.act(root, Action::Menu(None), cx);
    });
    kit::MenuItem::keyed(format!("arrow-{}", edge.id), words).on_click(open)
}

/// An arrow by its place in the layout that the DM saw.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    pub(super) revision: Revision,
    pub(super) index: usize,
}

impl Seen {
    pub(super) fn act(self, root: &mut SplatRoot, action: Action, cx: &mut Context<SplatRoot>) {
        let Some(board) = page::board(root).filter(|board| board.revision() == self.revision)
        else {
            page::error(root, "The canvas changed. Choose the arrow again.".into());
            cx.notify();
            return;
        };
        let edge = board.edges()[self.index].clone();
        let id = &edge.id;
        let ends = page::Ends::of(&edge);
        let state = &mut root.pages.canvas;
        if matches!(action, Action::Select | Action::Menu(_)) {
            state.tab_mut().unwrap().selection = Some(page::Selection {
                id: id.clone(),
                mode: page::Selected::Arrow(ends.clone()),
            });
        }
        match action {
            Action::Select => state.resume(),
            Action::Menu(at) => {
                state.reset();
                let view = state.viewport();
                if at.is_none() {
                    view.show_arrow(self.index);
                }
                view.keyboard = Some(Focus::ArrowMenu(id.clone(), at));
            }
            Action::Follow => {
                let (from, to) = edge.direction();
                page::jump(root, Some(from), to);
            }
            Action::Remove => {
                state.select(None);
                let name = state.tab().unwrap().arrow_name(&root.app, &edge);
                state.change_with(|board| board.remove_edge(id), |tab| tab.identify(name));
            }
            Action::Reverse | Action::Color(_) | Action::Heads(_) => {
                let changed = state.change_arrow(&root.app, Some(id), |board| match action {
                    Action::Color(code) => board.set_edge_color(id, code),
                    Action::Heads(heads) => board.set_heads(id, heads),
                    _ => board.reverse_edge(id),
                });
                // `resume` takes the reason of a refusal off the page.
                if changed.is_some() {
                    state.resume();
                }
            }
            Action::Edit => {
                let field = page::Field::Arrow {
                    ends,
                    edge: edge.id.into(),
                };
                state.open_form(field, edge.label);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Visible {
    /// Trace one relationship even when another line shares its port.
    pub(super) fn endpoint(&self, tab: &page::Tab, id: &str) -> bool {
        self.hot
            .map(|index| self.lines[index].edge(&tab.board))
            .or_else(|| tab.board.edge(tab.arrow()?))
            .is_some_and(|edge| edge.from == id || edge.to == id)
    }

    /// Painted words win in draw order. Between two transparent margins,
    /// keep the label the pointer revealed on its way to the words.
    fn label_at(&self, at: P) -> Option<usize> {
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

    pub(super) fn pressed(&self, at: P, revision: Revision) -> Option<Seen> {
        self.hit(at).map(|i| self.lines[i].seen(revision))
    }

    /// Only hover carries a revealed label across the gap. A real target there wins.
    fn hover(&self, at: P) -> Option<usize> {
        self.hit(at).or_else(|| {
            self.revealed.filter(|&i| {
                let line = &self.lines[i];
                let middle = Rect::new(line.route.points[8], Default::default());
                line.label.union(&middle).contains(&at)
            })
        })
    }
}

pub(super) fn target(
    root: &mut SplatRoot,
    arrows: &Rc<Visible>,
    index: usize,
    view: Rect,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<AnyElement>, bool) {
    let line = &arrows.lines[index];
    let board = page::board(root).unwrap();
    let revision = board.revision();
    let edge = line.edge(board);
    let arrow = line.seen(revision);
    let id = &edge.id;
    let name = root.pages.canvas.tab().unwrap().arrow_name(&root.app, edge);
    let key = named("arrow", id);
    let rect = line.target();
    let focus = kit::focus::own_stop(&key, window, cx);
    let selected = root.pages.canvas.tab().unwrap().arrow() == Some(id);
    let words = line.show.then(|| edge.label.clone());
    let id = id.clone();
    let menu = named(&format!("edge-menu-{revision:?}"), &id);
    let state = root.pages.canvas.viewport();
    let asked = state
        .keyboard
        .take_if(|f| matches!(f, Focus::Arrow(at) | Focus::ArrowMenu(at, _) if *at == id));
    if let Some(request) = asked {
        window.focus(&focus, cx);
        if let Focus::ArrowMenu(_, at) = request {
            let anchor = at
                .map(|p| state.point(p))
                .or_else(|| line.actions_at(view).map(|r| r.center()))
                .unwrap_or_else(|| rect.center().clamp(&view.origin, &view.bottom_right()));
            state.menu_at = anchor - rect.origin;
            kit::menu::open_popup(menu.clone(), window, cx);
        }
    }
    let at = state.menu_at;
    let edge = arrows.lines[index].edge(page::board(root).unwrap());
    let open = open_menu(root, arrow, edge, menu, window, cx).map(|menu| menu.at(at));
    let menu_open = open.is_some();
    let stop = focus.clone();
    let press = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        // The menu is inside this stop. A key on one of its rows is for that row.
        if !stop.is_focused(window) {
            return;
        }
        let action = match card_key(event, cx) {
            Some(CardKey::Menu) => Action::Menu(None),
            _ if !event.keystroke.modifiers.modified() && event.keystroke.key == "enter" => {
                Action::Edit
            }
            _ if !event.keystroke.modifiers.modified() && event.keystroke.key == "space" => {
                Action::Select
            }
            Some(CardKey::Remove) if selected => Action::Remove,
            _ => return,
        };
        arrow.act(root, action, cx);
    });
    // Keep the Tab stop at the source. Draw the label after all the cards so
    // a short gap at Fit cannot hide half the words under the next card.
    let at = || kit::placed(kit::h_flex(), rect).rounded(theme::RADIUS_CONTROL);
    let target = at().id(key).on_key_down(press).children(open);
    let target = kit::named_target(target, gpui::Role::Button, name);
    let stop = kit::focus::tab_stop(target, &focus, kit::focus::Ring::Border, window, cx);
    let Some(words) = words else {
        return (stop.into_any_element(), None, menu_open);
    };
    let arrows = arrows.clone();
    let click = cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
        let action = match event.button {
            MouseButton::Left => Action::press(event),
            MouseButton::Right => Action::Menu(Some(event.position)),
            _ => return,
        };
        let at = root.pages.canvas.viewport().point(event.position);
        let chosen = arrows.label_at(at).unwrap_or(index);
        arrows.lines[chosen].seen(revision).act(root, action, cx);
    });
    let label = at()
        .id(named("edge-label", &id))
        .occlude()
        .justify_center()
        .cursor_pointer()
        .on_any_mouse_down(click)
        .child(label_words(words, line.ink()));
    (
        stop.into_any_element(),
        Some(label.into_any_element()),
        menu_open,
    )
}

pub(super) enum Bar {
    Floating(AnyElement, Rect),
    Below(AnyElement),
}

pub(super) fn bar(
    root: &SplatRoot,
    lines: &[Line],
    cards: &[Card],
    layout: &geometry::Layout,
    view: Rect,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<Bar> {
    let tab = root.pages.canvas.tab()?;
    if !matches!(root.pages.canvas.mode, Mode::Browse | Mode::Target)
        || tab.view.motion.is_some()
        || root.pages.canvas.editor().is_some()
    {
        return None;
    }
    let picker = page::connect_mode(root).then(|| page::controls::card_picker(root, true, cx));
    let room = view.inset(XS);
    let selected = tab
        .arrow()
        .and_then(|id| lines.iter().find(|l| l.edge(&tab.board).id == id));
    let (at, (slot, buttons)) = if let Some(line) = selected {
        let arrow = line.seen(layout.revision);
        let buttons = ACTIONS.map(|(label, icon, action)| {
            let button = kit::IconButton::new(label, icon, label);
            let button = if matches!(action, Action::Follow) {
                let (_, to) = line.edge(&tab.board).direction();
                button.hint(format!("Go to {}", page::controls::card_name(root, to)))
            } else {
                button
            };
            button.on_click(cx.listener(move |root, _, _, cx| arrow.act(root, action, cx)))
        });
        (line.actions_at(view)?, (None, Vec::from(buttons)))
    } else {
        let id = tab.selected()?;
        let card = tab.board.card(id).filter(|c| !c.is_group())?;
        let at = cards
            .iter()
            .filter(|card| page::chosen(root, &card.id))
            .map(|c| layout.rect(c))
            .reduce(|a, b| a.union(&b))
            .unwrap_or_else(|| layout.rect(card));
        (
            at,
            page::controls::card_actions(root, id, room.size.width, cx),
        )
    };
    let reserve = slot.as_ref().map_or(px(0.), |_| kit::IconButton::SIZE + XS);
    let width = reserve
        + buttons.iter().map(|b| b.width(window)).sum::<Pixels>()
        + XS * (buttons.len() - 1) as f32
        + picker
            .as_ref()
            .map_or(px(0.), |_| page::controls::CARDS_WIDTH + XS)
        + theme::HAIRLINE_WIDTH * 2.;
    let size = size(width, geometry::bar());
    let bar = kit::menu::floating_bar().w(width).occlude().child(
        kit::h_flex()
            .gap(XS)
            .children(slot)
            .children(picker)
            .children(buttons),
    );
    let bar = kit::target(bar, "Canvas actions");
    let last = (room.bottom_right() - size.into()).max(&room.origin);
    // The reveal button extends to the left. The other actions stay under the pointer.
    let centre = at.center() - point(size.width + reserve, size.height) * 0.5;
    let gap = theme::HAIRLINE_WIDTH;
    let places = |gap| {
        [
            point(centre.x, at.top() - size.height - gap),
            point(centre.x, at.bottom() + gap),
            point(at.right() + gap, centre.y),
            point(at.left() - size.width - gap, centre.y),
        ]
    };
    let options = |gap| places(gap).map(|p| Rect::new(p.clamp(&room.origin, &last), size));
    let clear = |r: &Rect| {
        !lines.iter().any(|l| l.show && r.intersects(&l.label))
            && !selected.is_some_and(|l| {
                l.route.points.windows(2).any(|p| {
                    r.intersects(&Rect::from_corners(p[0].min(&p[1]), p[0].max(&p[1])).dilate(gap))
                })
            })
    };
    let covers = |r: &Rect, card: &Card| r.intersects(&title_box(layout, card));
    let covers_title = |r: &Rect| cards.iter().any(|card| covers(r, card));
    let covers_group = |r: &Rect| {
        let mut groups = cards.iter().filter(|card| card.is_group());
        groups.any(|card| covers(r, card))
    };
    // Leave room for an edge dot only if the bar still clears the next card.
    let spaced = options(theme::MIN_TARGET);
    // Two neighbouring cards can have exactly one bar height between them.
    let flush = options(px(0.));
    let options = options(gap);
    // With one card filling the view, no side leaves room for the actions. Keep all its
    // words in the scroll area and give the bar its own line under it.
    if page::selection(root).is_some_and(page::Selection::single)
        && flush.iter().all(|r| r.intersects(&at))
    {
        return Some(Bar::Below(bar.flex_none().into_any_element()));
    }
    // A label can fill the space just under a compact card. Look beyond it
    // before accepting a position on top of the card or its focus ring.
    let rows = || {
        let count = (room.size.height / size.height).ceil() as usize;
        let middle = centre.clamp(&room.origin, &last);
        (1..=count)
            .flat_map(|n| [-(n as f32), n as f32])
            .map(move |n| {
                let p = middle + point(px(0.), size.height * n);
                Rect::new(p.clamp(&room.origin, &last), size)
            })
    };
    let places = || options.into_iter().chain(rows());
    let best = spaced
        .into_iter()
        .filter(|r| {
            selected.is_none_or(|line| !view.contains(&line.target().center()))
                && !cards
                    .iter()
                    .any(|card| !card.is_group() && layout.rect(card).intersects(r))
        })
        .chain(options)
        .chain(flush)
        .chain(rows())
        .find(|r| !r.intersects(&at) && clear(r) && !covers_title(r))
        .or_else(|| places().find(|r| !covers_title(r) && clear(r)))
        // In a small view each side can cover a title. The name of a group goes before one of a card.
        .or_else(|| places().find(|r| !r.intersects(&at) && clear(r) && !covers_group(r)))
        .or_else(|| places().find(|r| !r.intersects(&at) && clear(r)))
        .or_else(|| places().find(clear))?;
    let origin = best.origin - view.origin;
    let bar = bar.absolute().left(origin.x).top(origin.y);
    Some(Bar::Floating(bar.into_any_element(), best))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        let [x, y, width, height] = [x, y, width, height].map(|v| px(v as f32));
        Rect::new(point(x, y), size(width, height))
    }

    fn route(curve: [P; 4]) -> Route {
        Route {
            edge: 0,
            lane: P::default(),
            width: px(0.),
            controls: [curve[1], curve[2]],
            points: std::array::from_fn(|i| on_curve(curve, i as f32 / 16.)),
            fits: false,
            bounds: Rect::default(),
        }
    }

    /// Two cards at every distance, on all their sides, on an open board and at its edges.
    #[test]
    fn moving_ends_and_words_stay_whole_and_apart() {
        let from = rect(0, 0, 220, 100);
        let open = rect(-2000, -2000, 5000, 5000);
        let views = [open, rect(-8, -8, 700, 500), rect(100, 30, 180, 90)];
        let within = |part: Rect, view: Rect| {
            let part = part.inset(px(0.05));
            part.left() >= view.left()
                && part.top() >= view.top()
                && part.right() <= view.right()
                && part.bottom() <= view.bottom()
        };
        let mut hidden = 0;
        for (gap, dy) in (-40..=80)
            .step_by(3)
            .flat_map(|gap| (-120..=120).step_by(5).map(move |dy| (gap, dy)))
        {
            let to = rect(220 + gap, dy, 220, 100);
            for (side, other) in SIDES.into_iter().flat_map(|a| SIDES.map(|b| (a, b))) {
                let line = Preview {
                    from,
                    side: Some(side),
                    landing: Some((to, other)),
                    moved: None,
                    heads: [false, true],
                    color: None,
                    label: String::new(),
                };
                let curve = line.curve(P::default());
                let route = route(curve);
                let words = Rect::centered_at(route.points[8], size(px(30.), px(16.)));
                for view in views {
                    let at = format!("{gap} {dy} {side:?} {other:?} {view:?}");
                    for blocks in [false, true] {
                        let blocked = |hit: &Rect| blocks && words.intersects(hit);
                        let targets = end_targets(&route, &ON_DOT, view, blocked, None);
                        for target in targets.into_iter().flatten() {
                            let least = theme::MIN_TARGET - px(0.1);
                            assert!(target.size.width >= least && target.size.height >= least);
                            assert!(within(target, view) && !blocked(&target), "{at}");
                        }
                        if let [Some(a), Some(b)] = targets {
                            assert!(!a.inset(px(1.)).intersects(&b), "{at}: {a:?} {b:?}");
                        }
                        let apart = (curve[3] - curve[0]).map(|v| v.abs());
                        if !blocks && view == open {
                            let room = apart.x.max(apart.y) >= theme::MIN_TARGET;
                            assert!(!room || targets.iter().all(Option::is_some), "{at}");
                            hidden += usize::from(targets.iter().all(Option::is_none));
                        }
                    }
                    let dot = Rect::centered_at(landing_dot(curve), size(DOT, DOT));
                    let dot = inside(dot, view);
                    assert!(within(dot, view), "{at}: {dot:?}");
                    for width in [8., 57., 160.] {
                        let label = label_place(curve, size(px(width), px(16.)), dot, view);
                        assert!(within(label, view), "{at}: {label:?}");
                        assert!(!label.inset(px(0.1)).intersects(&dot), "{at}: {label:?}");
                    }
                }
            }
        }
        assert!(hidden > 0, "ends that touch have no room for two targets");
    }
}
