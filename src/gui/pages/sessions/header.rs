//! The draft picker stays above the panes, even when the left pane is closed.
use super::{comparison, planner, session};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, L, LINE_GAP, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::sessions::Note;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, div,
    prelude::FluentBuilder as _,
};
use uuid::Uuid;

pub(super) fn label(note: &Note) -> String {
    note.label()
}

fn picker(
    root: &mut SplatRoot,
    selected: Option<(Uuid, String)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut picker = kit::Picker::new(
        "draft-session",
        "Session picker",
        comparison::choices(root, None),
        cx,
    )
    .title()
    .placeholder("Choose a session")
    .search_name("Find a session")
    .shortcut("Ctrl+Shift+O")
    .blocked(
        root.app
            .sessions
            .gv_locked()
            .then_some(super::SWITCH_BLOCKED),
    )
    .on_pick(|root, pick, _, cx| {
        if let kit::Pick::Row(id) = pick {
            super::choose_draft(root, id);
            cx.notify();
        }
        kit::Answer::Took
    });
    if let Some((id, words)) = selected {
        picker = picker.chosen(words, Some(id));
    }
    picker.into_any_element()
}

fn action_menu(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) -> kit::MenuButton {
    let blocked = if root.app.sessions.gv_locked() {
        Some(super::SWITCH_BLOCKED)
    } else if root.app.sessions.gv_editing_details() {
        Some("Finish editing the session details first.")
    } else {
        None
    };
    let mut menu = kit::MenuButton::icon(
        gpui::ElementId::Name(format!("session-actions-{id}").into()),
        kit::IconButton::new(
            "session-actions-button",
            icons::EXPAND,
            "More actions for this session",
        ),
    );
    if root
        .app
        .sessions
        .gv_played()
        .is_some_and(|active| active != id)
    {
        menu = menu.item(
            kit::MenuItem::new("Switch play to this session")
                .icon(icons::RUN)
                .blocked(root.app.sessions.play_blocked(Some(id)))
                .on_click(cx.listener(move |root, _, _, cx| {
                    if root.app.sessions.gv_selected() == Some(id)
                        && root.app.sessions.switch_play(id)
                    {
                        root.show_page(crate::Page::Screen, cx);
                    }
                })),
        );
    }
    menu.item(
        kit::MenuItem::new("Edit date…")
            .icon(icons::DAY)
            .blocked(blocked)
            .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_date())),
    )
    .item(
        kit::MenuItem::new("Delete session")
            .blocked(blocked.or_else(|| root.app.sessions.delete_blocked(&root.app.timeline, id)))
            .rule_before()
            .removal()
            .on_click(kit::clicked(cx, move |root| {
                // A menu can outlive its note if a sync changes the selection.
                if root.app.sessions.gv_selected() == Some(id) {
                    root.app.sessions.press_delete_session(&root.app.timeline);
                }
            })),
    )
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    folder_missing: bool,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sessions = &mut root.app.sessions;
    let templates = sessions.gv_templates_shown();
    let form = sessions.gv_form_heading();
    let editing = !templates && sessions.gv_editing_details();
    let locked = sessions.gv_locked();
    let browsing = !templates
        && !folder_missing
        && (form.is_none() || editing)
        && !sessions.gv_notes().is_empty();
    let selected = sessions
        .gv_selected()
        .and_then(|id| sessions.gv_note_of(id))
        .map(|note| (note.id, label(note)));
    let id = selected.as_ref().map(|(id, _)| *id);
    let can_play = browsing && sessions.gv_has_draft();

    let new = (browsing && !editing).then(|| {
        kit::Button::quiet("session-new", "New")
            .opens_form()
            .icon(icons::ADD)
            .name("New session")
            .hint("New session")
            .blocked(locked.then_some(super::SWITCH_BLOCKED))
            .on_click(kit::clicked(cx, super::new_item))
    });
    let mut actions = Vec::new();
    if templates && !sessions.gv_new_template_open() {
        actions.push(
            kit::Button::secondary("template-new", "New template")
                .opens_form()
                .icon(icons::ADD)
                .on_click(kit::clicked(cx, super::new_item))
                .into_any_element(),
        );
    }
    if !templates {
        actions.push(
            kit::Button::quiet("session-templates", "Templates")
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_show_templates();
                }))
                .into_any_element(),
        );
    }
    if sessions.party_hidden {
        actions.push(
            kit::Button::quiet("session-show-party", "Show party")
                .icon(icons::PARTY)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.party_bar = Some(true);
                }))
                .into_any_element(),
        );
    }
    let record = if sessions.recording() || (browsing && id.is_some()) {
        Some(session::record_control(root, window, cx))
    } else {
        None
    };
    if templates {
        let count = root.app.sessions.gv_templates().len();
        let context = (count > 0 && !folder_missing)
            .then(|| crate::design::count(count, "template", "templates").into());
        actions.extend(record);
        return kit::page_header("Templates", context, actions).into_any_element();
    }
    if let Some(id) = id.filter(|_| can_play) {
        actions.push(planner::play_button(root, id, cx).into_any_element());
    }
    actions.extend(record);
    let editable = id.filter(|_| browsing);
    if let Some(id) = editable {
        actions.push(action_menu(root, id, cx).into_any_element());
    }

    let title = if editing {
        super::form::fields(root, cx)
    } else if browsing {
        picker(root, selected, cx)
    } else {
        let words = selected
            .filter(|_| locked)
            .map_or_else(|| form.unwrap_or("Session").to_owned(), |(_, words)| words);
        kit::text::one_line(Type::Title, colors().text, words.clone())
            .id("session-title")
            .with_tooltip(words)
            .into_any_element()
    };
    let actions = kit::wrapping_row()
        .max_w(width)
        .flex_none()
        .justify_end()
        .gap(S)
        .children(actions);
    let heading = kit::h_flex()
        .min_h(Density::Glance.control())
        .min_w_0()
        .gap(XS)
        .child(
            div()
                .min_w_0()
                .when(editing, |slot| slot.flex_1())
                .child(title),
        )
        .children(editable.filter(|_| !editing).map(|_| {
            kit::IconButton::new("session-rename", icons::EDIT, "Rename session")
                .hint("Edit title and number")
                .blocked(locked.then_some(super::SWITCH_BLOCKED))
                .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_details()))
        }))
        .children(new);
    let row = kit::wrapping_row()
        .min_h(Density::Scan.control())
        .justify_end()
        .gap_x(S)
        .child(
            heading
                .flex_1()
                .min_w(crate::gui::theme::PANEL_MIN_WIDTH.min(width)),
        )
        .child(actions);
    kit::v_flex()
        .w_full()
        .flex_none()
        .child(row)
        .child(kit::rule().mt(LINE_GAP))
        .child(kit::gap(L))
        .into_any_element()
}
