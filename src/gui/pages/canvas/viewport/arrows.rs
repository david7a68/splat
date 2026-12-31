//! Paths in zoomed board coordinates. A pan moves the view, never the paths.
use super::*;
use crate::gui::pages::canvas as page;
use gpui::size;
use std::collections::HashMap;
type Rect = Bounds<Pixels>;
type P = Point<Pixels>;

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
        self.points = std::array::from_fn(|i| {
            let t = i as f32 / 16.;
            let u = 1. - t;
            a * (u * u * u) + p * (3. * u * u * t) + q * (3. * u * t * t) + b * (t * t * t)
        });
        self.fits = self
            .points
            .windows(2)
            .map(|p| (p[0] - p[1]).magnitude())
            .sum::<f64>()
            >= f64::from(f32::from(self.width + S));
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
    pub(super) bounds: Rect,
    children: Children,
}

enum Children {
    Pair(Box<[Tree; 2]>),
    Routes(Vec<Route>),
}

impl Tree {
    pub(super) fn new(board: &Board, layout: &geometry::Layout, window: &Window) -> Self {
        let mut pairs = HashMap::<_, Vec<_>>::new();
        for (i, e) in board.edges().iter().enumerate() {
            let mut key = [&e.from, &e.to];
            key.sort();
            let width = kit::measure::width(window, Type::Small, &e.label) + S * 2.;
            pairs.entry(key).or_default().push((i, width));
        }
        let mut routes = Vec::new();
        for pair in pairs.values() {
            let gap = theme::MIN_TARGET + XS;
            let step = point(pair.iter().map(|p| p.1 + XS).max().unwrap().max(gap), gap);
            for (n, &(edge, width)) in pair.iter().enumerate() {
                let lane = step * (n as f32 - (pair.len() - 1) as f32 / 2.);
                let mut route = Route {
                    edge,
                    lane,
                    width,
                    controls: Default::default(),
                    points: Default::default(),
                    fits: false,
                    bounds: Default::default(),
                };
                route.shape(board, layout, None);
                routes.push(route);
            }
        }
        Self::split(routes)
    }

    fn split(mut routes: Vec<Route>) -> Self {
        let bounds = routes
            .iter()
            .map(|r| r.bounds)
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default();
        let children = if routes.len() <= 8 {
            Children::Routes(routes)
        } else {
            let mid = routes.len() / 2;
            routes.select_nth_unstable_by_key(mid, |r| {
                let p = r.points[8];
                if bounds.size.width > bounds.size.height {
                    p.x
                } else {
                    p.y
                }
            });
            let right = routes.split_off(mid);
            Children::Pair(Box::new([Self::split(routes), Self::split(right)]))
        };
        Self { bounds, children }
    }

    fn visit(&self, view: Rect, see: &mut impl FnMut(&Route)) {
        if self.bounds.intersects(&view) {
            match &self.children {
                Children::Pair(children) => {
                    for child in children.iter() {
                        child.visit(view, see)
                    }
                }
                Children::Routes(routes) => routes.iter().for_each(see),
            }
        }
    }
}

pub(super) struct Line {
    route: Route,
    label: Rect,
    show: bool,
    tint: gpui::Hsla,
    /// At the start and at the end.
    heads: [bool; 2],
}

/// Hover and presses use the same revealed label in this frame.
pub(super) struct Visible {
    pub(super) lines: Vec<Line>,
    revealed: Option<usize>,
}

impl Line {
    fn seen(&self, revision: Revision) -> Seen {
        let index = self.route.edge;
        Seen { revision, index }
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

    /// The Small line has XS padding on each side. The press target reserves S.
    fn words(&self) -> Rect {
        let width = (self.route.width - (S - XS) * 2.).min(self.label.size.width);
        Rect::centered_at(self.label.center(), size(width, Type::Small.line_px()))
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
    // Preserve parallel labels that already clear the cards.
    let (to_move, fixed): (Vec<_>, Vec<_>) = lines
        .iter_mut()
        .filter(|line| !line.edge(board).label.is_empty() && line.label.intersects(&view))
        .partition(|line| !free(&taken, line.label));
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
        // A gap can be near either end of the curve. If no gap can hold the words,
        // keep them near the middle and clear of titles and other labels.
        let near = [8, 7, 9, 6, 10, 5, 11, 4, 12].map(|i| line.route.points[i]);
        let ends = [3, 13, 2, 14, 1, 15].map(|i| line.route.points[i]);
        let by = [-1., 1., -2., 2.].map(|n| near[0] + point(px(0.), (size.height + XS) * n));
        let place = |point| {
            let at = Rect::centered_at(point, size).origin;
            Rect::new(at.clamp(&room.origin, &last), size)
        };
        let mut on_curve = near.into_iter().chain(ends).map(place);
        let mut nearby = near.into_iter().chain(by).map(place);
        if let Some(at) = on_curve
            .find(|r| free(&taken, *r))
            .or_else(|| nearby.find(|r| clear(&taken, *r)))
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
        let tint = if active || page::chosen(root, &edge.from) || page::chosen(root, &edge.to) {
            colors().accent
        } else {
            edge.color().map(theme::color).unwrap_or(colors().muted)
        };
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
            tint,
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
    let mut arrows = Visible { lines, revealed };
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
            line.tint = colors().accent;
            line.show = !line.edge(board).label.is_empty();
            if line.show && !line.route.fits {
                layout.hovered_arrow.set(Some(line.route.edge));
                arrows.revealed = Some(i);
            }
        }
    }
    Rc::new(arrows)
}

fn stroke(
    [a, p, q, b]: [P; 4],
    offset: P,
    tint: gpui::Hsla,
    heads: [bool; 2],
    window: &mut Window,
) {
    let mut path = gpui::PathBuilder::stroke(theme::FOCUS_WIDTH);
    path.move_to(a + offset);
    let tip = b + offset;
    path.cubic_bezier_to(tip, p + offset, q + offset);
    for (at, from) in [(a, p), (b, q)]
        .into_iter()
        .zip(heads)
        .filter_map(|(end, head)| head.then_some(end))
    {
        let d = at - from;
        let back = d * (f32::from(S) / (d.magnitude() as f32).max(0.01));
        let wing = point(-back.y, back.x) * 0.6;
        let tip = at + offset;
        path.move_to(tip - back + wing);
        path.line_to(tip);
        path.line_to(tip - back - wing);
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
                if !matches!(event, gpui::ClickEvent::Mouse(click) if (click.up.position - click.down.position).magnitude() <= DRAG_THRESHOLD)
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

fn hovered(layout: &geometry::Layout, cards: &[Card], at: P) -> Option<usize> {
    cards.iter().rposition(|card| {
        card.editable() && layout.rect(card).dilate(theme::MIN_TARGET).contains(&at)
    })
}

pub(super) fn handles(
    root: &SplatRoot,
    layout: &Rc<geometry::Layout>,
    cards: &Rc<Vec<Card>>,
    bar: Option<Rect>,
    lines: &[Line],
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let mut dots = Vec::new();
    let state = &root.pages.canvas;
    let tab = state.tab().unwrap();
    if !state.free() || tab.view.motion.is_some() {
        return dots;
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
        if !card.editable() || (Some(n) != hot && tab.selected() != Some(&card.id)) {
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
            let outside = if matches!(side, Side::Top)
                || rect.size.height < (Density::Read.control() + S) * 2.
            {
                target / 2.
            } else {
                XS
            };
            let middle = at + d * f32::from(outside);
            let along = if d.x == px(0.) {
                point(rect.size.width / 4., px(0.))
            } else {
                point(px(0.), rect.size.height / 4.)
            };
            let half = point(target, target) * 0.5;
            let clear = |hit: &Rect| {
                view.contains(&hit.origin)
                    && view.contains(&hit.bottom_right())
                    && !bar.is_some_and(|r| r.intersects(hit))
                    && !names.iter().any(|name| name.intersects(hit))
                    && !cards.iter().any(|other| {
                        other.id != card.id && !other.is_group()
                            && layout.rect(other).intersects(hit)
                    })
                    // Reserve the full label even before the line lights up.
                    && !lines.iter().any(|line| {
                        line.label.intersects(hit)
                            || line.route.distance(hit.center()) <= half.magnitude() + f64::from(f32::from(target / 2.))
                    })
            };
            let Some(hit) = [middle, middle - along, middle + along]
                .into_iter()
                .map(|at| Rect::new(at - half, square))
                .find(clear)
            else {
                continue;
            };
            let dot = div()
                .id(named(label, &card.id))
                .absolute()
                .occlude()
                .cursor_pointer()
                .size(target)
                .left(hit.left())
                .top(hit.top())
                .flex()
                .justify_center()
                .items_center()
                .child(
                    div()
                        .size(S + XS)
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
                        begin(root, &pull.source, Some(pull.side), window, cx)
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
    dots
}

pub(super) fn paint(arrows: Rc<Visible>, drawing: bool) -> impl IntoElement {
    kit::on_paint(move |bounds, window, _| {
        for line in &arrows.lines {
            let [p, q] = line.route.controls;
            let points = &line.route.points;
            stroke(
                [points[0], p, q, points[16]],
                bounds.origin,
                line.tint,
                line.heads,
                window,
            );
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

/// An arrow that is not on the board yet, to a new card or else to the pointer.
pub(super) fn preview(from: (Rect, Option<Side>), to: Option<Rect>) -> impl IntoElement {
    kit::on_paint(move |bounds, window, _| {
        let line = if let Some(to) = to {
            curve(from, (to, None), P::default())
        } else {
            let mouse = window.mouse_position() - bounds.origin;
            if from.0.contains(&mouse) {
                return;
            }
            let (start, dir) = end(from.0, from.1, Rect::new(mouse, Default::default()));
            let reach = start + dir * f32::from(theme::MIN_TARGET);
            [start, reach, start, mouse]
        };
        stroke(line, bounds.origin, colors().accent, [false, true], window);
    })
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Select,
    Edit,
    Follow,
    Reverse,
    Remove,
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

/// The menu of one arrow: its own actions, their keys and **Reverse**.
fn own_items(arrow: Seen, id: &str, cx: &Context<SplatRoot>) -> [kit::MenuItem; 4] {
    let [edit, follow, remove] = items(arrow, id, None, cx);
    let reverse = cx.listener(move |root, _, _, cx| {
        arrow.act(root, Action::Reverse, cx);
    });
    let reverse = kit::MenuItem::new("Reverse").on_click(reverse);
    [edit.key("Enter"), follow, reverse, remove.key("Delete")]
}

pub(super) fn items(
    arrow: Seen,
    id: &str,
    detail: Option<String>,
    cx: &Context<SplatRoot>,
) -> [kit::MenuItem; 3] {
    ACTIONS.map(|(label, _, action)| {
        let mut item = match &detail {
            None => kit::MenuItem::new(label),
            Some(words) => {
                kit::MenuItem::keyed(format!("{label}-{id}"), format!("{label} · {words}"))
            }
        };
        if matches!(action, Action::Remove) {
            item = item.removal();
        }
        if matches!(
            (action, detail.is_some()),
            (Action::Edit, true) | (Action::Remove, false)
        ) {
            item = item.rule_before();
        }
        item.on_click(cx.listener(move |root, _, _, cx| arrow.act(root, action, cx)))
    })
}

fn menu(id: &str, rev: Revision) -> ElementId {
    named(&format!("edge-menu-{rev:?}"), id)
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
        let ends = page::Ends {
            from: edge.from,
            to: edge.to,
        };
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
                state.viewport().keyboard = Some(Focus::ArrowMenu(id.clone(), at));
            }
            Action::Follow => page::jump(root, Some(&ends.from), &ends.to),
            Action::Remove => {
                state.select(None);
                state.change(|board| board.remove_edge(id));
            }
            Action::Reverse => {
                state.change(|board| board.reverse_edge(id));
                state.resume();
            }
            Action::Edit => {
                let field = page::Field::Arrow {
                    ends,
                    edge: Some(edge.id),
                };
                state.open_form(field, edge.label);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Visible {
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
) -> (AnyElement, Option<AnyElement>) {
    let line = &arrows.lines[index];
    let board = page::board(root).unwrap();
    let revision = board.revision();
    let edge = line.edge(board);
    let arrow = line.seen(revision);
    let id = &edge.id;
    let mut name = format!(
        "{} {} {}",
        page::title(root, &edge.from),
        edge.sign(),
        page::title(root, &edge.to)
    );
    if !edge.label.is_empty() {
        name.push_str(&format!(", {}", edge.label));
    }
    let key = named("arrow", id);
    let rect = line.target();
    let focus = kit::focus::own_stop(&key, window, cx);
    let selected = root.pages.canvas.tab().unwrap().arrow() == Some(id);
    let words = line.show.then(|| edge.label.clone());
    let id = id.clone();
    let menu = menu(&id, revision);
    let state = root.pages.canvas.viewport();
    let asked = state
        .keyboard
        .take_if(|f| matches!(f, Focus::Arrow(at) | Focus::ArrowMenu(at, _) if *at == id));
    if let Some(request) = asked {
        window.focus(&focus, cx);
        if let Focus::ArrowMenu(_, at) = request {
            let anchor = at.map(|p| state.point(p)).unwrap_or_else(|| {
                let room = view.inset(S);
                let middle = rect.center();
                line.route
                    .points
                    .iter()
                    .copied()
                    .filter(|p| room.contains(p))
                    .min_by_key(|p| (*p - middle).magnitude() as u32)
                    .unwrap_or_else(|| middle.clamp(&room.origin, &room.bottom_right()))
            });
            state.menu_at = anchor - rect.origin;
            kit::menu::open_popup(menu.clone(), window, cx);
        }
    }
    let at = state.menu_at;
    let open = kit::menu::is_open(&menu, window, cx).then(|| {
        let mut list = kit::LayerMenu::new(menu);
        for item in own_items(arrow, &id, cx) {
            list = list.item(item);
        }
        list.at(at)
    });
    let press = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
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
        return (stop.into_any_element(), None);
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
        .child(
            kit::text::one_line(Type::Small, line.tint, words)
                .bg(colors().well)
                .px(XS)
                .rounded(theme::RADIUS_CONTROL),
        );
    (stop.into_any_element(), Some(label.into_any_element()))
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
            kit::IconButton::new(label, icon, label)
                .on_click(cx.listener(move |root, _, _, cx| arrow.act(root, action, cx)))
        });
        (line.target(), (None, Vec::from(buttons)))
    } else {
        let id = tab.selected()?;
        let card = tab.board.card(id).filter(|c| c.editable())?;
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
    let size = size(width, kit::IconButton::SIZE + theme::HAIRLINE_WIDTH * 2.);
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
            selected.is_none()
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
