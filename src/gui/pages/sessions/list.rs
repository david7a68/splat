//! The session list (`Sessions::list_pane`): a search over the notes, then one row per shown
//! note, its title over its date and recording state, `Playing` on the current session's row.
//! It waits while the open note's unsaved words need a choice.
//!
//! The list is a key list (`kit::KeyList`): a frame makes only the rows in view, from the list's
//! model (`Sessions::gv_list`, made once per change). Down, Up, Page Down and Page Up in the
//! search move the keyboard into the list; Enter or Space opens the active row's session.
//! Escape in the search clears its words.
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*,
};
use theme::{Density, M, S, Type, XS, colors};

/// A row's height: its title and its second line.
fn row_height() -> Pixels {
    Density::Glance.control() + S
}

/// What the list's keys do. Whether the list took the key.
fn key(
    root: &mut SplatRoot,
    keystroke: &gpui::Keystroke,
    from_field: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.app.sessions.gv_locked() {
        return false;
    }
    let model = root.app.sessions.gv_list();
    let count = model.len();
    let state = &mut root.pages.sessions;
    // A move from the search starts at the open session's row when no row has the keyboard.
    if from_field
        && state.list_keys.active(count).is_none()
        && matches!(keystroke.key.as_str(), "down" | "up")
        && !keystroke.modifiers.modified()
        && let Some(open) = root.app.sessions.gv_list_selected(&model)
    {
        let state = &mut root.pages.sessions;
        state.list_keys.select(open);
        let focus = state.list_keys.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        return true;
    }
    let state = &mut root.pages.sessions;
    let page = state.list_keys.page(row_height(), 10);
    match state.list_keys.key(keystroke, count, page, from_field) {
        None => false,
        Some(kit::ListKey::Moved) => {
            if from_field {
                let focus = state.list_keys.focus_handle(cx);
                window.focus(&focus, cx);
            }
            cx.notify();
            true
        }
        Some(kit::ListKey::Act(row)) => {
            if let Some(id) = root.app.sessions.gv_list_id(&model, row) {
                root.app.sessions.gv_choose(id);
            }
            cx.notify();
            true
        }
    }
}

/// The search over the list, with `Clear` beside it while it holds words.
fn search(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let words = root.app.sessions.gv_list_search().to_owned();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .pb(XS)
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Escape clears the words first; with none, it goes on to the page.
                .capture_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
                    let escape = event.keystroke.key == "escape"
                        && !event.keystroke.modifiers.modified()
                        && !root.app.sessions.gv_list_search().is_empty();
                    if escape {
                        root.app.sessions.gv_set_list_search("");
                        root.pages.sessions.list_keys.reset();
                        cx.stop_propagation();
                        cx.notify();
                    } else if matches!(
                        event.keystroke.key.as_str(),
                        "down" | "up" | "pagedown" | "pageup" | "enter"
                    ) && key(root, &event.keystroke, true, window, cx)
                    {
                        cx.stop_propagation();
                    }
                }))
                .child(
                    kit::TextField::new("session-search", words.clone())
                        .search()
                        .placeholder("Find a session")
                        .name("Search the sessions")
                        .on_change(cx.listener(|root, words: &str, _, cx| {
                            root.app.sessions.gv_set_list_search(words);
                            root.pages.sessions.list_keys.reset();
                            cx.notify();
                        })),
                ),
        )
        .when(!words.is_empty(), |line| {
            line.child(
                kit::Button::quiet("session-search-clear", "Clear").on_click(cx.listener(
                    |root, _, _, cx| {
                        root.app.sessions.gv_set_list_search("");
                        root.pages.sessions.list_keys.reset();
                        cx.notify();
                    },
                )),
            )
        })
        .into_any_element()
}

/// One row of the list.
fn row(
    row: crate::sessions::page::gpui_facade::ListRow,
    active: bool,
    keyboard: bool,
    locked: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let title_ty = if row.selected {
        Type::Strong
    } else {
        Type::Body
    };
    // The second line: the date, a twin's file name, the recording state and `Playing`, each
    // after a dot; it ends in an ellipsis when the row is narrow, and the row's name and hover
    // hold it whole.
    let mut detail = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap_x(XS)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(kit::text(Type::Small, c.muted, row.detail.clone()).flex_none());
    let mut spoken = row.detail.clone();
    if let Some(file) = &row.file {
        detail = detail
            .child(kit::text(Type::Small, c.muted, "·").flex_none())
            .child(kit::text::one_line(Type::Small, c.muted, file.clone()).min_w_0());
        spoken = format!("{spoken} · {file}");
    }
    if let Some(state) = row.state {
        let look = kit::Status::new(state.icon, state.word, theme::color(state.word_color()))
            .icon_color(theme::color(state.icon_color()));
        detail = detail
            .child(kit::text(Type::Small, c.muted, "·").flex_none())
            .child(div().flex_none().child(kit::status(&look)));
        spoken = format!(
            "{spoken} · {}",
            row.spoken.clone().unwrap_or_else(|| state.word.to_owned())
        );
    }
    if row.playing {
        detail = detail
            .child(kit::text(Type::Small, c.muted, "·").flex_none())
            .child(kit::text(Type::Small, c.muted, format!("{} Playing", icons::RUN)).flex_none());
        spoken.push_str(" · Playing");
    }
    let name = format!("{} · {spoken}", row.title);
    let id = row.id;
    let content = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .py(M / 2.0)
        .child(kit::text::one_line(title_ty, c.text, row.title.clone()))
        .child(detail);
    let mut item = kit::Row::new(
        ElementId::Name(SharedString::from(format!("session-row-{id}"))),
        name.clone(),
    )
    .listed()
    .height(row_height())
    .selected(row.selected)
    .child(content);
    if !locked {
        item = item.on_click(cx.listener(move |root, _, _, cx| {
            root.pages.sessions.list_keys.reset();
            root.app.sessions.gv_choose(id);
            cx.notify();
        }));
    }
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "session-cell-{id}"
        ))))
        .w_full()
        .rounded(theme::RADIUS_CONTROL)
        .border(theme::FOCUS_WIDTH)
        .border_color(if active && keyboard {
            c.focus
        } else {
            gpui::transparent_black()
        })
        .with_tooltip(name)
        .child(item)
        .when(locked, |row| row.opacity(0.5))
        .into_any_element()
}

pub(super) fn render(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let locked = root.app.sessions.gv_locked();
    let model = root.app.sessions.gv_list();
    let count = model.len();
    let search = search(root, cx);
    let body = if model.nothing_found {
        kit::text(Type::Body, c.muted, "No session holds these words.")
            .py(XS)
            .into_any_element()
    } else {
        let playing = root.app.sessions.gv_list_playing();
        let keys = &mut root.pages.sessions.list_keys;
        let focus = keys.focus_handle(cx);
        let active = keys.active(count);
        let rows_model = std::rc::Rc::clone(&model);
        let list_focus = focus.clone();
        let rows = kit::uniform_column(
            "session-list",
            keys.scroll(),
            count,
            cx.processor(
                move |root: &mut SplatRoot, range: std::ops::Range<usize>, window, cx| {
                    let keyboard = list_focus.is_focused(window);
                    range
                        .filter_map(|at| {
                            let shown = root.app.sessions.gv_list_row(&rows_model, at, playing)?;
                            Some(row(shown, active == Some(at), keyboard, locked, cx))
                        })
                        .collect::<Vec<_>>()
                },
            ),
        );
        let list = div()
            .id("session-list-keys")
            .flex_1()
            .min_h_0()
            .track_focus(&focus)
            .rounded(theme::RADIUS_CONTROL)
            .border(theme::FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            // The active row draws the ring once a key chose one; until then the list does.
            .when(active.is_none(), |list| {
                list.focus_visible(|style| style.border_color(c.focus))
            })
            .role(gpui::Role::ListBox)
            .aria_label("Sessions")
            .capture_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
                if key(root, &event.keystroke, false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(rows);
        kit::target(list, "id:session-list-keys").into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(search)
        .child(body)
        .into_any_element()
}
