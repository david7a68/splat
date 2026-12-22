//! The session list (`Sessions::list_pane`): a search over the notes, then one row per shown
//! note, its title above its date and recording state. Mark the event destination and active play separately.
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled, div,
    prelude::*,
};
use theme::{Density, M, S, Type, XS, colors};

fn row_height() -> Pixels {
    Density::Glance.control() + S
}

fn keys(
    root: &mut SplatRoot,
    model: &std::rc::Rc<crate::sessions::page::gpui_facade::ListModel>,
    temporary: bool,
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
                root.app.sessions.gv_show_list_match(id);
                if temporary && root.app.sessions.gv_selected() == Some(id) {
                    root.app.sessions.gv_hide_panel();
                }
            }
            cx.notify();
        },
    )
    .start_at(open)
    .row_menus(
        move |_| std::rc::Rc::clone(&index),
        |id| id.parse::<uuid::Uuid>().ok(),
        |root, id| {
            let delete = root.app.sessions.delete_label(id);
            let sessions = &root.app.sessions;
            let revision = sessions.gv_notes_revision();
            let blocked = sessions
                .gv_locked()
                .then_some(super::SWITCH_BLOCKED)
                .or_else(|| {
                    sessions
                        .gv_form_open()
                        .then_some("Finish editing the session details first.")
                });
            vec![
                kit::RowCommand::keyed(
                    kit::RowAction::Rename,
                    "Rename…",
                    move |root: &mut SplatRoot, _, cx| {
                        if root.app.sessions.gv_notes_revision() == revision
                            && !root.app.sessions.gv_locked()
                            && !root.app.sessions.gv_form_open()
                        {
                            super::choose_draft(root, id);
                            if root.app.sessions.gv_selected() == Some(id) {
                                root.app.sessions.gv_edit_details();
                            }
                            cx.notify();
                        }
                    },
                )
                .blocked(blocked),
                kit::RowCommand::keyed(
                    kit::RowAction::Delete,
                    delete,
                    move |root: &mut SplatRoot, _, cx| {
                        root.app
                            .sessions
                            .delete_row(&root.app.timeline, id, revision);
                        cx.notify();
                    },
                )
                .blocked(blocked.or_else(|| sessions.delete_blocked(&root.app.timeline, id))),
            ]
        },
    )
}

fn search(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = root.app.sessions.gv_list_search().to_owned();
    let field = kit::TextField::search_for(
        "session-search",
        words,
        "Search the sessions",
        "Find a session…",
        cx,
        |root, words| {
            root.app.sessions.gv_set_list_search(words);
            root.pages.sessions.list_keys.reset();
        },
    )
    .clearable("session-search-clear", "Clear session search");
    div().pb(XS).child(keys.field(field, cx)).into_any_element()
}

fn row(
    row: crate::sessions::page::gpui_facade::ListRow,
    title: String,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    locked: bool,
    playing: bool,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut spoken = row.detail.clone();
    if let Some(file) = &row.file {
        spoken = format!("{spoken} · {file}");
    }
    let cue_only = compact
        && row.current
        && row.excerpt.is_none()
        && row.file.is_none()
        && row.state.is_none();
    let second = row.excerpt.as_ref().unwrap_or(&spoken).clone();
    if let Some(excerpt) = row.excerpt {
        spoken = format!("{spoken} · {excerpt}");
    }
    let mut detail = kit::flex_row()
        .items_baseline()
        .gap_x(XS)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .when(!cue_only, |line| {
            line.child(kit::text::one_line(Type::Small, c.muted, second).min_w_0())
        });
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
        let state = if playing {
            "Playing"
        } else {
            "Takes new events"
        };
        let label = if playing {
            format!("{} {state}", icons::RUN)
        } else {
            state.to_owned()
        };
        detail = detail
            .when(!cue_only, |line| {
                line.child(kit::text(Type::Small, c.muted, "·").flex_none())
            })
            .child(kit::text::one_line(Type::Small, c.muted, label).min_w_0());
        spoken.push_str(" · ");
        spoken.push_str(state);
    }
    let mut name = format!("{} · {spoken}", row.title);
    if locked {
        name.push_str(" · ");
        name.push_str(super::SWITCH_BLOCKED);
    }
    let id = row.id;
    let content =
        kit::list::two_lines(kit::list::title(title, row.selected, &[]), detail).py(M / 2.0);
    let item = kit::Row::new(
        ElementId::Name(SharedString::from(format!("session-row-{id}"))),
        name.clone(),
    )
    .height(row_height())
    .selected(row.selected)
    .unsaved(row.unsaved)
    .child(content);
    let item = if locked {
        item.listed(keys.listed())
    } else {
        item.bind(keys, at, cx.weak_entity())
    };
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
    width: Pixels,
    temporary: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let locked = root.app.sessions.gv_locked();
    let model = root.app.sessions.gv_list();
    let count = model.len();
    let keys = keys(root, &model, temporary);
    let search = search(root, &keys, cx);
    let body = if model.nothing_found {
        kit::text(Type::Body, c.muted, crate::design::no_matches("sessions"))
            .py(XS)
            .into_any_element()
    } else {
        let current = root.app.sessions.gv_list_playing();
        let playing = root.app.sessions.gv_played().is_some();
        let compact = width < theme::PANEL_MIN_WIDTH * 0.75;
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
                            Some(row(
                                shown,
                                title,
                                (&row_keys, at),
                                locked,
                                playing,
                                compact,
                                cx,
                            ))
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
