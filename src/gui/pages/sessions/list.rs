//! The list of sessions: a search, then one row per note with its date, its recording state and
//! a word for a session that is planned or in play.
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{ListModel, play::Stage};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, prelude::*,
};
use std::ops::Range;
use theme::{Density, M, S, Type, XS, colors};

const CONTEXT: &str = "SessionList";

pub(super) fn has_keyboard(window: &Window) -> bool {
    let stack = window.context_stack();
    stack.iter().any(|context| context.contains(CONTEXT))
}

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
            cx.notify();
            let Some(id) = root.app.sessions.gv_list_id(&acted, row) else {
                return false;
            };
            super::choose_draft(root, id);
            let words = root.app.sessions.list_search.clone();
            root.app.sessions.gv_show_match(id, &words);
            let taken = root.app.sessions.gv_selected() == Some(id);
            if temporary && taken {
                root.app.sessions.gv_hide_panel();
                root.app.sessions.gv_focus_words();
            }
            taken
        },
    )
    // While the DM searches, the best match comes first, and `render` suggests it for Enter.
    .start_at(open.filter(|_| root.app.sessions.list_search.trim().is_empty()))
    .rows(
        move |_| std::rc::Rc::clone(&index),
        |root, id| {
            let Ok(id) = id.parse::<uuid::Uuid>() else {
                return Vec::new();
            };
            let delete = root.app.sessions.delete_label(id);
            let seen = root.app.sessions.session_files(id);
            let blocked = super::busy(root);
            let note = root
                .app
                .sessions
                .gv_note_of(id)
                .filter(|n| n.also.is_empty());
            let copy = note.and_then(|n| {
                use splat_content_ui::note_editor::LinkContext::Prose;
                let file = super::note::document(&root.app.campaigns, &n.path)?;
                let index = root.app.lookup.index()?;
                let at = index.at_file(file.id(), file.path())?;
                let link = crate::gui::links::written_link(&index, at, None, Prose).ok()?;
                Some(kit::RowCommand::copy(
                    id.to_string().into(),
                    link.text().to_owned(),
                    |root: &mut SplatRoot| &mut root.pages.sessions.list_keys,
                ))
            });
            let files = note.map(|n| kit::OpenFile::commands(n.path.clone()));
            let sessions = &root.app.sessions;
            let mut rows = vec![
                kit::RowCommand::rename(move |root: &mut SplatRoot, _, cx| {
                    super::choose_draft(root, id);
                    if root.app.sessions.gv_selected() == Some(id) {
                        root.app.sessions.gv_edit_details();
                    }
                    cx.notify();
                })
                .blocked(blocked),
                copy.unwrap_or_else(kit::RowCommand::unavailable_link),
            ];
            rows.extend(files.into_iter().flatten());
            rows.push(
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
            );
            rows
        },
    )
}

const SEARCH: &str = "session-search";

fn search(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    opens: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = root.app.sessions.list_search.clone();
    let field = kit::TextField::search_for(
        SEARCH,
        words,
        "Search the sessions",
        "Find a session…",
        cx,
        |root, words| {
            words.clone_into(&mut root.app.sessions.list_search);
            root.pages.sessions.list_keys.reset();
        },
    )
    .clearable("session-search-clear", "Clear session search")
    .focus_selected(opens);
    let new = kit::Button::secondary("session-list-new", "New")
        .opens_form()
        .name("New session")
        .icon(icons::ADD)
        .hint(kit::new_key::hint("New session"))
        .blocked(super::busy(root))
        .on_click(kit::clicked(cx, super::new_item));
    kit::h_flex()
        .gap(S)
        .pb(XS)
        .child(keys.field(field, cx).flex_1().min_w_0())
        .child(new)
        .into_any_element()
}

fn row(
    root: &SplatRoot,
    model: &ListModel,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let sessions = &root.app.sessions;
    let locked = super::locked(root);
    let note = &sessions.gv_notes()[model.rows[at]];
    let id = note.id;
    let stage = sessions.row_stage(id, &root.app.timeline);
    let selected = sessions.gv_selected() == Some(id);
    let (file, excerpt) = sessions.list_facts(model, at);
    let status = sessions.list_status(id);
    let small = |words| kit::text::one_line(Type::Small, c.muted, words).min_w_0();
    let mut spoken = note.date.clone();
    // The date stays in each row, also in one that shows a match.
    let mut detail = kit::flex_row()
        .items_baseline()
        .gap_x(XS)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(small(note.date.clone()).flex_none());
    let dot = || kit::text(Type::Small, c.muted, "·").flex_none();
    if let Some(clip) = status {
        let look = super::clip_status(clip);
        detail = detail
            .child(dot())
            .child(div().flex_none().child(kit::status(&look)));
        spoken.push_str(&format!(" · {}", clip.status().word));
    }
    if let Some(stage) = stage {
        let word = match stage {
            Stage::InPlay => format!("{} {}", icons::RUN, stage.word()),
            _ => stage.word().to_owned(),
        };
        detail = detail.child(dot()).child(small(word).flex_none());
        spoken.push_str(&format!(" · {}", stage.word()));
    }
    let terms = crate::matching::search_terms(&sessions.list_search, false);
    for words in [file, excerpt].into_iter().flatten() {
        spoken.push_str(&format!(" · {words}"));
        let words = kit::marked(Type::Small, c.muted, words, &terms).min_w_0();
        detail = detail.child(dot()).child(words);
    }
    let mut name = format!("{} · {spoken}", note.label());
    if let Some(why) = locked {
        name.push_str(&format!(" · {why}"));
    }
    let title = kit::list::title(note.label(), selected, &terms);
    let unsaved = sessions.unsaved_note();
    let item = kit::Row::new(super::id(format!("session-row-{id}")), name.clone())
        .only_words(true)
        .height(row_height())
        .selected(selected)
        .unsaved(unsaved.is_some_and(|draft| draft.path == note.path))
        .child(kit::list::two_lines(title, detail).py(M / 2.0));
    let item = match locked {
        Some(_) => item.listed(keys.listed(at)),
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
    temporary: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let model = root.app.sessions.gv_list();
    let keys = keys(root, &model, temporary);
    let opens = std::mem::take(&mut root.pages.sessions.list_opens);
    let search = search(root, &keys, opens, cx);
    let body = if model.rows.is_empty() {
        let words = &root.app.sessions.list_search;
        kit::NoMatches::new(SEARCH, "sessions", words).into_any_element()
    } else {
        let searched = !root.app.sessions.list_search.trim().is_empty();
        let handle = root.pages.sessions.list_keys.scroll().clone();
        let place = kit::PlaceKey::new("session-list", root.app.campaigns.active_id())
            .view(&root.app.sessions.list_search.trim().to_lowercase());
        let sessions = &root.app.sessions;
        let lists = &mut root.pages.lists;
        lists.keep(&place, &handle, model.rows.len(), |at| {
            sessions
                .gv_list_id(&model, at)
                .map(|id| kit::RowKey::of(&id))
        });
        if opens && let Some(open) = sessions.gv_list_selected(&model) {
            keys.set_active(root, open);
        } else if searched && keys.active(root).is_none() {
            keys.suggest(root, Some(0), true);
        }
        let rows_model = std::rc::Rc::clone(&model);
        let row_keys = keys.clone();
        let rows = cx.processor(move |root: &mut SplatRoot, range: Range<usize>, _, cx| {
            let row = |at| row(root, &rows_model, (&row_keys, at), cx);
            range.map(row).collect::<Vec<_>>()
        });
        let list = keys.fill("session-list", "Sessions", root, rows, cx);
        kit::target(div().flex_1().min_h_0().child(list), "id:session-list-keys").into_any_element()
    };
    kit::v_flex()
        .key_context(CONTEXT)
        .size_full()
        .child(search)
        .child(body)
        .into_any_element()
}
