//! What cannot wait, below every page: the recorder, the job, and drafts that need a choice.
use crate::design::{OVERWRITE_DRAFT, RELOAD_DRAFT, Tone};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{Alert, AlertKind, DraftAct, recording_destination};
use crate::sessions::{Draft, DraftState, Dropped};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div,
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
    let alerts: Vec<_> = (root.app.sessions.alerts_elsewhere())
        .map(|(index, _)| index)
        .collect();
    for index in alerts {
        let at = rows.len();
        rows.push(alert(root, index, at, cx));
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
        let inset = if template {
            gpui::px(0.)
        } else {
            beside_notes(root, window, cx)
        };
        for message in draft_warning(root, draft, template, rows.len(), cx) {
            rows.push(div().pl(inset).child(message).into_any_element());
        }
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

/// The Notes panel holds the note: its question stands under the panel.
fn beside_notes(root: &SplatRoot, window: &Window, cx: &Context<SplatRoot>) -> gpui::Pixels {
    let panel = root.app.sessions.notes_open
        && root.app.page != crate::Page::Sessions
        && root.app.lookup.place() != crate::lookup::Place::Panel;
    if !panel {
        return gpui::px(0.);
    }
    let width = root.side_width(window, cx).unwrap_or_default();
    (root.page_width(window, cx) + width - width.max(theme::FORM_WIDTH)).max(gpui::px(0.))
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
                choices.push(button(0, "Record again", true, cx, move |root| {
                    let app = &mut root.app;
                    app.sessions
                        .record_again(&app.processing, session, &root.ctx);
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

fn alert(root: &SplatRoot, index: usize, at: usize, cx: &Context<SplatRoot>) -> AnyElement {
    let sessions = &root.app.sessions;
    let settings = &root.app.processing;
    let alert = &sessions.alerts[index];
    let session = alert.session;
    let open = sessions.gv_selected() == Some(session);
    let first = at == 0;
    let stopped = alert.kind == AlertKind::Stopped;
    let gone = sessions.folder_missing();
    let recording = alert.recording.as_ref();
    let missing_input = stopped
        && !gone
        && (settings.input_missing() || recording.is_some_and(|row| row.missing_input()));
    let tone = match alert.kind {
        AlertKind::Cancelled => Tone::Warning,
        _ => Tone::Error,
    };
    let mut message = kit::Message::new(tone, alert_words(alert, gone, missing_input));
    if missing_input {
        message = message.action(button(at, "Choose an input", first, cx, |root| {
            root.app.sessions.choose_recording_input();
        }));
    }
    let job = matches!(alert.kind, AlertKind::Failed | AlertKind::Cancelled);
    if let Some(row) = recording.filter(|_| job) {
        let blocked = sessions.processing_blocked(row, settings);
        let shown = row.clone();
        let clip = row.title.clone();
        message = message.detail(kit::secondary_text(clip.clone()));
        let label = if row.summary {
            "Review replacement…"
        } else {
            message = message
                .detail(kit::help(recording_destination(settings, row.audio, open)))
                .after(super::recordings::preview_button(
                    format!("retry-preview-{at}").into(),
                    session,
                    cx,
                ));
            "Continue processing"
        };
        let press = move |root: &mut SplatRoot| {
            let app = &mut root.app;
            app.sessions.process_recording(
                &root.ctx,
                session,
                &shown,
                &app.processing,
                &app.timeline,
            );
        };
        let why = blocked.as_ref().map(|block| block.words.clone());
        message = message.action(
            button(at, label, first, cx, press)
                .name(format!("{label}: {clip}"))
                .blocked(why.clone()),
        );
        message = match blocked.and_then(|block| block.link) {
            Some(link) => {
                let words = link.words().to_owned();
                let link = kit::Link::new(format!("retry-settings-{at}"), words).on_click(
                    kit::clicked(cx, move |root| {
                        root.app.sessions.open_processing_settings(link.clone());
                    }),
                );
                message.after(link.small().wrap())
            }
            None => why
                .into_iter()
                .fold(message, |message, why| message.after(kit::help(why))),
        };
    }
    if stopped && !sessions.recording() && !gone {
        let blocked = sessions.record_blocked(settings);
        let primary = first && !missing_input && blocked.is_none();
        let again = button(at, "Record again", primary, cx, move |root| {
            let app = &mut root.app;
            app.sessions
                .record_again(&app.processing, session, &root.ctx);
        });
        message = message.action(again.blocked(blocked));
    }
    let path = recording.map(|row| row.path.clone());
    message = message.action(button(at, "Open in Session", false, cx, move |root| {
        root.app.sessions.open_recording(session, path.clone());
    }));
    let name = "Dismiss this message";
    let dismiss = kit::IconButton::new(id(at, name), icons::CLOSE, name)
        .on_click(kit::clicked(cx, move |root| {
            root.app.sessions.dismiss_alert(index)
        }));
    let words = div().flex_1().min_w_0().child(message);
    let words = match alert.said.clone() {
        Some(said) => words
            .id(SharedString::from(format!("banner-words-{at}")))
            .with_tooltip(said)
            .into_any_element(),
        None => words.into_any_element(),
    };
    let row = kit::flex_row().items_start().gap(S);
    row.child(words).child(dismiss).into_any_element()
}

fn alert_words(alert: &Alert, folder_gone: bool, missing_input: bool) -> String {
    let recovery = match alert.kind {
        AlertKind::Stopped if folder_gone => "Check the session folder before recording again.",
        AlertKind::Stopped if missing_input => "Choose an input, then record again.",
        AlertKind::Stopped => "Check the microphone, then record again.",
        _ => match &alert.problem {
            Some(problem) => return format!("{} {problem} Nothing was sent.", alert.words),
            None => return alert.words.clone(),
        },
    };
    format!("{} {recovery}", alert.words)
}

/// Two files with one id, and the files that Splat cannot read.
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

/// The question of a draft whose file changed, went away, or could not be written.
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
        DraftState::Missing { .. } if matches!(draft.dropped, Some(Dropped::Discarded(_))) => {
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
