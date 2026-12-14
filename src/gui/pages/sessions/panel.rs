//! The Notes panel beside another page (`Sessions::notes_panel`, Ctrl+J): the note of the session
//! being played, from its `## What happened` on, with its title, date, state and close icon.
use super::footer;
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::PanelState;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use std::rc::Rc;
use theme::{M, S, Type, colors};

/// The panel, with the `NoteText` of the note it drew when it drew an editable note.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<super::note::NoteText>) {
    let mut text = None;
    let c = colors();
    let panel = root.app.sessions.gv_panel();
    let (title, date) = match &panel {
        PanelState::Note { title, date } => (title.clone(), date.clone()),
        _ => ("Notes".to_owned(), None),
    };
    let status = root
        .app
        .sessions
        .gv_note_status()
        .filter(|_| matches!(panel, PanelState::Note { .. }))
        .map(|status| {
            kit::target(
                kit::status(&kit::Status::of(&status)).ml_auto(),
                "Notes panel state",
            )
        });
    // Let a long status move below the title and date. Only Close needs a fixed slot.
    let head = kit::h_flex()
        .gap(S)
        .child(
            kit::flex_row()
                .flex_wrap()
                .items_baseline()
                .gap_x(S)
                .flex_1()
                .min_w_0()
                .child(
                    kit::text(Type::Section, c.text, title)
                        .min_w_0()
                        .max_w_full(),
                )
                .children(date.map(kit::secondary_text))
                .children(status),
        )
        .child(
            kit::IconButton::new("notes-panel-close", crate::gui::icons::CLOSE, "Close Notes")
                .on_click(cx.listener(|root, _, window, cx| {
                    root.app.sessions.notes_open = false;
                    root.return_from_notes(window, cx);
                    cx.notify();
                })),
        );
    let body: AnyElement = match panel {
        PanelState::NoSession => kit::Message::new(kit::Tone::Info, "No session yet.")
            .action(
                kit::Button::primary("notes-panel-new", "New session")
                    .opens_form()
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_start_new_session();
                    })),
            )
            .into_any_element(),
        PanelState::NoCurrent => kit::Message::new(
            kit::Tone::Info,
            "Choose Play on the Session page or Resume on the DM screen to open the note.",
        )
        .action(
            kit::Button::secondary("notes-panel-sessions", "Open Sessions").on_click(cx.listener(
                |root, _, _, cx| {
                    root.app.sessions.notes_open = false;
                    root.app.sessions.gv_show_notes();
                    root.show_page(crate::Page::Sessions, cx);
                },
            )),
        )
        .into_any_element(),
        PanelState::Note { .. } => {
            let (editor, drawn) = super::note::panel_editor(root, window, cx);
            text = drawn;
            editor
        }
    };
    let lines = root.app.sessions.gv_panel_footer();
    // The panel is one Undo scope: its frame is the surface.
    let scope = kit::UndoScope::new("notes-panel");
    let footer = footer::lines(
        "notes-panel-footer",
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_panel_press(press)),
        cx,
    );
    let panel = scope
        .surface_in(kit::v_flex(), "NotesPanel")
        .size_full()
        .p(M)
        .bg(c.page)
        .child(head)
        .child(kit::rule().my(S))
        .child(div().flex_1().min_h_0().child(body))
        .children(footer::section(footer))
        .into_any_element();
    (panel, text)
}
