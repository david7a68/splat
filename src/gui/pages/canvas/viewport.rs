//! A board has one two-axis scroll position. Keyboard moves and header
//! drops use the same checked change. Only the selected card comes forward.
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
    scroll: gpui::ScrollHandle,
    gesture: kit::scroll::Gesture,
    layout: Option<Rc<geometry::Layout>>,
    reveal: Option<String>,
    keyboard: Option<String>,
    grab: Point<Pixels>,
    hand: Rc<Cell<Option<Point<Pixels>>>>,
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
        self.keyboard = Some(id.to_owned());
    }

    pub(super) fn return_to(&mut self, id: &str) {
        self.resume(id);
        self.reveal = self.keyboard.clone();
    }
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

struct Drag {
    revision: Revision,
    id: String,
}

fn drop_card(root: &mut SplatRoot, drag: &Drag, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if super::board(root).is_some_and(|board| board.revision() == drag.revision) {
        let state = root.pages.canvas.viewport();
        let to = window.mouse_position()
            - state.scroll.bounds().origin
            - state.scroll.offset()
            - state.grab;
        place(
            root,
            &drag.id,
            f32::from(to.x).round() as i32,
            f32::from(to.y).round() as i32,
        );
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
        Move [Chord::Arrows] => "Move the card",
        Far [Chord::ShiftArrows] => "Move the card five steps",
    }
}

pub(crate) fn key_section() -> key_table::Section {
    key_table::Section::in_mode(
        "On a canvas card",
        "the card title has the keyboard",
        CARD_KEYS,
    )
    .note("Press Enter to edit the note. Escape returns to its title. Drag empty space to pan.")
}

fn header_key(root: &mut SplatRoot, id: &str, event: &gpui::KeyDownEvent, cx: &gpui::App) -> bool {
    let key = event.keystroke.key.as_str();
    let modifiers = event.keystroke.modifiers;
    let Some(action) = key_table::find(CARD_KEYS, key, modifiers, modifiers.secondary(cx)) else {
        return false;
    };
    let step = (f32::from(theme::L) as i32)
        * match action {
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
        && let Some(card) = super::board(root).and_then(|board| board.card(id))
    {
        place(
            root,
            id,
            card.x.saturating_add(dx),
            card.y.saturating_add(dy),
        );
    }
    true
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
    if keyboard.as_ref() == Some(id) {
        *keyboard = None;
        window.focus(&focus, cx);
    }
    let pressed = focus.clone();
    let at = point(px(card.x as f32), px(card.y as f32));
    let click = id.clone();
    let key = id.clone();
    let connecting = super::connect_mode(root);
    let drag = (!connecting).then(|| {
        (
            Drag {
                revision,
                id: id.clone(),
            },
            kit::drag::Ghost::new(icons::DOCUMENT, title.to_owned()),
        )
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
        .child(kit::icon(
            if connecting { icons::NEXT } else { icons::DRAG },
            Type::Body,
            c.muted,
        ))
        .child(kit::text::one_line(Type::Strong, c.text, title.to_owned()).min_w_0())
        .with_tooltip(if connecting {
            format!("Draw arrow to {title}")
        } else {
            format!(
                "{title} · Drag or use arrows to move. Hold Shift for larger steps. Enter edits."
            )
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                window.focus(&pressed, cx);
                let state = root.pages.canvas.viewport();
                state.grab =
                    event.position - state.scroll.bounds().origin - state.scroll.offset() - at;
            }),
        )
        .on_click(kit::on_edit(cx, move |root, event: &gpui::ClickEvent| {
            if let gpui::ClickEvent::Keyboard(key) = event
                && matches!(key.button, gpui::KeyboardButton::Enter)
            {
                if super::resolved(root, &click).is_some() {
                    super::edit_card(root, &click);
                } else {
                    super::reconnect(root, &click);
                }
            } else {
                super::choose_card(root, &click);
            }
        }))
        .on_key_down(cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
            if header_key(root, &key, event, cx) {
                cx.stop_propagation();
                cx.notify();
            }
        }));
    let handle = kit::named_target(handle, gpui::Role::Button, format!("Card {title}"));
    let handle = kit::focus::tab_stop(handle, &focus, kit::focus::Ring::Border, window, cx);
    let mut bar = kit::h_flex()
        .w_full()
        .flex_none()
        .gap(XS)
        .child(kit::drag::source(handle, drag));
    if super::editing(root, id) {
        bar = bar.child(
            kit::Button::quiet(ElementId::Name(format!("canvas-done-{id}").into()), "Done")
                .density(Density::Read)
                .on_click(kit::clicked(cx, super::finish_editing)),
        );
    }
    if !connecting && let Some(owner) = super::Subject::current(root, id) {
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
) -> Option<AnyElement> {
    let board = super::board(root)?;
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
        let remove = edge.id.clone();
        let to = edge.to.clone();
        let revision = layout.revision;
        let from = id.to_owned();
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
                                super::go_to(root, &to);
                            }
                        })),
                    ),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("canvas-remove-edge-{}", edge.id).into()),
                        icons::CLOSE,
                        format!("Remove arrow to {target}"),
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
    (count > 0).then(|| {
        div()
            .w_full()
            .flex_none()
            .h(kit::IconButton::SIZE * count.min(2) as f32)
            .child(kit::scroll_column(
                ElementId::Name(format!("canvas-arrows-{id}").into()),
                rows,
            ))
            .into_any_element()
    })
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
        let mut jump = frame
            .p(if roomy { S } else { XS })
            .cursor_pointer()
            .hover(|style| style.bg(c.hover))
            .child(kit::text::lines(ty, c.text, title.clone(), 3))
            .with_tooltip(format!("{title} · {kind} · {}", card.file))
            .on_click(kit::clicked(cx, move |root| {
                if super::board(root).is_some_and(|b| b.revision() == revision) {
                    super::go_to(root, &to);
                }
            }));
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
    if let Some(at) = resolved {
        if let Some(kind) = kind {
            frame = frame.child(kit::secondary_text(kind).truncate().flex_none());
        }
        frame = frame.child(super::properties::render(
            root,
            id,
            chosen && !super::connect_mode(root),
            cx,
        ));
        let width = rect.size.width - (S + theme::FOCUS_WIDTH) * 2.;
        let height = rect.size.height - Density::Read.control() - S * 2.;
        let note = super::note::render(root, id, at, (width, height), window, cx);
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
                .on_click(kit::clicked(cx, move |root| super::edit_card(root, &edit)));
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
                .on_click(kit::clicked(cx, move |root| {
                    super::choose_card(root, &target)
                })),
        );
    } else {
        frame = frame.children(outgoing(root, layout, id, cx));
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
                        super::Mode::Browse | super::Mode::Editing(_)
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
    let (cards, lines) = layout.visible(board, view, front);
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
    }
    kit::target(area, "Canvas area").into_any_element()
}
