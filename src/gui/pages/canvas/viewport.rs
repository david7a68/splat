//! The scrolling plane of a canvas and its cards.
mod geometry;

use super::{Mode, Placement};
use crate::canvas::{Board, Card};
use crate::design::memo::Revision;
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::{Chord, key_table};
use crate::gui::theme::{self, Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Bounds, Context, Div, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, Stateful, StatefulInteractiveElement, Styled,
    Window, div, point, px,
};
use std::cell::Cell;
use std::rc::Rc;

pub(super) const CARD_WIDTH: i32 = 276;
pub(super) const CARD_HEIGHT: i32 = 280;
const GAP: i32 = 36;
// GPUI's div starts a drag above this distance. Its DRAG_THRESHOLD is private.
const DRAG_THRESHOLD: f64 = 2.;

#[derive(Default)]
pub(super) struct State {
    host: Option<crate::Page>,
    pub(super) scroll: ScrollHandle,
    gesture: kit::scroll::Gesture,
    layout: Option<Rc<geometry::Layout>>,
    reveal: Option<String>,
    keyboard: Option<Focus>,
    grab: Point<Pixels>,
    motion: Option<Motion>,
    /// A drop or a return of focus shows no hint until the pointer leaves.
    quiet: Option<String>,
    menu_at: Point<Pixels>,
    hand: Rc<Cell<Option<Point<Pixels>>>>,
}

enum Focus {
    Board,
    Card(String),
    Removed(String),
}

#[derive(Clone)]
struct Drag {
    revision: Revision,
    id: String,
}

struct Motion {
    drag: Drag,
    /// With the arrows: the title that has the keyboard, the arrow that is down and the place.
    /// The release of the arrow is one move with one Undo.
    keys: Option<(gpui::FocusHandle, String, (i32, i32))>,
}

impl State {
    pub(super) fn width(&self) -> Pixels {
        self.scroll.bounds().size.width
    }

    pub(super) fn preview(&self) -> Self {
        let scroll = ScrollHandle::default();
        scroll.set_offset(self.scroll.offset());
        Self {
            scroll,
            host: self.host,
            layout: self.layout.clone(),
            ..Self::default()
        }
    }

    pub(super) fn title_visible(&self, card: &Card) -> bool {
        let Some(layout) = &self.layout else {
            return false;
        };
        let rect = layout.rect(card) + self.scroll.offset();
        let title = Bounds::new(
            rect.origin,
            gpui::size(rect.size.width, Density::Read.row()),
        );
        let room = self.scroll.bounds().size;
        title.left() >= Pixels::ZERO
            && title.right() <= room.width
            && title.top() >= Pixels::ZERO
            && title.bottom() <= room.height
    }

    pub(super) fn resume(&mut self, id: &str) {
        self.keyboard = Some(Focus::Card(id.to_owned()));
    }

    pub(super) fn reveal(&mut self, id: &str) {
        self.reveal = Some(id.to_owned());
    }

    pub(super) fn return_to(&mut self, id: &str) {
        self.resume(id);
        self.reveal(id);
    }

    pub(super) fn focus_board(&mut self) {
        self.keyboard = Some(Focus::Board);
    }

    pub(super) fn removed(&mut self, id: String) {
        self.keyboard = Some(Focus::Removed(id));
    }

    pub(super) fn cancel_nudge(&mut self) -> bool {
        let nudge = self.motion.take_if(|motion| motion.keys.is_some());
        nudge.is_some()
    }

    fn point(&self, at: Point<Pixels>) -> Point<Pixels> {
        at - self.scroll.bounds().origin - self.scroll.offset()
    }

    fn destination(&self, window: &Window) -> (i32, i32) {
        let to = self.point(window.mouse_position()) - self.grab;
        let whole = |at: Pixels| f32::from(at).round() as i32;
        (whole(to.x), whole(to.y))
    }
}

fn neighbour(board: &Board, id: &str, direction: &str) -> Option<String> {
    let centre = |card: &Card| {
        let twice = |at: i32, size: i32| i64::from(at) * 2 + i64::from(size);
        let (width, height) = (card.width.max(CARD_WIDTH), card.height.max(CARD_HEIGHT));
        (twice(card.x, width), twice(card.y, height))
    };
    let (x, y) = centre(board.card(id)?);
    let others = board.cards().iter().filter(|card| card.id != id);
    let distances = others.filter_map(|card| {
        let (cx, cy) = centre(card);
        let (dx, dy) = (cx - x, cy - y);
        let (along, across) = match direction {
            "left" => (-dx, dy.abs()),
            "right" => (dx, dy.abs()),
            "up" => (-dy, dx.abs()),
            "down" => (dy, dx.abs()),
            _ => return None,
        };
        let ahead = along > 0;
        ahead.then_some(((across > along, along + across, across), &card.id))
    });
    let nearest = distances.min_by_key(|(distance, _)| *distance);
    nearest.map(|(_, id)| id.clone())
}

pub(super) fn next_position(board: &Board, room: Pixels) -> (i32, i32) {
    let step = CARD_WIDTH + GAP;
    let columns = ((f32::from(room - S * 2.) as i32 + GAP) / step).max(1);
    let end = |at: i32, size: i32, least: i32| at.saturating_add(size.max(least) + GAP);
    let bottom = |x: i32| {
        let cards = board.cards().iter();
        let over =
            cards.filter(|card| card.x < x + step && end(card.x, card.width, CARD_WIDTH) > x);
        let ends = over.map(|card| end(card.y, card.height, CARD_HEIGHT));
        ends.max().unwrap_or(0)
    };
    let places = (0..columns).map(|column| (column * step, bottom(column * step)));
    places.min_by_key(|&(_, y)| y).unwrap_or_default()
}

fn place(root: &mut SplatRoot, drag: &Drag, (x, y): (i32, i32)) {
    if !super::at_revision(root, drag.revision) {
        return;
    }
    let searching = matches!(root.pages.canvas.mode, Mode::Search(..));
    if super::selected(root) != Some(&drag.id) || searching {
        super::choose_card(root, &drag.id);
    }
    let canvas = &mut root.pages.canvas;
    canvas.change(|board| board.move_card(&drag.id, x, y));
    canvas.viewport().reveal(&drag.id);
}

key_table::actions! {
    CardKey, CARD_KEYS {
        Menu [Chord::Shift("f10"), Chord::Plain("menu")] => "Show card actions",
        Remove [Chord::Plain("delete")] => "Remove the card from the canvas",
        Move [Chord::Arrows] => "Move the card",
        Far [Chord::ShiftArrows] => "Move the card five steps",
        Neighbour [Chord::CtrlAltArrows] => "Go to the next card in that direction",
        Arrow [Chord::Plain("a")] => "Draw an arrow to another card",
    }
}

pub(crate) fn key_section() -> key_table::Section {
    let place = "the card title has the keyboard";
    key_table::Section::in_mode("On a canvas card", place, CARD_KEYS).note(
        "Enter edits the note or reconnects a missing note. Escape returns to its title or cancels a move. Drag empty space to pan.",
    )
}

fn card_key(event: &gpui::KeyDownEvent, cx: &gpui::App) -> Option<CardKey> {
    let (key, held) = (&event.keystroke.key, event.keystroke.modifiers);
    key_table::find(CARD_KEYS, key, held, held.secondary(cx))
}

fn header_key(
    root: &mut SplatRoot,
    drag: &Drag,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let (id, key) = (drag.id.as_str(), event.keystroke.key.as_str());
    let plain = !event.keystroke.modifiers.modified();
    if key == "escape" && plain && root.pages.canvas.viewport().cancel_nudge() {
        return true;
    }
    let action = card_key(event, cx).filter(|action| !matches!(action, CardKey::Menu));
    let Some(action) = action else { return false };
    let busy = super::connect_mode(root) || cx.has_active_drag();
    let steps = match action {
        _ if busy => return true,
        // Tab only moves focus. Selecting here would move the card to the end of the tab order.
        _ if super::selected(root) != Some(id) && !matches!(action, CardKey::Neighbour) => {
            return true;
        }
        CardKey::Arrow | CardKey::Remove if event.is_held => return true,
        CardKey::Arrow => {
            super::controls::draw_arrow(root, id, true, window, cx);
            return true;
        }
        CardKey::Remove => {
            super::controls::remove(root, id, drag.revision);
            return true;
        }
        CardKey::Menu | CardKey::Neighbour => {
            let next = super::board(root).and_then(|board| neighbour(board, id, key));
            if let Some(next) = next {
                super::go_to(root, &next);
            }
            return true;
        }
        CardKey::Move => 1,
        CardKey::Far => 5,
    };
    let step = f32::from(theme::L) as i32 * steps;
    let (dx, dy) = match key {
        "left" => (-step, 0),
        "right" => (step, 0),
        "up" => (0, -step),
        _ => (0, step),
    };
    let card = super::board(root).and_then(|board| board.card(id));
    let start = card.map(|card| (card.x, card.y));
    let (Some(start), Some(title), true) = (
        start,
        window.focused(cx),
        super::at_revision(root, drag.revision),
    ) else {
        return true;
    };
    if matches!(root.pages.canvas.mode, Mode::Search(..)) {
        super::go_to(root, id);
    }
    let state = root.pages.canvas.viewport();
    let moving = state.motion.as_ref().filter(|motion| motion.drag.id == id);
    let (x, y) = match moving.and_then(|motion| motion.keys.as_ref()) {
        Some((_, _, to)) => *to,
        None if event.is_held => return true,
        None => start,
    };
    let to = (x.saturating_add(dx), y.saturating_add(dy));
    let keys = Some((title, key.to_owned(), to));
    state.motion = Some(Motion {
        drag: drag.clone(),
        keys,
    });
    state.reveal(id);
    true
}

fn key_release(
    root: &mut SplatRoot,
    event: &gpui::KeyUpEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let released = root.pages.canvas.viewport().motion.take_if(|motion| {
        let keys = motion.keys.as_ref();
        keys.is_some_and(|(title, key, _)| event.keystroke.key == *key && title.is_focused(window))
    });
    if let Some(Motion {
        drag,
        keys: Some((.., to)),
    }) = released
    {
        place(root, &drag, to);
        cx.notify();
    }
}

fn named(part: &str, id: &str) -> ElementId {
    ElementId::Name(format!("canvas-{part}-{id}").into())
}

struct Drawn<'a> {
    card: &'a Card,
    title: String,
    note: Option<usize>,
    chosen: bool,
    editing: bool,
}

fn header(
    root: &mut SplatRoot,
    drawn: &Drawn<'_>,
    revision: Revision,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (id, title) = (&drawn.card.id, &drawn.title);
    let c = colors();
    let target = named("header", id);
    let focus = kit::focus::own_stop(&target, window, cx);
    let connecting = super::connect_mode(root);
    let state = root.pages.canvas.viewport();
    let asked = |focus: &mut Focus| matches!(focus, Focus::Card(card) if card == id);
    if state.keyboard.take_if(asked).is_some() {
        state.quiet = Some(id.clone());
        window.focus(&focus, cx);
    }
    let moving = state.motion.as_ref().map(|motion| &motion.drag.id);
    let still = moving == Some(id) || state.quiet.as_ref() == Some(id);
    let owner = super::Subject::current(root, id);
    let copied = root.pages.canvas.copied.as_ref();
    let copied = copied.and_then(kit::Copied::owner);
    let grip = match copied.is_some_and(|copied| Some(copied) == owner.as_ref()) {
        _ if connecting => icons::NEXT,
        true => icons::OK,
        false => icons::DRAG,
    };
    let words = match connecting && drawn.chosen {
        true => format!("Arrow from {title}"),
        false => title.clone(),
    };
    let hint = if connecting {
        Some(format!("Draw arrow to {title}"))
    } else {
        let enter = drawn.note.map_or("opens Reconnect", |_| "edits");
        (!still).then(|| format!(
            "{title} · Drag or use arrows to move. Hold Shift for larger steps. Ctrl+Alt+arrows go to another card. A draws an arrow. Enter {enter}. Right-click or Shift+F10 for more."
        ))
    };
    let (pressed, click) = (focus.clone(), id.clone());
    let at = point(px(drawn.card.x as f32), px(drawn.card.y as f32));
    let drag = Drag {
        revision,
        id: id.clone(),
    };
    let key = drag.clone();
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        window.focus(&pressed, cx);
        let state = root.pages.canvas.viewport();
        state.grab = state.point(event.position) - at;
    });
    let click = cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
        let enter = matches!(event, gpui::ClickEvent::Keyboard(key)
            if matches!(key.button, gpui::KeyboardButton::Enter));
        if !enter || super::connect_mode(root) && super::selected(root) == Some(&click) {
            press_card(root, &click, window, cx);
        } else if super::resolved(root, &click).is_some() {
            super::edit_card(root, &click, None);
        } else {
            super::reconnect(root, &click);
        }
        cx.notify();
    });
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        if header_key(root, &key, event, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    });
    let hover = cx.listener(|root, hovered: &bool, _, cx| {
        if !hovered && root.pages.canvas.viewport().quiet.take().is_some() {
            cx.notify();
        }
    });
    let handle = kit::h_flex()
        .id(target)
        .flex_1()
        .min_w_0()
        .relative()
        .gap(XS)
        .h(Density::Read.control())
        .rounded(theme::RADIUS_CONTROL)
        .hover(|style| style.bg(c.hover))
        .cursor_pointer()
        .child(kit::icon(grip, Type::Body, c.muted))
        .child(kit::text::one_line(Type::Strong, c.text, words).min_w_0())
        .on_mouse_down(MouseButton::Left, press)
        .on_click(click)
        .on_key_down(keys)
        .on_hover(hover);
    let handle = match hint {
        Some(hint) => handle.with_tooltip(hint),
        None => handle,
    };
    let handle = kit::named_target(handle, gpui::Role::Button, format!("Card {title}"));
    let mut handle = kit::focus::tab_stop(handle, &focus, kit::focus::Ring::Border, window, cx);
    if !connecting {
        let moved = cx.listener(|root, drag: &Drag, _, _| {
            let drag = drag.clone();
            root.pages.canvas.viewport().motion = Some(Motion { drag, keys: None });
        });
        handle = kit::drag::in_place(handle.cursor_grab(), drag, moved);
    }
    let bar = kit::h_flex().w_full().flex_none().gap(XS).child(handle);
    if connecting {
        return bar.into_any_element();
    }
    let done = drawn.editing.then(|| {
        kit::Button::quiet(named("done", id), "Done")
            .density(Density::Read)
            .on_click(kit::clicked(cx, super::cancel))
    });
    let session = root.app.sessions.gv_selected_note();
    let session = session.filter(|_| owner.is_some() && super::beside_draft(root));
    let insert = session.map(|session| {
        let name = format!("Insert link to {title}");
        kit::IconButton::new(named("insert", id), icons::LINK, name)
            .hint(format!("Insert {title} in {}", session.label()))
            .on_click(super::actions::insert_link(root, id, cx))
    });
    let open = owner.map(|owner| {
        let name = format!("Open {title} in World");
        kit::IconButton::new(named("open", id), icons::OPEN_OUT, name.clone())
            .hint(format!("{name}. Alt+Left returns to the canvas."))
            .on_click(cx.listener(move |root, _, window, cx| owner.open(root, window, cx)))
    });
    bar.children(done)
        .children(open)
        .children(insert)
        .into_any_element()
}

fn press_card(root: &mut SplatRoot, id: &str, window: &mut Window, cx: &mut gpui::App) {
    if super::connect_mode(root) && super::selected(root) == Some(id) {
        kit::picker::open("canvas-cards", window, cx);
    } else {
        super::choose_card(root, id);
    }
}

/// A press that acts only on the layout that the DM saw.
fn seen(
    cx: &Context<SplatRoot>,
    revision: Revision,
    act: impl Fn(&mut SplatRoot) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root| {
        if super::at_revision(root, revision) {
            act(root);
        }
    })
}

fn outgoing(
    root: &SplatRoot,
    layout: &geometry::Layout,
    id: &str,
    cx: &mut Context<SplatRoot>,
) -> (Option<AnyElement>, Pixels) {
    let Some(board) = super::board(root).filter(|_| !super::connect_mode(root)) else {
        return (None, px(0.));
    };
    let mut rows = kit::v_flex().w_full();
    let mut count = 0;
    let revision = layout.revision;
    for edge in layout.outgoing(board, id).cloned() {
        count += 1;
        let target = super::title(root, &edge.to);
        let words = match edge.label.as_str() {
            "" => target,
            label => format!("{label} · {target}"),
        };
        let show = edge.clone();
        let show = seen(cx, revision, move |root| {
            super::jump(root, Some(&show.from), &show.to);
        });
        let link = kit::Link::new(named("line", &edge.id), words.clone())
            .small()
            .cut()
            .hint(format!("Show card · {words}"))
            .on_click(show);
        let (label, removed) = (edge.clone(), edge.clone());
        let edit = seen(cx, revision, move |root| {
            let field = super::Field::Arrow {
                from: label.from.clone(),
                to: label.to.clone(),
                edge: Some(label.id.clone()),
            };
            root.pages.canvas.open_form(field, label.label.clone());
        });
        let name = format!("Edit label · {words}");
        let button = kit::IconButton::new(named("label", &edge.id), icons::EDIT, name);
        let edit = button.on_click(edit);
        let remove = seen(cx, revision, move |root| {
            super::go_to(root, &removed.from);
            let canvas = &mut root.pages.canvas;
            canvas.change(|board| board.remove_edge(&removed.id));
        });
        let name = format!("Remove arrow · {words}");
        let button = kit::IconButton::new(named("remove-edge", &edge.id), icons::CLOSE, name);
        let remove = button.on_click(remove);
        let arrow = kit::icon(icons::phosphor::ARROW_RIGHT, Type::Body, colors().accent);
        let row = kit::h_flex().w_full().gap(XS).child(arrow);
        let link = div().min_w_0().flex_1().child(link);
        rows = rows.child(row.child(link).child(edit).child(remove));
    }
    if count == 0 {
        return (None, px(0.));
    }
    let height = kit::IconButton::SIZE * count.min(2) as f32;
    let rows = kit::scroll_column(named("arrows", id), rows);
    let links = div().w_full().flex_none().h(height).child(rows);
    (Some(links.into_any_element()), height + XS)
}

fn overview_card(
    root: &SplatRoot,
    frame: Stateful<Div>,
    drawn: &Drawn<'_>,
    layout: &geometry::Layout,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (id, title) = (&drawn.card.id, &drawn.title);
    let c = colors();
    let kind = super::note::card_type(root, id).unwrap_or_else(|| match drawn.note {
        Some(_) => crate::world::type_label(&crate::world::WorldType::NONE),
        None => "Check path".into(),
    });
    let height = layout.rect(drawn.card).size.height;
    let words = Type::Strong.line_px() * 3. + theme::FOCUS_WIDTH * 2.;
    let roomy = height >= words + Type::Small.line_px() + XS + S * 2.;
    let ty = match height < words + XS * 2. {
        true => Type::Small,
        false => Type::Strong,
    };
    let mut hint = format!("{title} · {kind} · {}", drawn.card.file);
    let board = super::board(root).into_iter();
    for edge in board.flat_map(|board| layout.outgoing(board, id)) {
        let to = super::title(root, &edge.to);
        hint.push_str(&format!("\n{} → {to}", edge.label));
    }
    let focus = kit::focus::own_stop(&named("overview", id), window, cx);
    let tip = || {
        kit::tooltip::anchored_named("canvas-links", hint.clone(), format!("Links from {title}"))
    };
    let tip = focus.is_focused(window).then(tip);
    let (to, revision) = (id.clone(), layout.revision);
    let jump = frame
        .p(if roomy { S } else { XS })
        .cursor_pointer()
        .hover(|style| style.bg(c.hover))
        .child(kit::text::lines(ty, c.text, title.clone(), 3))
        .with_tooltip(hint)
        .on_click(seen(cx, revision, move |root| super::jump(root, None, &to)))
        .children(tip)
        .children(roomy.then(|| kit::secondary_text(kind).truncate()));
    let jump = kit::named_target(jump, gpui::Role::Button, format!("Show card {title}"));
    kit::focus::tab_stop(jump, &focus, kit::focus::Ring::Border, window, cx).into_any_element()
}

fn with_menu(
    root: &mut SplatRoot,
    frame: Stateful<Div>,
    id: &str,
    layout: &geometry::Layout,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Stateful<Div> {
    let menu = named(&format!("menu-{:?}", layout.revision), id);
    let (pointer, keys) = (menu.clone(), menu.clone());
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        let state = root.pages.canvas.viewport();
        state.menu_at = state.point(event.position) - origin;
        kit::menu::open_popup(pointer.clone(), window, cx);
        cx.stop_propagation();
    });
    let key = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        if matches!(card_key(event, cx), Some(CardKey::Menu)) {
            root.pages.canvas.viewport().menu_at = point(S, Density::Read.control() + XS);
            kit::menu::open_popup(keys.clone(), window, cx);
            cx.stop_propagation();
        }
    });
    let open = kit::menu::is_open(&menu, window, cx).then(|| {
        let at = root.pages.canvas.viewport().menu_at;
        super::controls::card_menu(root, menu, id, layout.revision, cx).at(at)
    });
    let frame = frame.on_mouse_down(MouseButton::Right, press);
    frame.on_key_down(key).children(open)
}

fn missing_note(card: &Card, cx: &Context<SplatRoot>) -> AnyElement {
    let id = card.id.clone();
    let reconnect = kit::Button::secondary(named("reconnect", &id), "Reconnect")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| super::reconnect(root, &id)));
    let path = kit::text::path_line(Type::Small, colors().muted, card.file.clone());
    let column = kit::v_flex().flex_1().min_h_0().gap(XS);
    let column = column.child(kit::secondary_text("Check the note path"));
    column.child(path).child(reconnect).into_any_element()
}

fn render_card(
    root: &mut SplatRoot,
    card: &Card,
    layout: &geometry::Layout,
    reveal: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = &card.id;
    let drawn = Drawn {
        card,
        title: super::title(root, id),
        note: super::resolved(root, id),
        chosen: super::selected(root) == Some(id.as_str()),
        editing: super::editing(root, id),
    };
    let mode = |root: &SplatRoot, new: bool| match root.pages.canvas.editor() {
        Some(super::note::State::New) => new,
        Some(super::note::State::Open(_)) => !new,
        _ => false,
    };
    let new = drawn.chosen && mode(root, true);
    let connecting = super::connect_mode(root);
    let rect = layout.rect(card);
    let c = colors();
    let mut frame = kit::v_flex()
        .id(named("card", id))
        .absolute()
        .left(rect.left())
        .top(rect.top())
        .w(rect.size.width)
        .h(rect.size.height)
        .overflow_hidden()
        .occlude()
        .gap(XS)
        .bg(c.raised)
        .rounded(theme::RADIUS_LAYER)
        .border(theme::FOCUS_WIDTH)
        .border_color(if drawn.chosen { c.accent } else { c.hairline });
    let shown = || kit::reveal::reveal(kit::reveal::Align::Least);
    if !connecting {
        frame = with_menu(root, frame, id, layout, rect.origin, window, cx);
    }
    if matches!(layout.view, geometry::View::Overview(_)) {
        let frame = frame.children(reveal.then(shown));
        return overview_card(root, frame, &drawn, layout, window, cx);
    }
    if drawn.chosen {
        let group = kit::focus::own_handle(&named("card", id), window, cx);
        frame = kit::focus::tab_stop(frame, &group, kit::focus::Ring::None, window, cx);
    }
    let header = header(root, &drawn, layout.revision, window, cx);
    frame = frame.px(S).py(XS).child(header);
    let (arrows, arrows_height) = outgoing(root, layout, id, cx);
    let body = if let Some(at) = drawn.note {
        let kind = super::note::card_type(root, id);
        let (fields, above) = super::properties::render(root, id, kind, drawn.chosen, cx);
        frame = frame.children(fields);
        let width = rect.size.width - (S + theme::FOCUS_WIDTH) * 2.;
        let around = (XS + theme::FOCUS_WIDTH) * 2. + Density::Read.control() + XS;
        let height = rect.size.height - around - above - arrows_height;
        let mut hits = kit::markdown::CardHits::default();
        let note = super::note::render(root, id, at, (width, height), &mut hits, window, cx);
        let body = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(note);
        if drawn.editing {
            body.into_any_element()
        } else {
            let edit = id.clone();
            let click = cx.listener(move |root, event: &gpui::ClickEvent, _, cx| {
                super::edit_card(root, &edit, Some(hits.at(event.position())));
                cx.notify();
            });
            let body = body.id(named("preview", id)).cursor_text().on_click(click);
            kit::target(body, format!("Edit {}", drawn.title)).into_any_element()
        }
    } else {
        missing_note(card, cx)
    };
    frame = frame.child(body);
    if connecting {
        let target = id.clone();
        let cover = div().id(named("target", id)).absolute().inset_0();
        let cover = cover
            .occlude()
            .cursor_pointer()
            .hover(|style| style.border(theme::FOCUS_WIDTH).border_color(c.accent))
            .on_click(cx.listener(move |root, _, window, cx| {
                press_card(root, &target, window, cx);
                cx.notify();
            }));
        frame = frame.child(cover);
    }
    let opened = new && mode(root, false);
    let frame = frame
        .children(arrows)
        .children((reveal || opened).then(shown));
    #[cfg(test)]
    let frame = kit::target(frame, format!("Canvas card {}", drawn.title));
    frame.into_any_element()
}

fn background(
    scroll: ScrollHandle,
    hand: Rc<Cell<Option<Point<Pixels>>>>,
    layout: Rc<geometry::Layout>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let start = hand.clone();
    let press = cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
        start.set(Some(event.position));
        if matches!(root.pages.canvas.mode, Mode::Form(_)) {
            super::cancel(root);
            cx.notify();
        }
    });
    let add = cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
        let current = super::at_revision(root, layout.revision);
        let state = &mut root.pages.canvas;
        let free = matches!(state.mode, Mode::Browse) || state.adding();
        let point = state.viewport().point(window.mouse_position());
        if event.click_count() == 2 && free && current {
            super::search(root, Placement::Add(Some(layout.position(point))));
            cx.notify();
        } else if matches!(state.mode, Mode::Browse)
            && matches!(event, gpui::ClickEvent::Mouse(click) if (click.up.position - click.down.position).magnitude() <= DRAG_THRESHOLD)
        {
            state.select(None);
            cx.notify();
        }
    });
    div()
        .id("canvas-background")
        .absolute()
        .inset_0()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, press)
        .on_click(add)
        .child(kit::on_paint(move |_, window, _| {
            let (moves, up) = (hand.clone(), hand.clone());
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                if !phase.capture() || moves.get().is_none() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) || cx.has_active_drag() {
                    moves.set(None);
                } else if let Some(last) = moves.replace(Some(event.position)) {
                    kit::scroll::pan_by(&scroll, event.position - last, window);
                }
            });
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, _| up.set(None));
            window.on_mouse_event(move |_: &gpui::MouseExitEvent, _, _, _| hand.set(None));
        }))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let overview = matches!(root.pages.canvas.mode, Mode::Overview(_));
    let page = root.app.page;
    let reading = root.pages.canvas.reading().scroll.bounds().size;
    let state = root.pages.canvas.viewport();
    let moved_page = state.host.replace(page) != Some(page);
    let (scroll, gesture) = (state.scroll.clone(), state.gesture.clone());
    let hand = state.hand.clone();
    let mut reveal = state.reveal.take();
    let previous = state.layout.take();
    state.motion.take_if(|motion| match &motion.keys {
        Some((title, ..)) => !title.is_focused(window),
        None => !cx.has_active_drag(),
    });
    let moving = state.motion.as_ref().map(|motion| {
        let to = motion.keys.as_ref().map(|(.., to)| *to);
        let to = to.unwrap_or_else(|| state.destination(window));
        (motion.drag.clone(), to)
    });
    let Some(board) = super::board(root) else {
        return div().into_any_element();
    };
    // The Session pane is narrower than World, so the selected card can be out of view.
    if moved_page && reveal.is_none() {
        reveal = super::selected(root).map(str::to_owned);
    }
    if previous.is_none() && reveal.is_none() {
        reveal = board.cards().first().map(|card| card.id.clone());
    }
    let unmeasured = scroll.bounds().size.width == px(0.);
    let room = if unmeasured {
        reading
    } else {
        scroll.bounds().size
    };
    let projection = match overview {
        true => geometry::View::Overview(room),
        false => geometry::View::Reading((room.width - S * 2.).max(px(180.))),
    };
    let layout = previous
        .filter(|layout| layout.revision == board.revision() && layout.view == projection)
        .unwrap_or_else(|| Rc::new(geometry::Layout::new(board, projection)));
    let view = Bounds::new(Point::default() - scroll.offset(), room);
    let front = reveal.as_deref().or_else(|| super::selected(root));
    let moving = moving.filter(|(drag, _)| drag.revision == layout.revision);
    let moving = moving.and_then(|(drag, (x, y))| {
        Some(Card {
            x,
            y,
            ..board.card(&drag.id)?.clone()
        })
    });
    let (cards, lines) = layout.visible(board, view, front, moving.as_ref());
    let empty = board.cards().is_empty() && !matches!(root.pages.canvas.mode, Mode::Search(..));
    let state = root.pages.canvas.viewport();
    if unmeasured {
        state.reveal = reveal.clone();
    }
    state.layout = Some(layout.clone());
    let arrows = kit::on_paint(move |bounds, window, _| {
        let mut path = gpui::PathBuilder::stroke(theme::FOCUS_WIDTH);
        for (from, to) in &lines {
            geometry::arrow(&mut path, *from + bounds.origin, *to + bounds.origin);
        }
        if let Ok(path) = path.build()
            && !lines.is_empty()
        {
            window.paint_path(path, colors().accent);
        }
    });
    let start = "Double-click here or choose Add note to start.";
    let mut plane = div()
        .relative()
        .min_w_full()
        .min_h_full()
        .w(layout.extent.width)
        .h(layout.extent.height)
        .child(background(scroll.clone(), hand, layout.clone(), cx))
        .child(arrows)
        .children(empty.then(|| kit::secondary_text(start).m(theme::L)));
    for card in cards {
        let reveal = reveal.as_ref() == Some(&card.id);
        plane = plane.child(render_card(root, &card, &layout, reveal, window, cx));
    }
    let help = "Alt+wheel pans vertically. Alt+Shift+wheel pans horizontally.";
    let plane = kit::scroll::plane("canvas-scroll", &scroll, &gesture, true, help, S, plane);
    let scroll = scroll.clone();
    let settle = kit::on_paint(move |_, window, _| {
        let now = Bounds::new(Point::default() - scroll.offset(), scroll.bounds().size);
        if now != view {
            kit::refresh_next_frame(window);
        }
    });
    // Over the cards, so that a card can land on another one.
    let drop = div().id("canvas-drop").absolute().inset_0();
    let revision = layout.revision;
    let drop = kit::drag::target(
        drop,
        move |drag: &Drag, _| drag.revision == revision,
        |_| kit::drag::Mark::Into,
        cx.listener(|root, drag: &Drag, window, cx| {
            let to = root.pages.canvas.viewport().destination(window);
            place(root, drag, to);
            root.pages.canvas.viewport().quiet = Some(drag.id.clone());
            cx.notify();
        }),
    );
    let focus = kit::focus::own_handle(&"canvas-area".into(), window, cx);
    let state = root.pages.canvas.viewport();
    match state.keyboard.take() {
        Some(Focus::Board) => window.focus(&focus, cx),
        Some(Focus::Removed(id)) => {
            let lost = kit::focus::own_handle(&named("card", &id), window, cx);
            if lost.contains_focused(window, cx) {
                window.focus(&focus, cx);
            }
        }
        pending => state.keyboard = pending,
    }
    let board_focus = focus.clone();
    let area = div()
        .id("canvas-area")
        .on_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                if empty
                    && board_focus.is_focused(window)
                    && event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.modified()
                    && !event.is_held
                {
                    super::add_note(root);
                    cx.stop_propagation();
                    cx.notify();
                }
            }),
        )
        .capture_key_up(cx.listener(key_release))
        .w_full()
        .flex_1()
        .min_h_0()
        .relative()
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().well)
        .bg(colors().well)
        .rounded(theme::RADIUS_CONTROL)
        .child(plane)
        .child(settle)
        .child(drop)
        .children(floating(root, &layout, view, window, cx));
    let area = kit::focus::tab_stop(area, &focus, kit::focus::Ring::Edge, window, cx);
    kit::target(area, "Canvas area").into_any_element()
}

fn floating(
    root: &mut SplatRoot,
    layout: &geometry::Layout,
    view: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let raised = |rect: Bounds<Pixels>| {
        let raised = kit::menu::raised().absolute();
        let raised = raised.left(rect.left()).top(rect.top());
        raised.w(rect.size.width).occlude().p(S)
    };
    if let Mode::Search(placement, _) = &root.pages.canvas.mode {
        let position = match placement {
            Placement::Add(at) => *at,
            Placement::Reconnect(_) => None,
        };
        let (rect, over) = layout.picker(view, position);
        let inset = S + theme::HAIRLINE_WIDTH;
        let search = super::actions::render(root, rect.size.width - inset * 2., window, cx);
        let picker = raised(rect).h(rect.size.height).child(search);
        let picker = match over {
            true => kit::target(picker.border_color(colors().accent), "New card position"),
            false => picker,
        };
        let picker = kit::target(picker, "Canvas note picker");
        return Some(picker.into_any_element());
    }
    let (form, from, to) = super::controls::arrow_form(root, cx)?;
    let rect = layout.label(view, super::board(root)?, &from, &to);
    let form = kit::scroll_column("canvas-arrow-form", form).fit();
    let label = raised(rect).max_h(rect.size.height).flex().flex_col();
    let label = label.child(form);
    Some(label.into_any_element())
}
