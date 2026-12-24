//! The Notes panel beside another page (`Sessions::notes_panel`, Ctrl+J): the note of the session
//! being played, from its `## What happened` on, with its title, date, state and close icon.
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::NotesPanel;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window};
use theme::{S, Type, colors};

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::NoteHandle>) {
    let mut text = None;
    let c = colors();
    let panel = root.app.sessions.gv_panel();
    let (title, date) = match &panel {
        NotesPanel::Note { title, date } => (title.clone(), date.clone()),
        _ => ("Notes".to_owned(), None),
    };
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
                .children(date.map(kit::secondary_text)),
        )
        .child(
            kit::IconButton::new("notes-panel-close", crate::gui::icons::CLOSE, "Close Notes")
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.sessions.notes_open = false;
                    crate::gui::pages::screen::end_refusal(root);
                    cx.notify();
                })),
        );
    let body: AnyElement = match panel {
        _ if root.app.campaigns.active_id().is_none() => {
            let message = kit::Message::new(kit::Tone::Info, "Notes belong to a campaign.");
            let choose = root.campaign_first("notes-panel-campaign", cx);
            message.action(choose).into_any_element()
        }
        NotesPanel::NoSession => kit::Message::new(kit::Tone::Info, "No session yet.")
            .action(
                kit::Button::primary("notes-panel-new", "New session")
                    .opens_form()
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_start_new_session();
                    })),
            )
            .into_any_element(),
        NotesPanel::Waits => {
            let offer = super::planner::resume_message(root, cx);
            kit::v_flex().children(offer).into_any_element()
        }
        NotesPanel::NoCurrent => {
            let sessions = &root.app.sessions;
            let playing = sessions.explicit_play();
            let words = match playing.is_some_and(|id| sessions.place_of(id).is_none()) {
                true => format!("{}.", super::planner::NO_NOTE),
                false => "Choose Play session on the Session page to open the note.".into(),
            };
            let open = kit::Button::secondary("notes-panel-sessions", "Open Session");
            let open = open.on_click(cx.listener(|root, _, _, cx| {
                root.app.sessions.notes_open = false;
                root.app.sessions.gv_show_notes();
                root.show_page(crate::Page::Sessions, cx);
            }));
            let message = kit::Message::new(kit::Tone::Info, words).action(open);
            message.into_any_element()
        }
        NotesPanel::Note { .. } => {
            let (editor, drawn) =
                super::note::render(root, super::NoteView::Panel, None, window, cx);
            text = drawn;
            editor
        }
    };
    let footer = super::acts(root, "notes-panel-acts", cx);
    let header = kit::v_flex().child(head).child(kit::rule().my(S));
    let panel = kit::Pane::editor("notes-panel", header, body)
        .inset()
        .children(text.as_ref().map(|_| {
            super::session::note_tools(root, super::NoteView::Panel, window, cx).pt(theme::XS)
        }))
        .messages(footer)
        .note_column()
        .key_context("NotesPanel")
        .bg(c.page)
        .into_any_element();
    (panel, text)
}
