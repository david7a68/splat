//! Paths in zoomed board coordinates. A pan moves the view, never the paths.
use super::*;
use crate::canvas::Side;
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
    points: [P; 17],
    fits: bool,
    bounds: Rect,
}

fn end(rect: Rect, side: Option<Side>, other: Rect) -> (P, P) {
    let d = other.center() - rect.center();
    let side = side.unwrap_or_else(|| {
        if d.x.abs() - (rect.size.width + other.size.width) / 2.
            >= d.y.abs() - (rect.size.height + other.size.height) / 2.
        {
            if d.x < px(0.) {
                Side::Left
            } else {
                Side::Right
            }
        } else if d.y < px(0.) {
            Side::Top
        } else {
            Side::Bottom
        }
    });
    let c = rect.center();
    match side {
        Side::Left => (point(rect.left(), c.y), point(px(-1.), px(0.))),
        Side::Right => (point(rect.right(), c.y), point(px(1.), px(0.))),
        Side::Top => (point(c.x, rect.top()), point(px(0.), px(-1.))),
        Side::Bottom => (point(c.x, rect.bottom()), point(px(0.), px(1.))),
    }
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
        let (from, to) = (card(&edge.from), card(&edge.to));
        let (a, da) = end(from, edge.from_side, to);
        let (b, db) = end(to, edge.to_side, from);
        let d = b - a;
        let reach = (d.magnitude() as f32 * 0.4).clamp(12., 180.);
        let push = if d.x.abs() >= d.y.abs() {
            point(px(0.), self.lane.y)
        } else {
            point(self.lane.x, px(0.))
        } * (4. / 3.);
        let (p, q) = (a + da * reach + push, b + db * reach + push);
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
    }

    fn hit(&self, at: P) -> bool {
        self.points.windows(2).any(|p| {
            let d = p[1] - p[0];
            let r = at - p[0];
            let dot =
                |a: P, b: P| f32::from(a.x) * f32::from(b.x) + f32::from(a.y) * f32::from(b.y);
            let t = (dot(r, d) / dot(d, d).max(0.01)).clamp(0., 1.);
            (d * t - r).magnitude() <= 6.
        })
    }
}

// Partition the boxes once. An arrow may cross the view with both cards off screen.
pub(super) struct Tree {
    bounds: Rect,
    children: Children,
}

enum Children {
    Pair(Box<[Tree; 2]>),
    Routes(Vec<Route>),
}

impl Tree {
    fn new(board: &Board, layout: &geometry::Layout, window: &Window) -> Self {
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
}

impl Line {
    pub(super) fn edge<'a>(&self, board: &'a Board) -> &'a Edge {
        &board.edges()[self.route.edge]
    }
    fn hit(&self, at: P) -> bool {
        self.label.contains(&at) || self.route.hit(at)
    }
}

pub(super) fn visible(
    root: &SplatRoot,
    layout: &geometry::Layout,
    view: Rect,
    slide: Option<Slide>,
    mouse: P,
    window: &Window,
) -> Rc<Vec<Line>> {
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
        for p in &mut route.points {
            *p += layout.shift;
        }
        let center = route.points[8];
        let active = tab.arrow() == Some(&edge.id);
        let over = mouse - center;
        let width = if route.fits || active {
            route.width.max(theme::MIN_TARGET)
        } else {
            theme::MIN_TARGET
        };
        let hover = view.contains(&mouse)
            && (route.hit(mouse)
                || (over.x.abs() <= width / 2. && over.y.abs() <= theme::MIN_TARGET / 2.));
        let show = !edge.label.is_empty() && (active || hover || route.fits);
        let width = if show {
            route.width.min(view.size.width - S * 2.)
        } else {
            px(0.)
        }
        .max(theme::MIN_TARGET);
        let size = size(width, theme::MIN_TARGET);
        let label = Rect::new(center - point(width, theme::MIN_TARGET) * 0.5, size);
        let tint =
            if active || hover || page::chosen(root, &edge.from) || page::chosen(root, &edge.to) {
                colors().accent
            } else {
                edge.color().map(theme::color).unwrap_or(colors().muted)
            };
        lines.push(Line {
            route,
            label,
            show,
            tint,
        });
    });
    lines.sort_unstable_by_key(|l| l.route.edge);
    Rc::new(lines)
}

fn stroke(points: &[P], offset: P, tint: gpui::Hsla, window: &mut Window) {
    let mut path = gpui::PathBuilder::stroke(theme::FOCUS_WIDTH);
    path.move_to(points[0] + offset);
    for p in &points[1..] {
        path.line_to(*p + offset);
    }
    let tip = *points.last().unwrap() + offset;
    let d = tip - offset - points[points.len() - 2];
    let back = d * (f32::from(S) / (d.magnitude() as f32).max(0.01));
    let wing = point(-back.y, back.x) * 0.6;
    path.move_to(tip - back + wing);
    path.line_to(tip);
    path.line_to(tip - back - wing);
    if let Ok(path) = path.build() {
        window.paint_path(path, tint);
    }
}

pub(super) fn paint(lines: Rc<Vec<Line>>, source: Option<Rect>) -> impl IntoElement {
    kit::on_paint(move |bounds, window, _| {
        for line in lines.iter() {
            stroke(&line.route.points, bounds.origin, line.tint, window);
        }
        if let Some(source) = source {
            let mouse = window.mouse_position() - bounds.origin;
            let start = end(source, None, Rect::new(mouse, Default::default())).0;
            stroke(&[start, mouse], bounds.origin, colors().accent, window);
        }
        let hover = move |mouse| lines.iter().rposition(|l| l.hit(mouse - bounds.origin));
        let was = hover(window.mouse_position());
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, _| {
            if phase.capture() && (source.is_some() || hover(event.position) != was) {
                window.refresh();
            }
        });
    })
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Select,
    Edit,
    Follow,
    Remove,
    Menu,
}

const ACTIONS: [(&str, &str, Action); 3] = [
    ("Edit label", icons::EDIT, Action::Edit),
    ("Go to target", icons::NEXT, Action::Follow),
    ("Remove arrow", icons::REMOVE, Action::Remove),
];

pub(super) fn items(
    revision: Revision,
    index: usize,
    detail: Option<String>,
    cx: &Context<SplatRoot>,
) -> [kit::MenuItem; 3] {
    ACTIONS.map(|(label, _, action)| {
        let mut item = match &detail {
            None => kit::MenuItem::new(label),
            Some(words) => kit::MenuItem::new(format!("{label} · {words}")),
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
        item.on_click(
            cx.listener(move |root, _, window, cx| act(root, revision, index, action, window, cx)),
        )
    })
}

fn menu(id: &str, rev: Revision) -> ElementId {
    named(&format!("edge-menu-{rev:?}"), id)
}

pub(super) fn act(
    root: &mut SplatRoot,
    revision: Revision,
    index: usize,
    action: Action,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(board) = page::board(root).filter(|board| board.revision() == revision) else {
        page::error(root, "The canvas changed. Choose the arrow again.".into());
        cx.notify();
        return;
    };
    let edge = board.edges()[index].clone();
    let id = &edge.id;
    let state = &mut root.pages.canvas;
    state.reset();
    state.tab_mut().unwrap().selection = Some(page::Selection {
        id: id.clone(),
        mode: page::Selected::Arrow,
    });

    match action {
        Action::Select => state.viewport().focus_arrow(id.clone()),
        Action::Menu => kit::menu::open_popup(menu(id, revision), window, cx),
        Action::Follow => page::jump(root, Some(&edge.from), &edge.to),
        Action::Remove => {
            state.select(None);
            state.change(|board| board.remove_edge(id));
        }
        Action::Edit => {
            let field = page::Field::Arrow {
                from: edge.from,
                to: edge.to,
                edge: Some(edge.id),
            };
            state.open_form(field, edge.label);
        }
    }
    cx.stop_propagation();
    cx.notify();
}

pub(super) fn hit(lines: &[Line], at: P) -> Option<usize> {
    Some(lines.iter().rev().find(|l| l.hit(at))?.route.edge)
}

pub(super) fn target(
    root: &mut SplatRoot,
    line: &Line,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let board = page::board(root).unwrap();
    let revision = board.revision();
    let edge = line.edge(board);
    let index = line.route.edge;
    let id = &edge.id;
    let mut name = format!(
        "{} → {}",
        page::title(root, &edge.from),
        page::title(root, &edge.to)
    );
    if !edge.label.is_empty() {
        name.push_str(&format!(", {}", edge.label));
    }
    let key = named("arrow", id);
    let focus = kit::focus::own_stop(&key, window, cx);
    let selected = root.pages.canvas.tab().unwrap().arrow() == Some(id);
    let menu = menu(id, revision);
    let open = kit::menu::is_open(&menu, window, cx).then(|| {
        let mut list = kit::LayerMenu::new(menu);
        for item in items(revision, index, None, cx) {
            list = list.item(item);
        }
        list.at(point(px(0.), theme::MIN_TARGET))
    });
    let click = || {
        cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
            let enter = matches!(event, gpui::ClickEvent::Keyboard(key)
                if matches!(key.button, gpui::KeyboardButton::Enter));
            let action = if enter || event.click_count() > 1 {
                Action::Edit
            } else {
                Action::Select
            };
            act(root, revision, index, action, window, cx);
        })
    };
    let press = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let action = match card_key(event, cx) {
            Some(CardKey::Menu) => Action::Menu,
            Some(CardKey::Remove) if selected && !event.is_held => Action::Remove,
            _ => return,
        };
        act(root, revision, index, action, window, cx);
    });
    let right = cx
        .listener(move |root, _, window, cx| act(root, revision, index, Action::Menu, window, cx));
    let rect = line.label;
    // Keep the Tab stop at the source. Draw the label after all the cards so
    // a short gap at Fit cannot hide half the words under the next card.
    let at = || {
        kit::h_flex()
            .absolute()
            .left(rect.left())
            .top(rect.top())
            .w(rect.size.width)
            .h(rect.size.height)
            .rounded(theme::RADIUS_CONTROL)
    };
    let target = at()
        .id(key)
        .on_click(click())
        .on_key_down(press)
        .children(open);
    let mut label = at()
        .id(named("edge-label", id))
        .occlude()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Right, right)
        .on_click(click());
    if line.show {
        label = label.child(
            kit::text::one_line(Type::Small, line.tint, edge.label.clone())
                .bg(colors().well)
                .px(XS)
                .rounded(theme::RADIUS_CONTROL),
        );
    }
    let target = kit::named_target(target, gpui::Role::Button, name);
    let id = id.clone();
    if root
        .pages
        .canvas
        .viewport()
        .keyboard
        .take_if(|f| matches!(f, Focus::Arrow(at) if *at == id))
        .is_some()
    {
        window.focus(&focus, cx);
    }
    let stop = kit::focus::tab_stop(target, &focus, kit::focus::Ring::Border, window, cx);
    (stop.into_any_element(), label.into_any_element())
}

pub(super) fn bar(
    root: &SplatRoot,
    lines: &[Line],
    cards: &[Card],
    layout: &geometry::Layout,
    view: Rect,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let tab = root.pages.canvas.tab()?;
    if !matches!(root.pages.canvas.mode, Mode::Browse | Mode::Target)
        || tab.view.motion.is_some()
        || root.pages.canvas.editor().is_some()
    {
        return None;
    }
    let room = view.inset(XS);
    let selected = tab
        .arrow()
        .and_then(|id| lines.iter().find(|l| l.edge(&tab.board).id == id));
    let (at, buttons) = if let Some(line) = selected {
        let revision = layout.revision;
        let index = line.route.edge;
        let buttons = ACTIONS.map(|(label, icon, action)| {
            kit::IconButton::new(label, icon, label)
                .hint(label)
                .on_click(cx.listener(move |root, _, window, cx| {
                    act(root, revision, index, action, window, cx)
                }))
        });
        (line.label, Vec::from(buttons))
    } else {
        let id = tab.selected()?;
        let card = tab.board.card(id).filter(|c| c.note())?;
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
    let width = buttons.iter().map(|b| b.width(window)).sum::<Pixels>()
        + XS * (buttons.len() - 1) as f32
        + theme::HAIRLINE_WIDTH * 2.;
    let size = size(width, kit::IconButton::SIZE + theme::HAIRLINE_WIDTH * 2.);
    let last = (room.bottom_right() - size.into()).max(&room.origin);
    let centre = at.center() - point(size.width, size.height) * 0.5;
    let gap = theme::HAIRLINE_WIDTH;
    let places = [
        point(centre.x, at.top() - size.height - gap),
        point(centre.x, at.bottom() + gap),
        point(at.right() + gap, centre.y),
        point(at.left() - size.width - gap, centre.y),
    ];
    let options = places.map(|p| Rect::new(p.clamp(&room.origin, &last), size));
    let clear = |r: &Rect| {
        !lines.iter().any(|l| l.show && r.intersects(&l.label))
            && !selected.is_some_and(|l| {
                l.route.points.windows(2).any(|p| {
                    r.intersects(&Rect::from_corners(p[0].min(&p[1]), p[0].max(&p[1])).dilate(gap))
                })
            })
    };
    let best = options
        .iter()
        .find(|r| !r.intersects(&at) && clear(r))
        .or_else(|| options.iter().find(|r| clear(r)))
        .copied()
        .or_else(|| {
            // If the four nearest spots are busy, step out one row at a time.
            let rows = (room.size.height / size.height).ceil() as usize;
            (1..=rows)
                .flat_map(|n| [-(n as f32), n as f32])
                .map(|n| {
                    let p = centre + point(px(0.), size.height * n);
                    Rect::new(p.clamp(&room.origin, &last), size)
                })
                .find(clear)
        })?;
    let origin = best.origin - view.origin;
    let bar = kit::menu::raised()
        .absolute()
        .left(origin.x)
        .top(origin.y)
        .w(width)
        .occlude()
        .child(kit::h_flex().gap(XS).children(buttons));
    Some(kit::target(bar, "Canvas actions").into_any_element())
}
