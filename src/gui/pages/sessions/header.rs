//! The draft picker stays above the panes, even when the left pane is closed.
use super::{comparison, planner, session};
use crate::gui::theme::{Density, FORM_WIDTH, L, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::sessions::page::{View, play::Stage};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, div,
    prelude::FluentBuilder as _, px,
};
use uuid::Uuid;

pub(super) const PICKER: &str = "draft-session";

fn picker(
    root: &mut SplatRoot,
    selected: Option<(Uuid, String)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut picker = kit::Picker::new(
        PICKER,
        "Session picker",
        comparison::choices(root, None),
        cx,
    )
    .title()
    .wide_rows(FORM_WIDTH + L * 5.)
    .placeholder("Choose a session")
    .search_name("Find a session")
    .shortcut("Ctrl+Shift+O")
    .blocked(super::locked(root))
    .on_search_pick(|root, pick, query, _, cx| {
        if let kit::Pick::Row(id) = pick {
            super::choose_draft(root, id);
            root.app.sessions.gv_show_match(id, query);
            cx.notify();
        }
        kit::Answer::Took
    });
    if let Some((id, words)) = selected {
        picker = picker.chosen(words, Some(id));
    }
    picker.into_any_element()
}

fn menu_id(root: &SplatRoot) -> gpui::ElementId {
    super::id(format!(
        "session-actions-{:?}",
        root.app.sessions.gv_selected()
    ))
}

pub(super) fn menu_open(root: &SplatRoot, window: &gpui::Window, cx: &gpui::App) -> bool {
    kit::menu::is_open(&menu_id(root), window, cx)
}

/// The rare acts: those of the page, then those of the open session.
fn action_menu(
    root: &mut SplatRoot,
    open: Option<Uuid>,
    no_folder: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let sessions = &root.app.sessions;
    let blocked = no_folder.or_else(|| super::busy(root)).or_else(|| {
        (sessions.held_new().is_none() && sessions.folder_refusal().is_some())
            .then_some("Check the session folder in Campaign.")
    });
    let subject = open.map_or("the Session page", |_| "this session");
    let menu = kit::MenuButton::more(menu_id(root), "session-actions-button", subject)
        .item(
            kit::MenuItem::new(format!("{}…", super::new_label(&root.app.sessions)))
                .icon(icons::ADD)
                .key(kit::new_key::CHORD.words())
                .blocked(blocked)
                .on_click(kit::clicked(cx, super::new_item)),
        )
        .item(
            kit::MenuItem::new("Templates")
                .icon(icons::DOCUMENT)
                .blocked(no_folder)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.view = View::Templates;
                })),
        );
    let menu = match root.app.sessions.party_hidden {
        true => menu.item(
            kit::MenuItem::new("Show party")
                .icon(icons::PARTY)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.party_bar = Some(true)
                })),
        ),
        false => menu,
    };
    let Some(id) = open else {
        return menu;
    };
    let sessions = &mut root.app.sessions;
    let rename = kit::MenuItem::new("Rename…")
        .key("F2")
        .icon(icons::EDIT)
        .rule_before()
        .blocked(blocked)
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_details()));
    let mut menu = menu.item(rename);
    if sessions.gv_played().is_some_and(|active| active != id) {
        menu = menu.item(
            kit::MenuItem::new("Switch play to this session")
                .icon(icons::RUN)
                .blocked(sessions.resume_blocked(id))
                .on_click(cx.listener(move |root, _, _, cx| planner::switch_play(root, id, cx))),
        );
    }
    menu.item(
        kit::MenuItem::new(sessions.delete_label(id))
            .blocked(blocked.or_else(|| sessions.delete_blocked(&root.app.timeline, id)))
            .rule_before()
            .removal()
            .on_click(kit::clicked(cx, move |root| {
                let app = &mut root.app;
                let seen = app.sessions.session_files(id);
                app.sessions.ask_to_delete(&app.timeline, id, &seen);
            })),
    )
}

pub(super) fn render(
    root: &mut SplatRoot,
    columns: &super::Columns,
    page: Pixels,
    folder_missing: bool,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sessions = &mut root.app.sessions;
    let live = sessions.recording();
    let templates = sessions.gv_templates_shown();
    let form = sessions.gv_form_heading();
    let editing = !templates && sessions.gv_editing_details();
    let locked = sessions.gv_locked();
    let browsing =
        !templates && !folder_missing && (form.is_none() || editing) && !sessions.gv_none_yet();
    let selected = sessions.gv_selected_note();
    let date = selected.map(|note| note.date.clone());
    let selected = selected.map(|note| (note.id, sessions.distinct_label(note)));
    let open = selected.as_ref().map(|(id, _)| *id).filter(|_| browsing);
    let can_play = sessions.gv_has_draft();
    let compact = page < if live { px(1200.) } else { px(760.) };
    // The form has the header to itself, but for a recording and the question before one.
    let acts = open.filter(|_| !editing);
    let record = (live || acts.is_some() || session::asks_to_record(root, window, cx))
        .then(|| session::record_control(root, compact, window, cx));
    let no_folder = folder_missing.then_some(super::NO_FOLDER);
    if templates {
        let count = root.app.sessions.templates().len();
        let count = (count > 0 && !folder_missing)
            .then(|| crate::design::count(count, "template", "templates"));
        let mut header = kit::Header::new("Templates").count(count);
        if !root.app.sessions.gv_new_template_open() {
            let button = kit::Button::secondary("template-new", "New template")
                .icon(icons::ADD)
                .blocked(no_folder);
            let kinds = [("For a session…", false), ("For World notes…", true)];
            let kinds = kinds.map(|(words, of_world)| {
                kit::MenuItem::new(words).on_click(kit::clicked(cx, move |root| {
                    root.app.sessions.gv_new_template(of_world);
                    root.pages.sessions.focus_template = true;
                }))
            });
            let menu = kit::MenuButton::new("template-new-menu", button);
            header = header.main(kinds.into_iter().fold(menu, kit::MenuButton::item));
        }
        // A recording goes on here. Its words wrap, so they have a line of their own.
        return kit::v_flex()
            .flex_none()
            .child(header.draw(page, window, cx))
            .children(record.map(|record| div().pb(L).child(record)))
            .into_any_element();
    }
    let mut actions = Vec::new();
    actions.extend(record.map(IntoElement::into_any_element));
    if let Some(id) = acts.filter(|_| can_play) {
        actions.extend(planner::play_controls(root, id, compact, cx));
    }
    if !editing {
        let menu = action_menu(root, open, no_folder, cx);
        actions.push(kit::layer::column_menu(menu, columns.menu_columns(page)).into_any_element());
    }

    let stage = acts.and_then(|id| root.app.sessions.stage(id, &root.app.timeline));
    let title = if editing {
        super::form::fields(root, cx)
    } else if folder_missing
        && root.app.sessions.notebook_visible()
        && let Some(name) = root.app.sessions.note_name()
    {
        kit::text::one_line(Type::Title, colors().text, name).into_any_element()
    } else if browsing {
        picker(root, selected, cx)
    } else {
        let words = selected
            .filter(|_| locked)
            .map_or_else(|| form.unwrap_or("Session").to_owned(), |(_, words)| words);
        kit::text::one_line(Type::Title, colors().text, words).into_any_element()
    };
    let date = date.filter(|_| acts.is_some()).map(|date| {
        let words = if date.is_empty() {
            "No date".to_owned()
        } else {
            date
        };
        kit::Button::quiet("session-date", words)
            .density(Density::Read)
            .name("Edit date")
            .hint("Edit date")
            .blocked(super::locked(root))
            .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_date()))
    });
    let sessions = &root.app.sessions;
    let held = sessions
        .held_new()
        .filter(|_| !sessions.gv_form_open() && !folder_missing && !locked);
    let held = held.map(|form| {
        let show = kit::clicked(cx, super::new_item);
        kit::pane_step::held_form("session-held", "session", &form.title, show)
    });
    // About the width of the acts and of a title that says enough.
    let acts = L * (actions.len() * 6 + if compact { 14 } else { 17 }) as f32;
    // Beside Lookup let the kit wrap the action group at its actual width.
    let wrap = live || editing || (browsing && root.lookup_beside()) || page < acts;
    let heading = kit::h_flex()
        .min_h(Density::Scan.control())
        .min_w_0()
        .max_w_full()
        .gap(XS)
        .child(
            div()
                .min_w_0()
                .when(editing, |slot| slot.flex_1())
                .child(title),
        )
        .children(stage.map(|stage| {
            // The state that matters at the table has the mark of its acts.
            let word = match stage {
                Stage::InPlay => {
                    let mark = kit::Status::new(icons::RUN, stage.word(), colors().text);
                    kit::status(&mark)
                }
                _ => kit::secondary_text(stage.word()),
            };
            word.flex_none()
        }))
        .children(date.map(|date| div().flex_none().child(date)))
        .when(editing, |line| line.flex_1().min_w(FORM_WIDTH.min(page)));
    match wrap {
        true => kit::title::header(heading, actions, held),
        // A long link to a held draft must leave room for the title.
        false => kit::title::header_line(heading, actions, held, page < acts + L * 9.0),
    }
    .into_any_element()
}
