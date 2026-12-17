//! A board has one two-axis scroll position. Keyboard moves and header
//! drops use the same checked change. A held card comes forward until release.
mod geometry;

use crate::canvas::Card;
use crate::design::memo::Revision;
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::{Chord, key_table};
use crate::gui::theme::{self, Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div, point, px,
};
use std::cell::Cell;
use std::rc::Rc;

// Dimensions in the JSON Canvas coordinate system.
pub(super) const CARD_WIDTH: i32 = 276;
pub(super) const CARD_HEIGHT: i32 = 280;
const GAP: i32 = 36;

#[derive(Default)]
pub(super) struct State {
    host: Option<crate::Page>,
    pub(super) scroll: gpui::ScrollHandle,
    gesture: kit::scroll::Gesture,
    layout: Option<Rc<geometry::Layout>>,
    reveal: Option<String>,
    keyboard: Option<Focus>,
    grab: Point<Pixels>,
    motion: Motion,
    menu_at: Point<Pixels>,
    hand: Rc<Cell<Option<Point<Pixels>>>>,
}

enum Focus {
    Add,
    Card(String),
}

impl State {
    pub(super) fn width(&self) -> Pixels {
        self.scroll.bounds().size.width
    }

    /// Searching can pan independently, starting at the same point.
    pub(super) fn preview(&self) -> Self {
        let scroll = gpui::ScrollHandle::default();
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
        let room = self.scroll.bounds().size;
        rect.left() >= Pixels::ZERO
            && rect.right() <= room.width
            && rect.top() >= Pixels::ZERO
            && rect.top() + Density::Read.control() + S <= room.height
    }

    pub(super) fn resume(&mut self, id: &str) {
        self.keyboard = Some(Focus::Card(id.to_owned()));
    }

    pub(super) fn return_to(&mut self, id: &str) {
        self.resume(id);
        self.reveal = Some(id.to_owned());
    }

    pub(super) fn focus_add(&mut self) {
        self.keyboard = Some(Focus::Add);
    }

    pub(super) fn take_add(&mut self) -> bool {
        if matches!(self.keyboard, Some(Focus::Add)) {
            self.keyboard = None;
            true
        } else {
            false
        }
    }
}

/// Prefer a card in line with the source. Break equal distances by file
/// order so the same press on the same layout always reaches the same card.
pub(super) fn neighbour(
    board: &crate::canvas::Board,
    id: &str,
    direction: Option<&str>,
) -> Option<String> {
    let source = board.card(id)?;
    let centre = |card: &Card| {
        (
            i64::from(card.x) * 2 + i64::from(card.width.max(CARD_WIDTH)),
            i64::from(card.y) * 2 + i64::from(card.height.max(CARD_HEIGHT)),
        )
    };
    let (x, y) = centre(source);
    board
        .cards()
        .iter()
        .filter(|card| card.id != id)
        .filter_map(|card| {
            let (cx, cy) = centre(card);
            let (dx, dy) = (cx - x, cy - y);
            let (along, across) = match direction {
                Some("left") => (-dx, dy.abs()),
                Some("right") => (dx, dy.abs()),
                Some("up") => (-dy, dx.abs()),
                Some("down") => (dy, dx.abs()),
                Some(_) => return None,
                None => (dx.abs() + dy.abs(), 0),
            };
            (along > 0 || direction.is_none())
                .then_some(((across > along, along + across, across), &card.id))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, id)| id.clone())
}

pub(super) fn reveal(root: &mut SplatRoot, id: &str) {
    root.pages.canvas.active.viewport.reveal = Some(id.to_owned());
}

/// The shortest column that fits the current panel. A card the DM has
/// moved across two columns occupies both for the next automatic placement.
pub(super) fn next_position(board: &crate::canvas::Board, room: Pixels) -> (i32, i32) {
    let columns = ((f32::from(room - S * 2.) as i32 + GAP) / (CARD_WIDTH + GAP)).max(1);
    (0..columns)
        .map(|col| {
            let x = col * (CARD_WIDTH + GAP);
            let y = board
                .cards()
                .iter()
                .filter(|card| {
                    card.x < x + CARD_WIDTH + GAP
                        && card
                            .x
                            .saturating_add(card.width.max(CARD_WIDTH))
                            .saturating_add(GAP)
                            > x
                })
                .map(|card| {
                    card.y
                        .saturating_add(card.height.max(CARD_HEIGHT))
                        .saturating_add(GAP)
                })
                .max()
                .unwrap_or(0);
            (x, y)
        })
        .min_by_key(|&(_, y)| y)
        .unwrap_or_default()
}

#[derive(Clone)]
struct Drag {
    revision: Revision,
    id: String,
}

#[derive(Default)]
enum Motion {
    #[default]
    Idle,
    Moving(Drag),
    /// Repeated arrow events move the preview. Releasing the arrow
    /// commits the full distance as one move with one Undo.
    Nudging {
        drag: Drag,
        title: gpui::FocusHandle,
        key: String,
        to: (i32, i32),
    },
    /// The same hover continues across release. Wait for a fresh one before showing a hint.
    Dropped(String),
}

impl State {
    pub(super) fn cancel_nudge(&mut self) -> bool {
        if matches!(self.motion, Motion::Nudging { .. }) {
            self.motion = Motion::Idle;
            return true;
        }
        false
    }

    fn destination(&self, window: &Window) -> (i32, i32) {
        let to = window.mouse_position()
            - self.scroll.bounds().origin
            - self.scroll.offset()
            - self.grab;
        (
            f32::from(to.x).round() as i32,
            f32::from(to.y).round() as i32,
        )
    }
}

fn drop_card(root: &mut SplatRoot, drag: &Drag, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if super::board(root).is_some_and(|board| board.revision() == drag.revision) {
        let (x, y) = root.pages.canvas.viewport().destination(window);
        place(root, &drag.id, x, y);
        root.pages.canvas.viewport().motion = Motion::Dropped(drag.id.clone());
        cx.notify();
    }
}

fn place(root: &mut SplatRoot, id: &str, x: i32, y: i32) {
    if super::selected(root) != Some(id)
        || matches!(root.pages.canvas.mode, super::Mode::Search { .. })
    {
        super::choose_card(root, id);
    }
    super::move_card(root, id, x, y);
    reveal(root, id);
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
    key_table::Section::in_mode(
        "On a canvas card",
        "the card title has the keyboard",
        CARD_KEYS,
    )
    .note("Enter edits the note or reconnects a missing note. Escape returns to its title or cancels a move. Drag empty space to pan.")
}

fn card_key(event: &gpui::KeyDownEvent, cx: &gpui::App) -> Option<CardKey> {
    let stroke = &event.keystroke;
    key_table::find(
        CARD_KEYS,
        &stroke.key,
        stroke.modifiers,
        stroke.modifiers.secondary(cx),
    )
}

fn header_key(
    root: &mut SplatRoot,
    id: &str,
    revision: Revision,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let key = event.keystroke.key.as_str();
    if key == "escape"
        && !event.keystroke.modifiers.modified()
        && root.pages.canvas.viewport().cancel_nudge()
    {
        return true;
    }
    let Some(action) = card_key(event, cx) else {
        return false;
    };
    let step = (f32::from(theme::L) as i32)
        * match action {
            CardKey::Menu => return false,
            CardKey::Neighbour => {
                if !super::connect_mode(root)
                    && !cx.has_active_drag()
                    && let Some(id) =
                        super::board(root).and_then(|board| neighbour(board, id, Some(key)))
                {
                    super::go_to(root, &id);
                }
                return true;
            }
            CardKey::Arrow => {
                if !cx.has_active_drag()
                    && !event.is_held
                    && super::board(root).is_some_and(|board| board.cards().len() >= 2)
                {
                    super::controls::draw_arrow(root, id, true, window, cx);
                }
                return true;
            }
            CardKey::Remove => {
                if !super::connect_mode(root) && !cx.has_active_drag() && !event.is_held {
                    super::controls::remove(root, id, revision);
                }
                return true;
            }
            CardKey::Move => 1,
            CardKey::Far => 5,
        };
    let (dx, dy) = match key {
        "left" => (-step, 0),
        "right" => (step, 0),
        "up" => (0, -step),
        "down" => (0, step),
        _ => return false,
    };
    if !super::connect_mode(root)
        && !cx.has_active_drag()
        && let Some(title) = window.focused(cx)
        && super::board(root).is_some_and(|board| board.revision() == revision)
        && let Some(card) = super::board(root).and_then(|board| board.card(id))
    {
        let start = (card.x, card.y);
        if super::selected(root) != Some(id)
            || matches!(root.pages.canvas.mode, super::Mode::Search { .. })
        {
            super::go_to(root, id);
        }
        let state = root.pages.canvas.viewport();
        let (x, y) = match &state.motion {
            Motion::Nudging { drag, to, .. } if drag.revision == revision && drag.id == id => *to,
            _ if event.is_held => return true,
            _ => start,
        };
        state.motion = Motion::Nudging {
            drag: Drag {
                revision,
                id: id.to_owned(),
            },
            title,
            key: key.to_owned(),
            to: (x.saturating_add(dx), y.saturating_add(dy)),
        };
        state.reveal = Some(id.to_owned());
    }
    true
}

fn key_release(
    root: &mut SplatRoot,
    event: &gpui::KeyUpEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = root.pages.canvas.viewport();
    let Motion::Nudging {
        drag,
        title,
        key,
        to,
    } = &state.motion
    else {
        return;
    };
    if event.keystroke.key != *key || !title.is_focused(window) {
        return;
    }
    let (drag, (x, y)) = (drag.clone(), *to);
    state.motion = Motion::Idle;
    if super::board(root).is_some_and(|board| board.revision() == drag.revision) {
        place(root, &drag.id, x, y);
    }
    cx.notify();
}

fn header(
    root: &mut SplatRoot,
    card: &Card,
    title: &str,
    revision: Revision,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = &card.id;
    let c = colors();
    let target = ElementId::Name(format!("canvas-header-{id}").into());
    let focus = kit::focus::own_stop(&target, window, cx);
    let keyboard = &mut root.pages.canvas.viewport().keyboard;
    if matches!(keyboard.as_ref(), Some(Focus::Card(card)) if card == id) {
        *keyboard = None;
        window.focus(&focus, cx);
    }
    let pressed = focus.clone();
    let at = point(px(card.x as f32), px(card.y as f32));
    let click = id.clone();
    let key = id.clone();
    let connecting = super::connect_mode(root);
    let owner = super::Subject::current(root, id);
    let copied = root
        .pages
        .canvas
        .copied
        .as_ref()
        .and_then(kit::Copied::owner)
        .is_some_and(|receipt| Some(receipt) == owner.as_ref());
    let grip = if connecting {
        icons::NEXT
    } else if copied {
        icons::OK
    } else {
        icons::DRAG
    };
    let words = if connecting && super::selected(root) == Some(id) {
        format!("Arrow from {title}")
    } else {
        title.to_owned()
    };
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
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                window.focus(&pressed, cx);
                let state = root.pages.canvas.viewport();
                state.grab =
                    event.position - state.scroll.bounds().origin - state.scroll.offset() - at;
            }),
        )
        .on_click(
            cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
                if super::connect_mode(root) && super::selected(root) == Some(&click) {
                    kit::picker::open("canvas-cards", window, cx);
                } else if let gpui::ClickEvent::Keyboard(key) = event
                    && matches!(key.button, gpui::KeyboardButton::Enter)
                {
                    if super::resolved(root, &click).is_some() {
                        super::edit_card(root, &click, None);
                    } else {
                        super::reconnect(root, &click);
                    }
                } else {
                    super::choose_card(root, &click);
                }
                cx.notify();
            }),
        )
        .on_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                if header_key(root, &key, revision, event, window, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }),
        );
    let handle = match &root.pages.canvas.viewport().motion {
        _ if connecting => handle.with_tooltip(format!("Draw arrow to {title}")),
        Motion::Moving(drag) | Motion::Nudging { drag, .. } if drag.id == *id => handle,
        Motion::Dropped(card) if card == id => {
            let dropped = id.clone();
            handle.on_hover(cx.listener(move |root, hovered: &bool, _, cx| {
                let state = root.pages.canvas.viewport();
                if !hovered && matches!(&state.motion, Motion::Dropped(card) if card == &dropped) {
                    state.motion = Motion::Idle;
                    cx.notify();
                }
            }))
        }
        _ => {
            let enter = if super::resolved(root, id).is_some() {
                "edits"
            } else {
                "opens Reconnect"
            };
            handle.with_tooltip(format!(
                "{title} · Drag or use arrows to move. Hold Shift for larger steps. Ctrl+Alt+arrows go to another card. A draws an arrow. Enter {enter}. Right-click or Shift+F10 for more."
            ))
        }
    };
    let handle = kit::named_target(handle, gpui::Role::Button, format!("Card {title}"));
    let handle = kit::focus::tab_stop(handle, &focus, kit::focus::Ring::Border, window, cx);
    let handle = if connecting {
        handle
    } else {
        kit::drag::in_place(
            handle.cursor_grab(),
            Drag {
                revision,
                id: id.clone(),
            },
            cx.listener(|root, drag: &Drag, _, _| {
                root.pages.canvas.viewport().motion = Motion::Moving(drag.clone());
            }),
        )
    };
    let mut bar = kit::h_flex().w_full().flex_none().gap(XS).child(handle);
    if super::editing(root, id) {
        bar = bar.child(
            kit::Button::quiet(ElementId::Name(format!("canvas-done-{id}").into()), "Done")
                .density(Density::Read)
                .on_click(kit::clicked(cx, super::finish_editing)),
        );
    }
    if !connecting && let Some(owner) = owner {
        bar = bar.child(
            kit::IconButton::new(
                ElementId::Name(format!("canvas-open-{id}").into()),
                icons::OPEN_OUT,
                format!("Open {title} in World"),
            )
            .hint(format!(
                "Open {title} in World. Alt+Left returns to the canvas."
            ))
            .on_click(cx.listener(move |root, _, window, cx| {
                owner.open(root, window, cx);
            })),
        );
    }
    if !connecting
        && super::beside_draft(root)
        && super::resolved(root, id).is_some()
        && let Some(session) = root.app.sessions.gv_selected_note()
    {
        bar = bar.child(
            kit::IconButton::new(
                ElementId::Name(format!("canvas-insert-{id}").into()),
                icons::LINK,
                format!("Insert link to {title}"),
            )
            .hint(format!("Insert {title} in {}", session.label()))
            .on_click(super::actions::insert_link(root, id, cx)),
        );
    }
    bar.into_any_element()
}

fn outgoing(
    root: &SplatRoot,
    layout: &geometry::Layout,
    id: &str,
    cx: &mut Context<SplatRoot>,
) -> (Option<AnyElement>, Pixels) {
    let Some(board) = super::board(root).filter(|_| !super::connect_mode(root)) else {
        return (None, gpui::Pixels::ZERO);
    };
    let mut rows = kit::v_flex().w_full();
    let mut count = 0;
    for edge in layout.outgoing(board, id) {
        count += 1;
        let target = super::title(root, &edge.to);
        let words = if edge.label.is_empty() {
            target.clone()
        } else {
            format!("{} · {target}", edge.label)
        };
        let field = super::Input::Arrow {
            board: board.name().to_owned(),
            from: edge.from.clone(),
            to: edge.to.clone(),
            edge: Some(edge.id.clone()),
        };
        let remove = edge.id.clone();
        let to = edge.to.clone();
        let revision = layout.revision;
        let from = id.to_owned();
        let source = from.clone();
        rows = rows.child(
            kit::h_flex()
                .w_full()
                .gap(XS)
                .child(kit::icon(
                    icons::phosphor::ARROW_RIGHT,
                    Type::Body,
                    colors().accent,
                ))
                .child(
                    div().min_w_0().flex_1().child(
                        kit::Link::new(
                            ElementId::Name(format!("canvas-line-{}", edge.id).into()),
                            words.clone(),
                        )
                        .small()
                        .cut()
                        .hint(format!("Show card · {words}"))
                        .on_click(kit::clicked(cx, move |root| {
                            if super::board(root).is_some_and(|b| b.revision() == revision) {
                                super::jump(root, Some(&source), &to);
                            }
                        })),
                    ),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("canvas-label-{}", edge.id).into()),
                        icons::EDIT,
                        format!("Edit label · {words}"),
                    )
                    .on_click(kit::clicked(cx, move |root| {
                        if super::board(root).is_some_and(|b| b.revision() == revision) {
                            root.pages.canvas.reset();
                            root.pages.canvas.mode = super::Mode::Form {
                                purpose: super::Purpose::Field(field.clone()),
                                focus: true,
                            };
                        }
                    })),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("canvas-remove-edge-{}", edge.id).into()),
                        icons::CLOSE,
                        format!("Remove arrow · {words}"),
                    )
                    .on_click(kit::clicked(cx, move |root| {
                        if super::board(root).is_some_and(|b| b.revision() == revision) {
                            super::go_to(root, &from);
                            super::change(root, |b| b.remove_edge(&remove));
                        }
                    })),
                ),
        );
    }
    let height = kit::IconButton::SIZE * count.min(2) as f32;
    let links = (count > 0).then(|| {
        div()
            .w_full()
            .flex_none()
            .h(height)
            .child(kit::scroll_column(
                ElementId::Name(format!("canvas-arrows-{id}").into()),
                rows,
            ))
            .into_any_element()
    });
    (
        links,
        if count > 0 {
            height + XS
        } else {
            gpui::Pixels::ZERO
        },
    )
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
    let title = super::title(root, id);
    let chosen = super::selected(root) == Some(id.as_str());
    let editing = super::editing(root, id);
    let new_note = chosen
        && matches!(
            root.pages.canvas.mode,
            super::Mode::Editing(super::note::State::New)
        );
    let rect = layout.rect(card);
    let c = colors();
    let resolved = super::resolved(root, id);
    let kind = super::note::card_type(root, id);
    let mut frame = kit::v_flex()
        .id(ElementId::Name(format!("canvas-card-{id}").into()))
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
        .border_color(if chosen { c.accent } else { c.hairline });
    if !super::connect_mode(root) {
        let menu = ElementId::Name(format!("canvas-menu-{:?}-{id}", layout.revision).into());
        let pointer = menu.clone();
        let keys = menu.clone();
        frame = frame
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                    let state = root.pages.canvas.viewport();
                    state.menu_at = event.position
                        - state.scroll.bounds().origin
                        - state.scroll.offset()
                        - rect.origin;
                    kit::menu::open_popup(pointer.clone(), window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(
                cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                    if matches!(card_key(event, cx), Some(CardKey::Menu)) {
                        root.pages.canvas.viewport().menu_at =
                            point(S, Density::Read.control() + XS);
                        kit::menu::open_popup(keys.clone(), window, cx);
                        cx.stop_propagation();
                    }
                }),
            );
        if kit::menu::is_open(&menu, window, cx) {
            let at = root.pages.canvas.viewport().menu_at;
            let layer = super::controls::card_menu(root, menu, id, layout.revision, cx);
            frame = frame.child(layer.at(at));
        }
    }
    if matches!(layout.view, geometry::View::Overview(_)) {
        let to = id.clone();
        let revision = layout.revision;
        let target = ElementId::Name(format!("canvas-overview-{id}").into());
        let focus = kit::focus::own_stop(&target, window, cx);
        let kind = kind.unwrap_or_else(|| {
            if resolved.is_some() {
                crate::world::type_label(&crate::world::WorldType::NONE)
            } else {
                "Check path".into()
            }
        });
        // Resize the card, never its text. Use the last line for the type
        // only when there is already room for three lines of title.
        let title_height = Type::Strong.line_px() * 3. + theme::FOCUS_WIDTH * 2.;
        let roomy = rect.size.height >= title_height + Type::Small.line_px() + XS + S * 2.;
        let ty = if rect.size.height < title_height + XS * 2. {
            Type::Small
        } else {
            Type::Strong
        };
        let mut hint = format!("{title} · {kind} · {}", card.file);
        if let Some(board) = super::board(root) {
            for edge in layout.outgoing(board, id) {
                hint.push_str(&format!(
                    "\n{} → {}",
                    edge.label,
                    super::title(root, &edge.to)
                ));
            }
        }
        let mut jump = frame
            .p(if roomy { S } else { XS })
            .cursor_pointer()
            .hover(|style| style.bg(c.hover))
            .child(kit::text::lines(ty, c.text, title.clone(), 3))
            .with_tooltip(hint.clone())
            .on_click(kit::clicked(cx, move |root| {
                if super::board(root).is_some_and(|b| b.revision() == revision) {
                    super::jump(root, None, &to);
                }
            }));
        if focus.is_focused(window) {
            jump = jump.child(kit::tooltip::focus_tip(
                hint.into(),
                format!("Links from {title}"),
            ));
        }
        if roomy {
            jump = jump.child(kit::secondary_text(kind).truncate());
        }
        if reveal {
            jump = jump.child(kit::reveal::reveal(kit::reveal::Align::Least));
        }
        let jump = kit::named_target(jump, gpui::Role::Button, format!("Show card {title}"));
        return kit::focus::tab_stop(jump, &focus, kit::focus::Ring::Border, window, cx)
            .into_any_element();
    }
    frame = frame
        .px(S)
        .py(XS)
        .child(header(root, card, &title, layout.revision, window, cx));
    let (arrows, arrow_height) = outgoing(root, layout, id, cx);
    if let Some(at) = resolved {
        let (fields, properties) = super::properties::render(root, id, kind, chosen, cx);
        frame = frame.children(fields);
        let width = rect.size.width - (S + theme::FOCUS_WIDTH) * 2.;
        let height = rect.size.height
            - (XS + theme::FOCUS_WIDTH) * 2.
            - Density::Read.control()
            - XS
            - properties
            - arrow_height;
        let mut hits = kit::markdown::CardHits::default();
        let note = super::note::render(root, id, at, (width, height), &mut hits, window, cx);
        let body = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(note);
        if editing {
            frame = frame.child(body);
        } else {
            let edit = id.clone();
            let body = body
                .id(ElementId::Name(format!("canvas-preview-{id}").into()))
                .cursor_text()
                .on_click(cx.listener(move |root, event: &gpui::ClickEvent, _, cx| {
                    super::edit_card(root, &edit, Some(hits.at(event.position())));
                    cx.notify();
                }));
            frame = frame.child(kit::target(body, format!("Edit {title}")));
        }
    } else {
        let missing = id.clone();
        frame = frame.child(
            kit::v_flex()
                .flex_1()
                .min_h_0()
                .gap(XS)
                .child(kit::secondary_text("Check the note path"))
                .child(kit::text::path_line(
                    Type::Small,
                    c.muted,
                    card.file.clone(),
                ))
                .child(
                    kit::Button::secondary(
                        ElementId::Name(format!("canvas-reconnect-{id}").into()),
                        "Reconnect",
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, move |root| {
                        super::reconnect(root, &missing)
                    })),
                ),
        );
    }
    if super::connect_mode(root) {
        let target = id.clone();
        frame = frame.child(
            div()
                .id(ElementId::Name(format!("canvas-target-{id}").into()))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor_pointer()
                .hover(|style| style.border(theme::FOCUS_WIDTH).border_color(c.accent))
                .on_click(cx.listener(move |root, _, window, cx| {
                    if super::selected(root) == Some(&target) {
                        kit::picker::open("canvas-cards", window, cx);
                    } else {
                        super::choose_card(root, &target);
                    }
                    cx.notify();
                })),
        );
    } else {
        frame = frame.children(arrows);
    }
    // The new note and its creation result appear together after indexing.
    // Reveal once when the editor opens in the space left above that result.
    if reveal
        || (new_note
            && matches!(
                root.pages.canvas.mode,
                super::Mode::Editing(super::note::State::Open(_))
            ))
    {
        frame = frame.child(kit::reveal::reveal(kit::reveal::Align::Least));
    }
    #[cfg(test)]
    let frame = kit::target(frame, format!("Canvas card {title}"));
    frame.into_any_element()
}

/// Only the exposed background can start a pan. Follow the pointer across
/// cards and outside the plane until it lifts, including between frames.
fn background(
    scroll: gpui::ScrollHandle,
    hand: Rc<Cell<Option<Point<Pixels>>>>,
    layout: Rc<geometry::Layout>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let start = hand.clone();
    let view = scroll.clone();
    div()
        .id("canvas-background")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, move |event, _, _| {
            start.set(Some(event.position));
        })
        .on_click(
            cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2
                    && matches!(
                        root.pages.canvas.mode,
                        super::Mode::Browse
                            | super::Mode::Editing(_)
                            | super::Mode::Search {
                                placement: super::Placement::Add(_),
                                ..
                            }
                    )
                    && super::board(root).is_some_and(|board| board.revision() == layout.revision)
                {
                    let at = layout
                        .position(window.mouse_position() - view.bounds().origin - view.offset());
                    super::search(root, super::Placement::Add(Some(at)));
                    cx.notify();
                }
            }),
        )
        .child(kit::on_paint(move |_, window, _| {
            let moves = hand.clone();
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
            let up = hand.clone();
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, _| {
                if phase.capture() {
                    up.set(None);
                }
            });
            window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, _| {
                if phase.capture() {
                    hand.set(None);
                }
            });
        }))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let overview = matches!(root.pages.canvas.mode, super::Mode::Overview(_));
    let state = root.pages.canvas.viewport();
    let previous_host = state.host.replace(root.app.page);
    let scroll = state.scroll.clone();
    let gesture = state.gesture.clone();
    let hand = state.hand.clone();
    let mut reveal = state.reveal.take();
    let previous = state.layout.take();
    let moving = match &state.motion {
        Motion::Moving(drag) if cx.has_active_drag() => {
            Some((drag.clone(), state.destination(window)))
        }
        Motion::Nudging {
            drag, title, to, ..
        } if title.is_focused(window) => Some((drag.clone(), *to)),
        Motion::Moving(_) | Motion::Nudging { .. } => {
            state.motion = Motion::Idle;
            None
        }
        _ => None,
    };
    let Some(board) = super::board(root) else {
        return div().into_any_element();
    };
    // World can show cards outside the narrower Session pane. Reveal once when
    // switching pages, so the DM can then pan away from the selected card.
    if previous_host != Some(root.app.page) && reveal.is_none() {
        reveal = super::selected(root).map(str::to_owned);
    }
    if previous.is_none() && reveal.is_none() {
        reveal = board.cards().first().map(|card| card.id.clone());
    }
    // At the smallest window size with Lookup open, keep both the
    // title and its Insert link button in view. File geometry is untouched.
    let room = if scroll.bounds().size.width == Pixels::ZERO {
        root.pages.canvas.active.viewport.scroll.bounds().size
    } else {
        scroll.bounds().size
    };
    let projection = if overview {
        geometry::View::Overview(room)
    } else {
        geometry::View::Reading((room.width - S * 2.).max(px(180.)))
    };
    let previous =
        previous.filter(|layout| layout.revision == board.revision() && layout.view == projection);
    let layout = previous.unwrap_or_else(|| Rc::new(geometry::Layout::new(board, projection)));
    let view = Bounds::new(Point::default() - scroll.offset(), room);
    let front = reveal.as_deref().or_else(|| super::selected(root));
    // Move only the visible projection. Escape or an outside release
    // discards it, and the file keeps its original position until drop.
    let moving = moving.and_then(|(drag, (x, y))| {
        if drag.revision != layout.revision {
            return None;
        }
        let mut card = board.card(&drag.id)?.clone();
        card.x = x;
        card.y = y;
        Some(card)
    });
    let (cards, lines) = layout.visible(board, view, front, moving.as_ref());
    let revision = layout.revision;
    let empty = board.cards().is_empty();
    let state = root.pages.canvas.viewport();
    // A new plane gets its real width during layout. Repeat the reveal on
    // that first measured frame, when a full-width card may need more room.
    if scroll.bounds().size.width == Pixels::ZERO {
        state.reveal = reveal.clone();
    }
    state.layout = Some(layout.clone());
    let mut plane = div()
        .relative()
        .min_w_full()
        .min_h_full()
        .w(layout.extent.width)
        .h(layout.extent.height)
        .child(background(scroll.clone(), hand, layout.clone(), cx))
        .child(kit::on_paint(move |bounds, window, _| {
            if lines.is_empty() {
                return;
            }
            let mut path = gpui::PathBuilder::stroke(theme::FOCUS_WIDTH);
            for (from, to) in lines {
                geometry::arrow(&mut path, from + bounds.origin, to + bounds.origin);
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, colors().accent);
            }
        }));
    if empty && !matches!(root.pages.canvas.mode, super::Mode::Search { .. }) {
        plane = plane.child(
            kit::secondary_text("Double-click here or choose Add note to start.").m(theme::L),
        );
    }
    for card in cards {
        plane = plane.child(render_card(
            root,
            &card,
            &layout,
            reveal.as_ref() == Some(&card.id),
            window,
            cx,
        ));
    }
    let measured = scroll.clone();
    let area = div()
        .id("canvas-area")
        .capture_key_up(cx.listener(key_release))
        .w_full()
        .flex_1()
        .min_h_0()
        .relative()
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().well)
        .bg(colors().well)
        .rounded(theme::RADIUS_CONTROL)
        .child(kit::scroll::plane(
            "canvas-scroll",
            &scroll,
            &gesture,
            true,
            "Alt+wheel pans vertically. Alt+Shift+wheel pans horizontally.",
            S,
            plane,
        ))
        .child(kit::on_paint(move |_, window, _| {
            if view.size != measured.bounds().size
                || view.origin != Point::default() - measured.offset()
            {
                kit::refresh_next_frame(window);
            }
        }));
    // A drop must work over another card, which occludes other cards below
    // it. Keep the drop target above them without intercepting clicks.
    let drop = kit::drag::target(
        div()
            .id("canvas-drop")
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        move |drag: &Drag, _| drag.revision == revision,
        |_| kit::drag::Mark::Into,
        cx.listener(drop_card),
    );
    let mut area = area.child(drop);
    if let super::Mode::Search { placement, .. } = &root.pages.canvas.mode {
        let position = match placement {
            super::Placement::Add(at) => *at,
            super::Placement::Reconnect(_) => None,
        };
        let (rect, at_destination) = layout.picker(view, position);
        let inset = S + theme::HAIRLINE_WIDTH;
        let search = super::actions::render(root, rect.size.width - inset * 2., window, cx);
        let picker = kit::menu::raised()
            .absolute()
            .left(rect.left())
            .top(rect.top())
            .w(rect.size.width)
            .h(rect.size.height)
            .occlude()
            .p(S)
            .child(search);
        let picker = if at_destination {
            kit::target(picker.border_color(colors().accent), "New card position")
        } else {
            picker
        };
        let picker = kit::target(picker, "Canvas note picker");
        area = area.child(kit::surface::raised(picker));
    } else if let Some((form, from, to)) = super::controls::arrow_form(root, cx)
        && let Some(board) = super::board(root)
    {
        let rect = layout.label(view, board, &from, &to);
        let label = kit::menu::raised()
            .absolute()
            .left(rect.left())
            .top(rect.top())
            .w(rect.size.width)
            .max_h(rect.size.height)
            .flex()
            .flex_col()
            .occlude()
            .p(S)
            .child(kit::scroll_column("canvas-arrow-form", form).fit());
        area = area.child(kit::surface::raised(label));
    }
    kit::target(area, "Canvas area").into_any_element()
}
