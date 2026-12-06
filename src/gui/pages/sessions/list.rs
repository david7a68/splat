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
    // A move from the search (Down, Up, Page Down, Page Up) starts at the open session's row
    // when no row has the keyboard.
    if from_field
        && state.list_keys.active(count).is_none()
        && matches!(
            keystroke.key.as_str(),
            "down" | "up" | "pagedown" | "pageup"
        )
        && !keystroke.modifiers.modified()
        && let Some(open) = root.app.sessions.gv_list_selected(&model)
    {
        let state = &mut root.pages.sessions;
        state.list_keys.select(open);
        let focus = state.list_keys.focus_handle(cx, true);
        window.focus(&focus, cx);
        cx.notify();
        return true;
    }
    let state = &mut root.pages.sessions;
    let page = state.list_keys.page(row_height(), 10);
    match state.list_keys.key(keystroke, count, page, from_field) {
        None => false,
        Some(kit::ListEffect::Select(_)) => {
            if from_field {
                let focus = state.list_keys.focus_handle(cx, true);
                window.focus(&focus, cx);
            }
            cx.notify();
            true
        }
        Some(kit::ListEffect::Open(row)) => {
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
    // The second line: the date with a twin's file name, the recording state and `Playing`,
    // each after a dot. The date and file, and `Playing`, end in an ellipsis when the row is
    // narrow (the state's word stays whole), and the row's name and hover hold it whole.
    let mut spoken = row.detail.clone();
    if let Some(file) = &row.file {
        spoken = format!("{spoken} · {file}");
    }
    let mut detail = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap_x(XS)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(kit::text::one_line(Type::Small, c.muted, spoken.clone()).min_w_0());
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
            .child(
                kit::text::one_line(Type::Small, c.muted, format!("{} Playing", icons::RUN))
                    .min_w_0(),
            );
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
    .unsaved(row.unsaved)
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

pub(super) fn render(
    root: &mut SplatRoot,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let locked = root.app.sessions.gv_locked();
    let model = root.app.sessions.gv_list();
    let count = model.len();
    // The active row is a place in this list: a new list (a search, a note that came or went)
    // starts with none, so the keyboard never lands on another session.
    let state = &mut root.pages.sessions;
    if state.list_seen != Some(model.made) {
        state.list_keys.reset();
        state.list_seen = Some(model.made);
    }
    let search = search(root, cx);
    let body = if model.nothing_found {
        kit::text(Type::Body, c.muted, "No session holds these words.")
            .py(XS)
            .into_any_element()
    } else {
        let playing = root.app.sessions.gv_list_playing();
        // The list's place in the window, for its search and by the session at its top: a
        // note that comes or goes keeps it. Asked for one or two rows on a quiet frame.
        let handle = root.pages.sessions.list_keys.scroll().clone();
        let place = kit::PlaceKey::new("session-list", root.app.campaigns.active_id())
            .view(&root.app.sessions.gv_list_search().trim().to_lowercase());
        let sessions = &root.app.sessions;
        root.pages.lists.keep(&place, &handle, count, |at| {
            sessions
                .gv_list_id(&model, at)
                .map(|id| kit::RowKey::of(&id))
        });
        let keys = &mut root.pages.sessions.list_keys;
        // The list's keyboard place is the kit's (`KeyList::fill`); made here once.
        let _ = keys.focus_handle(cx, true);
        let active = keys.active(count);
        let rows_model = std::rc::Rc::clone(&model);
        let list = keys.fill(
            "session-list",
            "Sessions",
            count,
            cx.processor(
                move |root: &mut SplatRoot, range: std::ops::Range<usize>, window, cx| {
                    let keyboard = root.pages.sessions.list_keys.is_focused(window);
                    range
                        .filter_map(|at| {
                            let shown = root.app.sessions.gv_list_row(&rows_model, at, playing)?;
                            Some(row(shown, active == Some(at), keyboard, locked, cx))
                        })
                        .collect::<Vec<_>>()
                },
            ),
            cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
                if key(root, &event.keystroke, false, window, cx) {
                    cx.stop_propagation();
                }
            }),
        );
        kit::target(div().flex_1().min_h_0().child(list), "id:session-list-keys").into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(search)
        .child(body)
        .into_any_element()
}
