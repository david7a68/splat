//! Create a note or edit its header in place. Enter submits the fields. Escape keeps the draft.
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{Panel, gpui_facade::FormField};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyBinding, ParentElement, Styled,
    Window, actions, div, prelude::FluentBuilder,
};
use theme::{FORM_WIDTH, L, M, S, Type};

actions!(session_form, [LeaveForm]);

const FORM: &str = "SessionForm";

/// The date lives outside the title row. Both are one details form.
pub(super) fn owns_save(root: &SplatRoot) -> bool {
    root.pages.save.in_form(super::super::save::Single::Session)
}

pub(crate) fn editing_field(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(FORM))
}

pub(super) fn init(cx: &mut gpui::App) {
    cx.bind_keys([KeyBinding::new("escape", LeaveForm, Some(FORM))]);
}

fn input(
    key: &str,
    field: FormField,
    label: &'static str,
    words: String,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    let id = gpui::ElementId::Name(format!("session-form-{field:?}-{key}").into());
    let entity = cx.weak_entity();
    let step = entity.clone();
    kit::TextField::new(id, words)
        .name(label)
        .when(matches!(field, FormField::Date), |input| {
            input.list_keys(move |event, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let forward = match event.keystroke.key.as_str() {
                    "up" => true,
                    "down" => false,
                    _ => return,
                };
                let _ = step.update(cx, |root, cx| {
                    root.app.sessions.gv_step_date(forward);
                    cx.stop_propagation();
                    cx.notify();
                });
            })
        })
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.sessions.gv_form_set(field, words)
        }))
        .on_enter(move |_, cx| {
            let _ = entity.update(cx, |root, cx| {
                root.app.sessions.gv_form_create();
                cx.notify();
            });
        })
}

pub(super) fn controls(cx: &mut Context<SplatRoot>) -> gpui::Div {
    let mut context = super::super::save::scope(super::super::save::Single::Session);
    context.add(FORM);
    kit::v_flex()
        .key_context(context)
        .on_action(cx.listener(|root, _: &LeaveForm, _, cx| {
            let sessions = &mut root.app.sessions;
            if sessions.gv_templates_shown() {
                sessions.leave_template_name();
            } else {
                sessions.leave_form();
            }
            cx.notify();
        }))
}

/// Keep the date with its draft. Clicking it puts the caret here, while
/// clicking the pencil in the header puts the caret in the title.
pub(super) fn metadata(
    root: &mut SplatRoot,
    date: String,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sessions = &mut root.app.sessions;
    if let Some(id) = sessions.gv_selected()
        && let Some((words, focus)) = sessions.gv_date_field()
    {
        let date = input(
            &id.to_string(),
            FormField::Date,
            "Date",
            words.to_owned(),
            cx,
        )
        .placeholder("YYYY-MM-DD")
        .focus_selected(focus);
        let mut row = kit::wrapping_row()
            .flex_1()
            .min_w_0()
            .gap(S)
            .child(controls(cx).w(L * 9.).max_w_full().child(date));
        if sessions.gv_date_only() {
            // Move the date and both actions together when the toolbar is narrow.
            row = row.flex_none().max_w_full().child(fields(root, cx));
        }
        return row.into_any_element();
    }
    let date = if sessions.gv_parked_date() {
        format!("{date} · Unsaved date")
    } else {
        date
    };
    let date = kit::Button::quiet("session-date", date)
        .density(theme::Density::Read)
        .icon_after(icons::DAY)
        .name("Edit date")
        .hint("Edit date")
        .blocked(sessions.gv_locked().then_some(super::SWITCH_BLOCKED))
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_date()));
    let count = sessions.gv_recording_count();
    let recordings = (count > 0).then(|| {
        kit::Button::quiet(
            "open-recordings",
            crate::design::count(count, "recording", "recordings"),
        )
        .hint("Open recordings")
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.gv_close_reading();
            root.app.sessions.gv_choose_panel(Panel::Recordings)
        }))
    });
    let row = kit::button::line(std::iter::once(date).chain(recordings))
        .flex_1()
        .min_w_0();
    row.into_any_element()
}

/// The number and title replace the draft picker. The date stays above the editor.
pub(super) fn fields(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let Some(form) = root.app.sessions.gv_form() else {
        return div().into_any_element();
    };
    let key = form
        .editing
        .map_or_else(|| "new".to_owned(), |id| id.to_string());
    let number = input(&key, FormField::Number, "Number", form.number, cx);
    let title = input(&key, FormField::Title, "Session title", form.title, cx)
        .text_type(Type::Heading)
        .focus_selected(form.focus_title && form.editing.is_some())
        .focus(form.focus_title && form.editing.is_none());
    let date_only = root.app.sessions.gv_date_only() && root.app.sessions.gv_editing_details();
    let word = if form.editing.is_some() {
        "Save session"
    } else {
        "Create session"
    };
    let cancel = kit::Button::quiet(
        "session-cancel",
        if form.editing.is_none() && form.changed {
            "Discard draft"
        } else {
            "Cancel"
        },
    )
    .when(form.editing.is_some(), |button| button.compact())
    .on_click(kit::clicked(cx, |root| root.app.sessions.gv_form_cancel()));
    let commit = kit::Button::primary("session-create", word)
        .when(form.editing.is_some(), |button| button.compact())
        .key_when("Ctrl+S", owns_save(root))
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_form_create()));
    let reason = form.creation.reason();
    let kept = reason.map(kit::secondary_text);
    let buttons = if form.editing.is_some() {
        kit::button::inline_form_actions(cancel, commit.blocked(reason))
    } else {
        kit::button::create_actions(
            cancel,
            commit,
            form.creation.destination("Choose a session folder first."),
        )
        .flex_none()
    };
    let error = form
        .error
        .map(|words| kit::Message::new(kit::Tone::Error, words));
    let mut column = controls(cx)
        .when(!date_only, |form| form.w(FORM_WIDTH))
        .max_w_full();
    if date_only {
        column = column
            .child(buttons)
            .children(kept.map(|line| line.pt(theme::XS)));
    } else if root.app.sessions.gv_editing_details() {
        let line = kit::h_flex()
            .gap(S)
            .child(kit::secondary_text("#"))
            .child(div().flex_none().w(L * 4.).child(number))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(title.placeholder("Title (optional)")),
            )
            .child(buttons);
        column = column
            .child(line)
            .children(kept.map(|line| line.pt(theme::XS)));
    } else {
        let date = input(&key, FormField::Date, "Date", form.date, cx);
        let templates = root.app.sessions.gv_templates();
        let selected = templates
            .iter()
            .find(|template| template.name == form.template);
        let preview = selected
            .and_then(|template| template.body.as_ref().ok())
            .map(|text| text.preview.clone().into());
        let fault = selected
            .and_then(|template| template.body.as_ref().err())
            .map(|why| super::templates::read_fault(why.clone(), cx));
        let template = (form.editing.is_none() && !templates.is_empty()).then(|| {
            kit::Dropdown::keyed(
                "session-template",
                "Session template",
                templates.iter().map(|t| (t.name.clone(), t.name.clone())),
                Some(form.template),
            )
            .on_select(kit::on_edit(cx, |root, name: &String| {
                root.app.sessions.gv_form_set(FormField::Template, name);
            }))
        });
        column = column
            .child(kit::field("Title (optional)", None, None, title).pb(S))
            .child(
                kit::wrapping_row()
                    .gap_x(M)
                    .child(kit::field("Number", None, None, number).w(L * 6.0).pb(S))
                    .child(
                        kit::field("Date (YYYY-MM-DD)", None, None, date)
                            .w(L * 9.0)
                            .pb(S),
                    ),
            )
            .children(
                template.map(|template| kit::field("Template", preview, None, template).pb(S)),
            )
            .children(fault)
            .child(buttons);
    }
    column
        .children(error.map(|error| div().pt(S).child(error)))
        .into_any_element()
}

/// `Delete this session?`, while it waits for the DM's choice: what goes (the note) and what
/// stays (its events, fights and recordings, which keep the session's id).
pub(super) fn delete_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    use crate::sessions::page::DeleteReason;
    let review = root.app.sessions.delete_ask()?;
    let question = review.question;
    let ask = &review.target;
    let count = ask.paths().len();
    let files = if count > 1 {
        format!("{count} files for {}", ask.label)
    } else {
        format!("the note of {}", ask.label)
    };
    let stays = ask.stays();
    let (words, confirm) = match review.reason {
        DeleteReason::MultipleFiles => (
            format!(
                "These files share a session ID. This moves {files} to the Trash. You can undo this. {stays}"
            ),
            "Delete all files",
        ),
        DeleteReason::Permanent => (
            format!(
                "This disk has no Trash, so this deletes {files} for good. You cannot undo this. {stays}"
            ),
            "Delete for good",
        ),
    };
    let entity = cx.entity().downgrade();
    let mut dialog = kit::Dialog::new("delete-session", format!("Delete “{}”?", ask.label))
        .child(kit::body_text(words.trim_end().to_owned()));
    for (at, path) in ask.paths().enumerate() {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut file = kit::v_flex()
            .pl(S)
            .items_start()
            .child(kit::secondary_text(name.clone()));
        if let Some(action) = root.app.sessions.gv_delete_copy(at) {
            let path = path.clone();
            file = file.child(kit::button::line([kit::Button::quiet(
                ("session-separate-copy", at),
                "Separate copy",
            )
            .name(format!("Separate copy {name}"))
            .on_click(kit::clicked(cx, move |root| {
                let app = &mut root.app;
                if app.sessions.keep_session(question)
                    && app
                        .sessions
                        .gv_selected_note()
                        .is_some_and(|note| note.also.contains(&path))
                {
                    app.sessions.gv_banner_act(
                        action.clone(),
                        &root.ctx,
                        &app.processing,
                        &app.timeline,
                    );
                }
            }))]));
        }
        dialog = dialog.child(file);
    }
    Some(
        dialog
            .action(
                kit::Button::destructive("delete-session-confirm", confirm).on_click(cx.listener(
                    move |root, _, _, cx| {
                        root.app
                            .sessions
                            .confirm_delete_session(&root.app.timeline, question);
                        cx.notify();
                    },
                )),
            )
            .action(
                kit::Button::secondary("delete-session-keep", "Keep the session").on_click(
                    cx.listener(move |root, _, _, cx| {
                        root.app.sessions.keep_session(question);
                        cx.notify();
                    }),
                ),
            )
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.app.sessions.keep_session(question);
                    cx.notify();
                });
            })
            .present(window, cx),
    )
}
