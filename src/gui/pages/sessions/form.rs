//! Create a note or edit its header in place. Enter submits the fields. Escape keeps the draft.
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{FormField, Panel};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyBinding, ParentElement, Styled,
    Window, actions, div, prelude::FluentBuilder,
};
use theme::{FORM_WIDTH, L, M, S, Type};

actions!(session_form, [LeaveForm]);

const FORM: &str = "SessionForm";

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
    let step = cx.weak_entity();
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
        .on_enter(kit::on_act(cx, |root| {
            root.app.sessions.gv_form_create(&root.app.timeline);
        }))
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

pub(super) fn metadata(
    root: &mut SplatRoot,
    date: String,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sessions = &mut root.app.sessions;
    if let Some(id) = sessions
        .gv_selected()
        .filter(|_| sessions.gv_editing_details())
    {
        let focus = sessions
            .focus_form
            .take_if(|field| *field == FormField::Date);
        let words = sessions.form.as_ref().map(|form| form.date.clone());
        let words = words.unwrap_or_default();
        let date = input(&id.to_string(), FormField::Date, "Date", words, cx)
            .placeholder("YYYY-MM-DD")
            .focus_selected(focus.is_some());
        let mut row = kit::wrapping_row()
            .flex_1()
            .min_w_0()
            .gap(S)
            .child(controls(cx).w(L * 9.).max_w_full().child(date));
        if sessions.gv_date_only() {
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
    let count = sessions.recordings.len();
    let recordings = (count > 0).then(|| {
        kit::Button::quiet(
            "open-recordings",
            crate::design::count(count, "recording", "recordings"),
        )
        .hint("Open recordings")
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.reading = None;
            root.app.sessions.gv_choose_panel(Panel::Recordings)
        }))
    });
    let row = kit::button::line(std::iter::once(date).chain(recordings))
        .flex_1()
        .min_w_0();
    row.into_any_element()
}

pub(super) fn fields(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let owns_save = owns_save(root);
    let sessions = &mut root.app.sessions;
    let title_focus = sessions
        .focus_form
        .take_if(|field| *field == FormField::Title);
    let ready = sessions.form_ready();
    let details = sessions.gv_editing_details();
    let Some(form) = &sessions.form else {
        return div().into_any_element();
    };
    let old = form.editing.is_some();
    let owner = form.owner();
    let key = owner.map_or_else(|| "new".to_owned(), |id| id.to_string());
    let number = input(&key, FormField::Number, "Number", form.number.clone(), cx);
    let title = input(
        &key,
        FormField::Title,
        "Session title",
        form.title.clone(),
        cx,
    )
    .text_type(Type::Heading)
    .focus_selected(title_focus.is_some() && old)
    .focus(title_focus.is_some() && !old);
    let discards = !old && form.changed();
    let cancel = if discards { "Discard draft" } else { "Cancel" };
    let cancel = kit::Button::quiet("session-cancel", cancel)
        .when(old, |button| button.compact())
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_form_cancel()));
    let word = if old {
        "Save session"
    } else {
        "Create session"
    };
    let commit = kit::Button::primary("session-create", word)
        .when(old, |button| button.compact())
        .key_when("Ctrl+S", owns_save)
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.gv_form_create(&root.app.timeline)
        }));
    let reason = ready.as_ref().err().copied();
    let buttons = if old {
        kit::button::inline_form_actions(cancel, commit.blocked(reason)).flex_none()
    } else {
        let no_folder = "Choose a session folder first.".to_owned();
        let place = ready.map_err(str::to_owned);
        let place = place.and_then(|place| place.ok_or(no_folder));
        kit::button::create_actions(cancel, commit, place).flex_none()
    };
    let kept = reason.map(|why| kit::secondary_text(why).pt(theme::XS));
    let error = form.error.clone();
    let error = error.map(|words| {
        div()
            .pt(S)
            .child(kit::Message::new(kit::Tone::Error, words))
    });
    if details {
        let date_only = form.date_only;
        let line = if date_only {
            kit::h_flex()
        } else {
            let title = title.placeholder("Title (optional)");
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("#"))
                .child(div().flex_none().w(L * 4.).child(number))
                .child(div().min_w_0().flex_1().child(title))
        };
        return controls(cx)
            .when(!date_only, |form| form.w(FORM_WIDTH))
            .max_w_full()
            .child(line.child(buttons))
            .children(kept)
            .children(error)
            .into_any_element();
    }
    let date = input(&key, FormField::Date, "Date", form.date.clone(), cx);
    let number = kit::field("Number", None, None, number).w(L * 6.0).pb(S);
    let date = kit::field("Date (YYYY-MM-DD)", None, None, date)
        .w(L * 9.0)
        .pb(S);
    let templates = &sessions.templates;
    let chosen = templates
        .iter()
        .find(|template| template.name == form.template);
    let (preview, fault) = match chosen.map(|template| &template.body) {
        Some(Ok(text)) => (Some(text.preview.clone().into()), None),
        Some(Err(why)) => (None, Some(super::templates::read_fault(why.clone(), cx))),
        None => (None, None),
    };
    let template = (!templates.is_empty()).then(|| {
        let names = templates.iter().map(|t| (t.name.clone(), t.name.clone()));
        let chosen = Some(form.template.clone());
        let choice = kit::Dropdown::keyed("session-template", "Session template", names, chosen)
            .on_select(kit::on_edit(cx, |root, name: &String| {
                root.app.sessions.gv_form_set(FormField::Template, name);
            }));
        kit::field("Template", preview, None, choice).pb(S)
    });
    controls(cx)
        .w(FORM_WIDTH)
        .max_w_full()
        .child(kit::field("Title (optional)", None, None, title).pb(S))
        .child(kit::wrapping_row().gap_x(M).child(number).child(date))
        .children(template)
        .children(fault)
        .child(buttons)
        .children(error)
        .into_any_element()
}

pub(super) fn delete_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let ask = root.app.sessions.deleting.clone()?;
    let files = match ask.files.len() {
        1 => format!("the note of {}", ask.label),
        count => format!("{count} files for {}", ask.label),
    };
    let (words, confirm) = if ask.permanent {
        let words = format!(
            "This disk has no Trash, so this deletes {files} for good. You cannot undo this.{}",
            ask.stays
        );
        (words, "Delete for good")
    } else {
        let words = format!(
            "These files share a session ID. This moves {files} to the Trash. You can undo this.{}",
            ask.stays
        );
        (words, "Delete all files")
    };
    let keep = |root: &mut SplatRoot| root.app.sessions.deleting = None;
    let mut dialog = kit::Dialog::new("delete-session", format!("Delete “{}”?", ask.label))
        .child(kit::body_text(words));
    let session = ask.id;
    let note = root.app.sessions.gv_selected_note();
    let copies = note.map_or(&[][..], |note| &note.also);
    for (at, (path, _)) in ask.files.iter().enumerate() {
        let name = crate::sessions::path_name(path);
        let separate = copies.contains(path).then(|| {
            let path = path.clone();
            let button = kit::Button::quiet(("session-separate-copy", at - 1), "Separate copy")
                .name(format!("Separate copy {name}"))
                .on_click(kit::clicked(cx, move |root| {
                    keep(root);
                    root.app.sessions.separate_copy(session, &path);
                }));
            kit::button::line([button])
        });
        let file = kit::v_flex().pl(S).items_start();
        dialog = dialog.child(file.child(kit::secondary_text(name)).children(separate));
    }
    let delete =
        kit::Button::destructive("delete-session-confirm", confirm)
            .on_click(kit::clicked(cx, move |root| {
                root.app.sessions.delete_session(&root.app.timeline, &ask)
            }));
    let stay = kit::Button::secondary("delete-session-keep", "Keep the session")
        .on_click(kit::clicked(cx, keep));
    let dialog = dialog
        .action(delete)
        .action(stay)
        .on_escape(kit::on_act(cx, keep));
    Some(dialog.present(window, cx))
}
