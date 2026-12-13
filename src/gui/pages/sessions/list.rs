//! The session list (`Sessions::list_pane`): a search over the notes, then one row per shown
//! note, its title above its date and recording state. The event destination says Current or Playing.
//! It waits while the open note's unsaved words need a choice.
//!
//! The list is a key list (`kit::Keys`): a frame makes only the rows in view, from the list's
//! model (`Sessions::gv_list`, made once per change). Down, Up, Page Down and Page Up in the
//! search move the list's active row, starting at the open session's; Enter opens it, and in the
//! list Space does too. Escape in the search clears its words.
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

/// The list's keys (`kit::Keys`): a row opens its session as a press does, except while the
/// open note's unsaved words wait for a choice. A session has no row command (Delete is in
/// the header menu), so a row opens no menu.
fn keys(
    root: &mut SplatRoot,
    model: &std::rc::Rc<crate::sessions::page::gpui_facade::ListModel>,
) -> kit::Keys<SplatRoot> {
    let sessions = &mut root.app.sessions;
    let open = sessions
        .gv_list_selected(model)
        .and_then(|row| sessions.gv_list_id(model, row))
        .map(|id| id.to_string());
    let sessions = &root.app.sessions;
    let (index, _) = root.pages.sessions.list_index.made(model.made, || {
        (0..model.len())
            .map(|row| {
                sessions
                    .gv_list_id(model, row)
                    .map(|id| id.to_string().into())
            })
            .collect()
    });
    let acted = std::rc::Rc::clone(model);
    kit::Keys::new(
        model.len(),
        10,
        |root: &mut SplatRoot| &mut root.pages.sessions.list_keys,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = root.app.sessions.gv_list_id(&acted, row) {
                super::choose_draft(root, id);
            }
            cx.notify();
        },
    )
    .start_at(open)
    .rows(move |_| std::rc::Rc::clone(&index), |_, _| Vec::new())
}

/// The search over the list, with `Clear` beside it while it holds words.
fn search(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = root.app.sessions.gv_list_search().to_owned();
    kit::h_flex()
        .gap(S)
        .pb(XS)
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Escape clears the words first; with none, it goes on to the page.
                .capture_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
                    let escape = event.keystroke.key == "escape"
                        && !event.keystroke.modifiers.modified()
                        && !root.app.sessions.gv_list_search().is_empty();
                    if escape {
                        root.app.sessions.gv_set_list_search("");
                        root.pages.sessions.list_keys.reset();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(
                    keys.field(
                        kit::TextField::new("session-search", words.clone())
                            .search()
                            .placeholder("Find a session")
                            .name("Search the sessions")
                            .on_change(cx.listener(|root, words: &str, _, cx| {
                                root.app.sessions.gv_set_list_search(words);
                                root.pages.sessions.list_keys.reset();
                                cx.notify();
                            })),
                        cx,
                    ),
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
    title: String,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    locked: bool,
    playing: bool,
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
    let mut detail = kit::flex_row()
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
    if row.current {
        let state = if playing { "Playing" } else { "Current" };
        let label = if playing {
            format!("{} {state}", icons::RUN)
        } else {
            state.to_owned()
        };
        detail = detail
            .child(kit::text(Type::Small, c.muted, "·").flex_none())
            .child(kit::text::one_line(Type::Small, c.muted, label).min_w_0());
        spoken.push_str(" · ");
        spoken.push_str(state);
    }
    let name = format!("{} · {spoken}", row.title);
    let id = row.id;
    let content = kit::v_flex()
        .flex_1()
        .min_w_0()
        .py(M / 2.0)
        .child(kit::text::one_line(title_ty, c.text, title))
        .child(detail);
    let mut item = kit::Row::new(
        ElementId::Name(SharedString::from(format!("session-row-{id}"))),
        name.clone(),
    )
    .listed(keys.listed())
    .height(row_height())
    .selected(row.selected)
    .unsaved(row.unsaved)
    .child(content);
    if !locked {
        let press = keys.clone();
        item = item.on_click(cx.listener(move |root, _, window, cx| {
            press.act(root, at, window, cx);
        }));
    }
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "session-cell-{id}"
        ))))
        .w_full()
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
    // The active row is its session's (`keys`, by the session's id): when the list is made
    // again (a note came or went), it follows its session, or goes when the session went.
    let keys = keys(root, &model);
    let search = search(root, &keys, cx);
    let body = if model.nothing_found {
        kit::text(Type::Body, c.muted, "No session holds these words.")
            .py(XS)
            .into_any_element()
    } else {
        let current = root.app.sessions.gv_list_playing();
        let playing = root.app.sessions.gv_played().is_some();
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
        let rows_model = std::rc::Rc::clone(&model);
        let row_keys = keys.clone();
        // GPUI measures the first row twice, then may draw it. Resolve its
        // title and recording state just once for this frame.
        let first = sessions.gv_list_row(&model, 0, current);
        let list = keys.fill(
            "session-list",
            "Sessions",
            root,
            cx.processor(
                move |root: &mut SplatRoot, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|at| {
                            let shown = if at == 0 {
                                first.clone()
                            } else {
                                root.app.sessions.gv_list_row(&rows_model, at, current)
                            }?;
                            let title =
                                super::header::label(root.app.sessions.gv_note_of(shown.id)?);
                            Some(row(shown, title, (&row_keys, at), locked, playing, cx))
                        })
                        .collect::<Vec<_>>()
                },
            ),
            cx,
        );
        kit::target(div().flex_1().min_h_0().child(list), "id:session-list-keys").into_any_element()
    };
    kit::v_flex()
        .size_full()
        .child(search)
        .child(body)
        .into_any_element()
}
