//! What cannot wait, below every page: the recorder, the job, and drafts that need a choice.
use crate::design::{OVERWRITE_DRAFT, RELOAD_DRAFT, Tone};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{DraftAct, Ended, Notice};
use crate::sessions::{Draft, DraftState};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use theme::{Density, S, XS};

fn id(at: usize, label: &str) -> ElementId {
    ElementId::Name(SharedString::from(format!("banner-{at}-{label}")))
}

fn button(
    at: usize,
    label: impl Into<String>,
    primary: bool,
    cx: &Context<SplatRoot>,
    press: impl Fn(&mut SplatRoot) + 'static,
) -> kit::Button {
    let label = label.into();
    kit::Button::primary_when(primary, id(at, &label), label)
        .density(Density::Read)
        .on_click(kit::clicked(cx, press))
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let mut rows = Vec::new();
    recorder(root, &mut rows, cx);
    for found in root.app.sessions.notices_elsewhere() {
        let at = rows.len();
        rows.push(notice(found, at, cx));
    }
    files(root, &mut rows, cx);
    let sessions = &root.app.sessions;
    let draft = if sessions.on_page && sessions.gv_templates_shown() {
        sessions.editor_draft(true).map(|draft| (draft, true))
    } else {
        None
    };
    let draft = draft
        .filter(|(draft, _)| draft.needs_attention())
        .or_else(|| sessions.unsaved_note().map(|draft| (draft, false)));
    if let Some((draft, template)) = draft {
        let warning = draft_warning(root, draft, template, rows.len(), cx);
        rows.extend(warning.into_iter().map(IntoElement::into_any_element));
    }
    if rows.is_empty() {
        return None;
    }
    let rows = kit::v_flex().gap(S).py(XS).children(rows);
    let notice = kit::status::page_notice()
        .max_h(window.viewport_size().height / 3.0)
        .child(kit::scroll_column("session-banner", rows));
    Some(notice.into_any_element())
}

fn recorder(root: &SplatRoot, rows: &mut Vec<AnyElement>, cx: &Context<SplatRoot>) {
    let sessions = &root.app.sessions;
    let Some(live) = sessions.stalled_elsewhere() else {
        return;
    };
    let session = live.session;
    let mut words = format!("The recording of “{}” stopped saving audio.", live.label);
    let mut choices = Vec::new();
    if sessions.recording_file_gone() {
        words.push_str(" Stop recording and check the session folder.");
    } else {
        let kept = live.length();
        words.push_str(&format!(" The first {kept} are kept. "));
        match root.app.processing.ready_recorder() {
            Ok(_) => {
                words.push_str("Record again starts a new file.");
                choices.push(button(0, "Record again", true, cx, |root| {
                    let app = &mut root.app;
                    app.sessions.record_again(&app.processing, &root.ctx);
                }));
            }
            Err(reason) => {
                words.push_str(reason);
                choices.push(button(0, "Choose an input", true, cx, |root| {
                    root.app.sessions.choose_recording_input();
                }));
            }
        }
    }
    if !sessions.on_page || sessions.gv_selected() != Some(session) {
        choices.push(button(0, "Open in Session", false, cx, |root| {
            root.app.sessions.open_live_recording();
        }));
    }
    if !sessions.on_page {
        choices.push(button(0, "Stop recording", false, cx, |root| {
            root.app.sessions.stop_recording(&root.ctx);
        }));
    }
    let message = kit::Message::new(Tone::Error, words);
    let message = choices.into_iter().fold(message, kit::Message::action);
    rows.push(message.into_any_element());
}

/// The recording's row has every way to go on.
fn notice(notice: &Notice, at: usize, cx: &Context<SplatRoot>) -> AnyElement {
    let tone = match notice.kind {
        Ended::Cancelled => Tone::Warning,
        _ => Tone::Error,
    };
    let (session, path) = (notice.session, notice.recording.clone());
    let open = button(at, "Open in Session", at == 0, cx, move |root| {
        root.app.sessions.open_recording(session, path.clone());
    });
    let message = kit::Message::new(tone, notice.words.clone()).action(open);
    let name = "Dismiss this message";
    let words = notice.words.clone();
    let dismiss = kit::IconButton::new(id(at, name), icons::CLOSE, name).on_click(kit::clicked(
        cx,
        move |root| {
            root.app.sessions.dismiss_notice(&words);
        },
    ));
    let row = kit::flex_row().items_start().gap(S);
    let words = div().flex_1().min_w_0().child(message);
    row.child(words).child(dismiss).into_any_element()
}

fn files(root: &SplatRoot, rows: &mut Vec<AnyElement>, cx: &Context<SplatRoot>) {
    let sessions = &root.app.sessions;
    if !sessions.notebook_visible() {
        return;
    }
    let name = |path: &std::path::Path| crate::sessions::path_name(path);
    if let Some(note) = sessions.gv_selected_note() {
        let session = note.id;
        for copy in &note.also {
            let words = format!(
                "{} and {} claim to be the same session.",
                name(&note.path),
                name(copy)
            );
            let label = format!("Make {} a separate session", name(copy));
            let path = copy.clone();
            let separate = button(rows.len(), label, false, cx, move |root| {
                root.app.sessions.separate_copy(session, &path);
            });
            let message = kit::Message::new(Tone::Warning, words).action(separate);
            rows.push(message.into_any_element());
        }
    }
    let unreadable = sessions.unreadable();
    if !unreadable.is_empty() {
        let words = format!(
            "Splat cannot read the properties of {}, so it is not listed. The file is safe. Repair it to bring it back.",
            unreadable.join(", ")
        );
        rows.push(kit::Message::new(Tone::Warning, words).into_any_element());
    }
}

fn draft_warning(
    root: &SplatRoot,
    draft: &Draft,
    template: bool,
    at: usize,
    cx: &Context<SplatRoot>,
) -> Vec<kit::Message> {
    let subject = match root.app.sessions.note_name().filter(|_| !template) {
        Some(name) => format!("The note of {name}"),
        None => format!("Template “{}”", crate::sessions::file_stem(&draft.path)),
    };
    let revision = draft.revision();
    let act = |label: String, act| {
        button(at, label, false, cx, move |root| {
            root.app.sessions.draft_act(template, revision, act);
        })
    };
    let warning = |words: String| kit::Message::new(Tone::Warning, words);
    let message = match &draft.state {
        DraftState::Conflict { .. } => {
            let words = match template {
                true => "Compare both copies. You can undo a reload.",
                false => {
                    "Keep writing in your local draft. You can undo a reload. Choose before you open another session."
                }
            };
            warning(format!("{subject} changed on disk. {words}"))
                .action(copy_draft(root, draft, template, at, cx))
                .action(act(RELOAD_DRAFT.to_owned(), DraftAct::Reload))
                .action(act(OVERWRITE_DRAFT.to_owned(), DraftAct::Overwrite))
        }
        DraftState::Missing { .. } if draft.dropped.is_some() => {
            warning(format!("{subject} is gone from the folder. The editor shows its last saved words. Save them as a new file to keep them."))
                .action(act("Save these words as a new file".to_owned(), DraftAct::SaveAgain))
        }
        DraftState::Missing { moved_to, .. } => {
            let message = match moved_to {
                Some(path) => {
                    let path = path.strip_prefix(&draft.search_folder).unwrap_or(path).display();
                    warning(format!(
                        "{subject} was moved or renamed. It is now {path}. Your draft is still here."
                    ))
                    .action(act(format!("Save my draft to {path}"), DraftAct::SaveMoved))
                }
                None => warning(format!("{subject} is gone from the folder. Your draft is still here. Choose where to save it, or discard it.")),
            };
            let discard = kit::Button::destructive(id(at, "Discard"), "Discard")
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.app
                        .sessions
                        .draft_act(template, revision, DraftAct::Discard);
                }));
            message
                .action(act("Save my draft as a new file".to_owned(), DraftAct::SaveAgain))
                .action(discard)
        }
        DraftState::Failed(_) => {
            let problem = draft.problem().unwrap_or_default();
            let words = match problem.strip_prefix("Not saved. ") {
                Some(why) => format!("{subject} was not saved. {why}"),
                None => format!("{subject}: {problem}"),
            };
            kit::Message::new(Tone::Error, words)
                .action(act("Try to save again".to_owned(), DraftAct::Save))
        }
        _ => return Vec::new(),
    };
    let refused = draft.save_again_error();
    let refused = refused.map(|why| kit::Message::new(Tone::Error, format!("{subject}: {why}")));
    refused.into_iter().chain([message]).collect()
}

fn copy_draft(
    root: &SplatRoot,
    draft: &Draft,
    template: bool,
    at: usize,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    let revision = draft.body.revision();
    let copied = root.pages.sessions.copied_draft.as_ref();
    let copied = copied.and_then(kit::Copied::owner) == Some(&revision);
    let label = "Copy my draft";
    kit::Button::secondary(id(at, label), label)
        .copied(copied)
        .icon(if copied { icons::OK } else { icons::COPY })
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, window, cx| {
            let draft = root.app.sessions.editor_draft(template);
            let Some(draft) = draft.filter(|draft| draft.body.revision() == revision) else {
                return;
            };
            let words = draft.body.snapshot().words.to_string();
            root.pages.sessions.copied_draft =
                Some(kit::Copied::write(revision, words, window, cx));
            cx.notify();
        }))
}
