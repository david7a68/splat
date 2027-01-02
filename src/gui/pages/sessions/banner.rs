//! What cannot wait, below every page: the recorder, the job, and drafts that need a choice.
use crate::design::{OVERWRITE_DRAFT, RELOAD_DRAFT, Tone};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{DraftAct, Notice};
use crate::sessions::{Clip, Draft, DraftState};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window,
};
use theme::{Density, S, XS};

use super::{note::Comparison, recordings::open_settings};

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
    let waiting = |template| {
        let draft = sessions.editor_draft(template)?;
        (draft.locks() || draft.autosaves() && sessions.folder_missing())
            .then_some((draft, template))
    };
    let draft = (sessions.on_page && sessions.gv_templates_shown())
        .then(|| waiting(true))
        .flatten()
        .or_else(|| waiting(false))
        .or_else(|| {
            // Recreating the saved text is optional. Only offer it in its own
            // editor, after real work, and while the old path is available.
            let template = sessions.gv_templates_shown();
            let draft = sessions.editor_draft(template)?;
            let visible = if template {
                sessions.on_page
                    && !sessions.gv_new_template_open()
                    && !sessions.templates_list_only
            } else {
                sessions.notebook_visible()
            };
            (visible
                && draft.state.is_missing()
                && !draft.pending_words()
                && draft.file_text().is_some()
                && draft.recreate_wait.is_none()
                && !sessions.folder_missing())
            .then_some((draft, template))
        });
    if let Some((draft, template)) = draft {
        let warning = draft_warning(root, draft, template, rows.len(), cx);
        rows.extend(warning.into_iter().map(IntoElement::into_any_element));
    }
    root.pages.sessions.note.comparison_drawn = None;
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
    let mut restart = None;
    if sessions.recording_file_gone() {
        words.push_str(" Stop recording and check the session folder.");
    } else {
        let kept = live.length();
        words.push_str(&format!(" The first {kept} are kept. "));
        match root.app.processing.ready_recorder() {
            Ok(_) => {
                words.push_str("Record again starts a new file.");
                let label = "Record again";
                let button = kit::Button::primary(id(0, label), label).density(Density::Read);
                let menu = "banner-record-again";
                restart = Some(super::session::restart(root, live, menu, button, cx));
            }
            Err(reason) => {
                words.push_str(reason);
                choices.push(button(0, "Choose an input", true, cx, open_settings));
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
    let message = restart.into_iter().fold(message, kit::Message::action);
    let message = choices.into_iter().fold(message, kit::Message::action);
    rows.push(message.into_any_element());
}

/// A missing recording keeps its reason here until a complete row can take over.
fn notice(notice: &Notice, at: usize, cx: &Context<SplatRoot>) -> AnyElement {
    let tone = match notice.clip {
        Clip::Cancelled => Tone::Warning,
        _ => Tone::Error,
    };
    let (session, path) = (notice.session, notice.recording.clone());
    let subject = &notice.subject;
    let (label, words) = notice.banner();
    let open = button(at, label, at == 0, cx, move |root| {
        root.app.sessions.open_recording(session, path.clone());
    })
    .name(format!("{label}: {subject}"))
    .of_line(subject.clone());
    let (name, path) = ("Dismiss this message", notice.recording.clone());
    let dismiss = kit::IconButton::new(id(at, name), icons::CLOSE, format!("{name}: {subject}"))
        .of_line(subject.clone())
        .on_click(kit::clicked(cx, move |root| match path.as_deref() {
            Some(path) => root.app.sessions.dismiss_notice(path),
            None => root.app.sessions.dismiss_start(session),
        }));
    let message = kit::Message::new(tone, words).action(open);
    message.dismiss(dismiss).into_any_element()
}

fn files(root: &SplatRoot, rows: &mut Vec<AnyElement>, cx: &Context<SplatRoot>) {
    let sessions = &root.app.sessions;
    if !sessions.notebook_visible() {
        return;
    }
    if let Some(copies) = sessions.copies() {
        let copies = std::rc::Rc::new(copies);
        let mut words = "These files share a session ID.".to_owned();
        if let Some(draft) = sessions.editor_draft(false)
            && copies.choices().any(|(file, _)| file == draft.path)
        {
            words.push_str(&format!(
                " You are editing {}.",
                sessions.relative_file(&draft.path)
            ));
        }
        words.push_str(" Choose which file to make a separate session.");
        let mut choices = kit::v_flex().gap(S);
        for (at, (path, kept)) in copies.choices().enumerate() {
            let file = sessions.relative_file(path);
            let show = kit::OpenFile::Show(path.to_owned()).footer_link(id(at, "show-copy"), &file);
            let label = format!("Make {file} a separate session");
            let seen = copies.clone();
            let path = path.to_owned();
            let separate = button(at, label, false, cx, move |root| {
                root.app
                    .sessions
                    .separate_copy(&seen, &path, &mut root.app.timeline);
            });
            let keeps = kit::secondary_text(sessions.keeps_history(kept));
            let row = kit::button::toolbar(separate)
                .flex_wrap()
                .gap_y(XS)
                .child(show)
                .child(keeps);
            choices = choices.child(row);
        }
        let message = kit::Message::new(Tone::Warning, words).detail(choices);
        rows.push(message.into_any_element());
    }
    for why in sessions.unlisted_folders() {
        let words = format!("{why} The sessions in it are not in the list.");
        rows.push(kit::Message::new(Tone::Warning, words).into_any_element());
    }
    for file in sessions.unreadable() {
        let words = crate::content_workspace::unread_properties(file.line);
        let words = format!("{}: {words} The file is safe.", file.name);
        let message = kit::Message::new(Tone::Warning, words);
        let ways = kit::OpenFile::links(&format!("banner-{}", rows.len()), &file.path);
        let message = ways.into_iter().fold(message, kit::Message::action);
        rows.push(message.into_any_element());
    }
}

/// Shows or hides both versions over the editor.
fn compare(root: &SplatRoot, template: bool, seen_at: u64, cx: &Context<SplatRoot>) -> kit::Button {
    let at = usize::from(template);
    let shown = root.pages.sessions.note.comparison_drawn == Some(seen_at);
    let words = match shown {
        true => "Hide comparison",
        false => "Compare changes",
    };
    kit::Button::quiet("session-draft-compare", words)
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            let current = root.app.sessions.gv_conflict_texts(template);
            if !matches!(current, Some((seen, ..)) if seen == seen_at) {
                return;
            }
            let compared = &mut root.pages.sessions.note.compared[at];
            if shown {
                *compared = Comparison::Hidden;
                return;
            }
            if !compared.shows(seen_at) {
                *compared = Comparison::open(seen_at, None);
            }
            show_editor(root, template);
        }))
}

/// A pending Resume, a different session or an open Lookup leaves the
/// comparison to the draft's own page. Do not change the session in play.
fn show_editor(root: &mut SplatRoot, template: bool) {
    if template {
        root.app.sessions.templates_list_only = false;
        root.pages.sessions.focus_template = true;
    } else if root.app.page != crate::Page::Sessions
        && !root.lookup_beside()
        && root.app.sessions.gv_panel_takes_words()
    {
        if !root.app.sessions.notes_open {
            root.app.toggle_notes();
        }
        root.app.sessions.return_focus_to_note();
    } else if root.app.sessions.notebook_visible() {
        super::note::go_on_writing(root);
    } else {
        crate::unsaved::open_session(root, crate::sessions::page::CloseWork::Note);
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
    let previous = match &draft.state {
        DraftState::Conflict { seen_at, .. } => Some(*seen_at),
        _ => None,
    };
    let press = move |act| {
        move |root: &mut SplatRoot| {
            root.app.sessions.draft_act(template, revision, act);
            if let Some((seen, ..)) = root.app.sessions.gv_conflict_texts(template) {
                root.pages.sessions.note.compared[usize::from(template)] =
                    Comparison::open(seen, previous);
                show_editor(root, template);
            } else if template {
                show_editor(root, true);
            } else {
                super::note::go_on_writing(root);
            }
        }
    };
    let act = |label: String, act| button(at, label, false, cx, press(act));
    let warning = |words: String| kit::Message::new(Tone::Warning, words);
    let discard = || {
        kit::Button::destructive(id(at, "Discard"), "Discard")
            .of_line(subject.clone())
            .density(Density::Read)
            .on_click(kit::clicked(cx, press(DraftAct::Discard)))
    };
    let retry = || act("Try to save again".to_owned(), DraftAct::Save);
    let sessions = &root.app.sessions;
    // An unlisted note was missing even at the last successful scan.
    let missing_before =
        !template && sessions.gv_selected_note().is_none() && draft.state.is_missing();
    let offline = sessions.folder_missing();
    let mut refused = if offline {
        draft.problem()
    } else if draft.state.is_missing() {
        draft.problem().or_else(|| draft.recreate_wait.clone())
    } else {
        None
    };
    let message = match &draft.state {
        DraftState::Conflict { seen_at, .. } => {
            let undo = "You can undo either choice.";
            let compared = root.pages.sessions.note.compared[usize::from(template)];
            let words = if compared == Comparison::ChangedAgain(*seen_at) {
                let why = splat_content_ui::note_draft::CHANGED_AGAIN;
                format!("{subject} has two versions. {why} {undo}")
            } else {
                format!("{subject} changed on disk. Your draft is safe until you choose. {undo}")
            };
            warning(words)
                .action(compare(root, template, *seen_at, cx))
                .copy_draft(id(at, "Copy my draft"), draft.body.shared())
                .action(act(RELOAD_DRAFT.to_owned(), DraftAct::Reload))
                .action(act(OVERWRITE_DRAFT.to_owned(), DraftAct::Overwrite))
        }
        DraftState::Missing { .. } | DraftState::Failed(_) | DraftState::Unsaved
            if offline && !missing_before =>
        {
            let restore = if sessions.on_page {
                "Restore access to the session folder".to_owned()
            } else {
                format!("Restore access to “{}”", draft.search_folder.display())
            };
            let message = warning(format!(
                "{subject} was not saved. {restore}, then try to save again."
            ))
            .copy_draft(id(at, "Copy my draft"), draft.body.shared())
            .action(retry());
            if draft.state.is_missing() {
                message.action(discard())
            } else {
                message
            }
        }
        DraftState::Missing { .. } if !draft.pending_words() => {
            let advice = sessions.recreation_advice(draft);
            kit::Message::new(
                Tone::Info,
                format!("{subject} is missing. The editor shows the last saved words. {advice}"),
            )
            .action(act(
                "Save these words as a new file".to_owned(),
                DraftAct::SaveAgain,
            ))
        }
        DraftState::Missing { moved_to, .. } => {
            let folder_wait = offline && sessions.folder_fault().is_some();
            let blocked = folder_wait
                .then_some(super::NO_FOLDER)
                .or(draft.recreate_wait.as_deref());
            let save = act(
                "Save my draft as a new file".to_owned(),
                DraftAct::SaveAgain,
            )
            .blocked(
                blocked
                    .map(|why| format!("Cannot save a new file. {}.", why.trim_end_matches('.'))),
            );
            let advice = sessions.recreation_advice(draft);
            let message = if let Some(path) = moved_to.as_ref().filter(|_| !folder_wait) {
                let path = sessions.relative_file(path);
                warning(format!("{subject} moved to {path}. {advice}"))
                    .action(act(format!("Save my draft to {path}"), DraftAct::SaveMoved))
            } else if let Some(why) = refused.take() {
                // Session already names the refused root above. Keep the
                // file-specific reason on Save and any separate write error here.
                let shared = sessions.notebook_visible()
                    && sessions.folder_refusal().is_some()
                    && draft.recreate_wait.as_deref() == Some(why.as_str());
                if shared {
                    warning(format!("The note is missing. {advice}"))
                } else {
                    kit::Message::new(Tone::Error, format!("The file is missing. {why} {advice}"))
                }
            } else if folder_wait {
                warning(format!(
                    "Restore the session folder before saving. {advice}"
                ))
            } else {
                warning(format!("{subject} is missing. {advice}"))
            };
            message
                .copy_draft(id(at, "Copy my draft"), draft.body.shared())
                .action(save)
                .action(discard())
        }
        DraftState::Failed(_) => {
            let problem = draft.problem().unwrap_or_default();
            let words = match problem.strip_prefix("Not saved. ") {
                Some(why) => format!("{subject} was not saved. {why}"),
                None => format!("{subject}: {problem}"),
            };
            kit::Message::new(Tone::Error, words).action(retry())
        }
        _ => return Vec::new(),
    };
    let refused = refused.map(|why| kit::Message::new(Tone::Error, format!("{subject}: {why}")));
    refused.into_iter().chain([message]).collect()
}
