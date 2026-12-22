//! The list of sessions: a search, then one row per note with its date, its recording state and
//! a mark for the session that takes new events.
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::ListModel;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, div, prelude::*};
use std::ops::Range;
use theme::{Density, M, S, Type, XS, colors};

fn row_height() -> Pixels {
    Density::Glance.control() + S
}

fn keys(
    root: &mut SplatRoot,
    model: &std::rc::Rc<ListModel>,
    temporary: bool,
) -> kit::Keys<SplatRoot> {
    let sessions = &mut root.app.sessions;
    let open = sessions
        .gv_list_selected(model)
        .and_then(|row| sessions.gv_list_id(model, row))
        .map(|id| id.to_string());
    let sessions = &root.app.sessions;
    let index = root.pages.sessions.list_index.of(model, |model| {
        let ids = (0..model.rows.len()).map(|row| sessions.gv_list_id(model, row));
        ids.map(|id| Some(id?.to_string().into())).collect()
    });
    let acted = std::rc::Rc::clone(model);
    kit::Keys::new(
        model.rows.len(),
        10,
        |root: &mut SplatRoot| &mut root.pages.sessions.list_keys,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = root.app.sessions.gv_list_id(&acted, row) {
                super::choose_draft(root, id);
                let words = root.app.sessions.list_search.clone();
                root.app.sessions.gv_show_match(id, &words);
                if temporary && root.app.sessions.gv_selected() == Some(id) {
                    root.app.sessions.gv_hide_panel();
                }
            }
            cx.notify();
        },
    )
    .start_at(open)
    .rows(
        move |_| std::rc::Rc::clone(&index),
        |root, id| {
            let Ok(id) = id.parse::<uuid::Uuid>() else {
                return Vec::new();
            };
            let delete = root.app.sessions.delete_label(id);
            let seen = root.app.sessions.session_files(id);
            let blocked = super::busy(root);
            let sessions = &root.app.sessions;
            vec![
                kit::RowCommand::keyed(
                    kit::RowAction::Rename,
                    "Rename…",
                    move |root: &mut SplatRoot, _, cx| {
                        super::choose_draft(root, id);
                        if root.app.sessions.gv_selected() == Some(id) {
                            root.app.sessions.gv_edit_details();
                        }
                        cx.notify();
                    },
                )
                .blocked(blocked),
                kit::RowCommand::keyed(
                    kit::RowAction::Delete,
                    delete,
                    move |root: &mut SplatRoot, _, cx| {
                        let app = &mut root.app;
                        app.sessions.ask_to_delete(&app.timeline, id, &seen);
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
    let words = root.app.sessions.list_search.clone();
    let field = kit::TextField::search_for(
        "session-search",
        words,
        "Search the sessions",
        "Find a session…",
        cx,
        |root, words| {
            words.clone_into(&mut root.app.sessions.list_search);
            root.pages.sessions.list_keys.reset();
        },
    )
    .clearable("session-search-clear", "Clear session search");
    div().pb(XS).child(keys.field(field, cx)).into_any_element()
}

fn row(
    root: &SplatRoot,
    model: &ListModel,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    playing: Option<(uuid::Uuid, bool)>,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let sessions = &root.app.sessions;
    let locked = super::locked(root);
    let note = &sessions.gv_notes()[model.rows[at]];
    let id = note.id;
    let playing = playing.filter(|(current, _)| *current == id);
    let selected = sessions.gv_selected() == Some(id);
    let (file, excerpt) = sessions.list_facts(model, at);
    let status = sessions.list_status(id);
    let small = |words| kit::text::one_line(Type::Small, c.muted, words).min_w_0();
    let cue_only =
        compact && playing.is_some() && excerpt.is_none() && file.is_none() && status.is_none();
    let mut spoken = note.date.clone();
    if let Some(file) = &file {
        spoken.push_str(&format!(" · {file}"));
    }
    let mut detail = kit::flex_row()
        .items_baseline()
        .gap_x(XS)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .when(!cue_only, |line| {
            line.child(small(excerpt.clone().unwrap_or_else(|| spoken.clone())))
        });
    let dot = || kit::text(Type::Small, c.muted, "·").flex_none();
    if let Some(excerpt) = excerpt {
        spoken.push_str(&format!(" · {excerpt}"));
    }
    if let Some(clip) = status {
        let look = super::clip_status(clip);
        detail = detail
            .child(dot())
            .child(div().flex_none().child(kit::status(&look)));
        spoken.push_str(&format!(" · {}", clip.status().word));
    }
    if let Some((_, played)) = playing {
        let (label, state) = match played {
            true => (format!("{} Playing", icons::RUN), "Playing"),
            false => ("Takes new events".to_owned(), "Takes new events"),
        };
        detail = detail
            .when(!cue_only, |line| line.child(dot()))
            .child(small(label));
        spoken.push_str(&format!(" · {state}"));
    }
    let mut name = format!("{} · {spoken}", note.label());
    if let Some(why) = locked {
        name.push_str(&format!(" · {why}"));
    }
    let title = kit::list::title(note.label(), selected, &[]);
    let unsaved = sessions.unsaved_note();
    let item = kit::Row::new(super::id(format!("session-row-{id}")), name.clone())
        .height(row_height())
        .selected(selected)
        .unsaved(unsaved.is_some_and(|draft| draft.path == note.path))
        .child(kit::list::two_lines(title, detail).py(M / 2.0));
    let item = match locked {
        Some(_) => item.listed(keys.listed()),
        None => item.bind(keys, at, cx.weak_entity()),
    };
    div()
        .id(super::id(format!("session-cell-{id}")))
        .w_full()
        .with_tooltip(name)
        .child(item)
        .when(locked.is_some(), |row| row.opacity(0.5))
        .into_any_element()
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    temporary: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let model = root.app.sessions.gv_list();
    let keys = keys(root, &model, temporary);
    let search = search(root, &keys, cx);
    let body = if model.rows.is_empty() {
        kit::text(Type::Body, c.muted, crate::design::no_matches("sessions"))
            .py(XS)
            .into_any_element()
    } else {
        let compact = width < theme::PANEL_MIN_WIDTH * 0.75;
        let handle = root.pages.sessions.list_keys.scroll().clone();
        let place = kit::PlaceKey::new("session-list", root.app.campaigns.active_id())
            .view(&root.app.sessions.list_search.trim().to_lowercase());
        let sessions = &mut root.app.sessions;
        let playing = sessions.gv_list_playing();
        let playing = playing.map(|id| (id, sessions.gv_played().is_some()));
        let lists = &mut root.pages.lists;
        lists.keep(&place, &handle, model.rows.len(), |at| {
            sessions
                .gv_list_id(&model, at)
                .map(|id| kit::RowKey::of(&id))
        });
        let rows_model = std::rc::Rc::clone(&model);
        let row_keys = keys.clone();
        let rows = cx.processor(move |root: &mut SplatRoot, range: Range<usize>, _, cx| {
            let row = |at| row(root, &rows_model, (&row_keys, at), playing, compact, cx);
            range.map(row).collect::<Vec<_>>()
        });
        let list = keys.fill("session-list", "Sessions", root, rows, cx);
        kit::target(div().flex_1().min_h_0().child(list), "id:session-list-keys").into_any_element()
    };
    kit::v_flex()
        .size_full()
        .child(search)
        .child(body)
        .into_any_element()
}
