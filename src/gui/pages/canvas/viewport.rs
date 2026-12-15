//! A board has one two-axis scroll position. Keyboard moves and header
//! drops use the same checked change. Only the selected card comes forward.
mod geometry;

use crate::canvas::Card;
use crate::design::memo::Revision;
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div, point, px,
};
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
}

impl State {
    pub(super) fn return_to(&mut self, id: &str) {
        self.keyboard = Some(id.to_owned());
        self.reveal = self.keyboard.clone();
    }
}

pub(super) fn reveal(root: &mut SplatRoot, id: &str) {
    root.pages.canvas.active.viewport.reveal = Some(id.to_owned());
}

/// The shortest column that fits the current panel. A card the DM has
/// moved across two columns occupies both for the next automatic placement.
pub(super) fn next_position(root: &SplatRoot) -> (i32, i32) {
    let Some(board) = super::board(root) else {
        return (0, 0);
    };
    let room = root.pages.canvas.active.viewport.scroll.bounds().size.width;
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
        let state = &root.pages.canvas.active.viewport;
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
    if super::selected(root) != Some(id) {
        super::choose_card(root, id);
    }
    super::move_card(root, id, x, y);
    reveal(root, id);
}

fn header_key(root: &mut SplatRoot, id: &str, key: &str) -> bool {
    let step = f32::from(theme::L) as i32;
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
    let keyboard = &mut root.pages.canvas.active.viewport.keyboard;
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
            format!("{title} · Drag or use the arrow keys to move. Press Enter to edit.")
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                window.focus(&pressed, cx);
                let state = &mut root.pages.canvas.active.viewport;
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
            if !event.keystroke.modifiers.modified() && header_key(root, &key, &event.keystroke.key)
            {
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
                    kit::text::one_line(Type::Small, colors().muted, words.clone())
                        .id(ElementId::Name(format!("canvas-line-{}", edge.id).into()))
                        .min_w_0()
                        .flex_1()
                        .with_tooltip(words),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("canvas-remove-edge-{}", edge.id).into()),
                        icons::CLOSE,
                        format!("Remove arrow to {target}"),
                    )
                    .on_click(kit::clicked(cx, move |root| {
                        super::remove_edge(root, &remove);
                        root.pages.canvas.active.viewport.return_to(&from);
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
    let rect = layout.rect(card);
    let c = colors();
    let mut frame = kit::v_flex()
        .id(ElementId::Name(format!("canvas-card-{id}").into()))
        .absolute()
        .left(rect.left())
        .top(rect.top())
        .w(rect.size.width)
        .h(rect.size.height)
        .overflow_hidden()
        .occlude()
        .px(S)
        .py(XS)
        .gap(XS)
        .bg(c.raised)
        .rounded(theme::RADIUS_LAYER)
        .border(theme::FOCUS_WIDTH)
        .border_color(if chosen { c.accent } else { c.rule })
        .child(header(root, card, &title, layout.revision, window, cx))
        .child(kit::rule());
    if let Some(at) = super::resolved(root, id) {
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
    if reveal {
        frame = frame.child(kit::reveal::reveal(kit::reveal::Align::Least));
    }
    frame.into_any_element()
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &mut root.pages.canvas.active.viewport;
    let previous_host = state.host.replace(root.app.page);
    let scroll = state.scroll.clone();
    let gesture = state.gesture.clone();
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
    let limit = (scroll.bounds().size.width - S * 2.).max(px(180.));
    let layout = previous
        .filter(|layout| layout.revision == board.revision() && layout.limit == limit)
        .unwrap_or_else(|| Rc::new(geometry::Layout::new(board, limit)));
    let view = Bounds::new(Point::default() - scroll.offset(), scroll.bounds().size);
    let front = reveal.as_deref().or_else(|| super::selected(root));
    let (cards, lines) = layout.visible(board, view, front);
    let revision = layout.revision;
    root.pages.canvas.active.viewport.layout = Some(layout.clone());
    let mut plane = div()
        .relative()
        .min_w_full()
        .min_h_full()
        .w(layout.extent.width)
        .h(layout.extent.height)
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
    kit::target(area.child(drop), "Canvas area").into_any_element()
}
