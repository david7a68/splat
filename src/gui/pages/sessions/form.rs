//! Create a note or edit its header in place. Enter submits the fields. Escape cancels edits to
//! the open note's header with Undo. A new session or an unavailable note keeps its draft.
use super::templates::current_types;
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::IndexRead;
use crate::sessions::TemplateUse;
use crate::sessions::page::{FormField, FormFocus};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder};
use splat_content_ui::note_template::Date;
use theme::{Density, FORM_WIDTH, L, M, S, Type, XS};

pub(super) fn owns_save(root: &SplatRoot) -> bool {
    root.pages.save.in_form(super::super::save::Single::Session)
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
            input.keys_edit().list_keys(move |event, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let forward = match event.keystroke.key.as_str() {
                    "up" => true,
                    "down" => false,
                    _ => return,
                };
                let _ = step.update(cx, |root, cx| {
                    let app = &mut root.app;
                    app.sessions.gv_step_date(forward, &app.timeline);
                    cx.stop_propagation();
                    cx.notify();
                });
            })
        })
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.sessions.gv_form_set(field, words)
        }))
        .on_enter(kit::on_act(cx, submit))
}

pub(super) fn submit(root: &mut SplatRoot) {
    let app = &mut root.app;
    app.sessions
        .gv_form_create(&app.timeline, current_types(&app.lookup).as_deref());
}

pub(super) fn controls(details: bool, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let context = super::super::save::scope(super::super::save::Single::Session);
    let leave = kit::on_window_act(cx, |root: &mut SplatRoot, window, cx| {
        let sessions = &mut root.app.sessions;
        if sessions.gv_templates_shown() {
            sessions.new_template = None;
        } else if sessions.gv_editing_details() {
            sessions.gv_form_cancel();
        } else {
            sessions.leave_form();
            root.back_from_form(window, cx);
        }
        cx.notify();
    });
    // The form of the details stands beside the plan of its session.
    match details {
        true => kit::pane_step::form(context, leave),
        false => kit::pane_step::page_form(context, leave),
    }
}

pub(super) fn fields(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let owns_save = owns_save(root);
    let index = current_types(&root.app.lookup);
    let sessions = &mut root.app.sessions;
    let wanted = sessions.focus_form.take();
    let ready = sessions.form_ready(index.as_deref());
    let Some(form) = &sessions.form else {
        return div().into_any_element();
    };
    let old = form.editing.is_some();
    // Typing replaces the old title, but never words that the DM typed.
    let whole = wanted == Some(FormFocus::Title) && old && !form.changed();
    let goes_on = matches!(wanted, Some(FormFocus::Title | FormFocus::TitleEnd)) && !whole;
    let owner = form.owner();
    let key = owner.map_or_else(|| "new".to_owned(), |id| id.to_string());
    let number = input(&key, FormField::Number, "Number", form.number.clone(), cx);
    let words = form.title.clone();
    let title = input(&key, FormField::Title, "Session title", words, cx)
        .text_type(Type::Heading)
        .focus_selected(whole)
        .focus(goes_on);
    let date = input(&key, FormField::Date, "Date", form.date.clone(), cx)
        .placeholder("3 January")
        .focus_selected(wanted == Some(FormFocus::Date));
    let discards = !old && form.changed();
    let cancel = if discards { "Discard" } else { "Cancel" };
    let cancel = kit::Button::quiet("session-cancel", cancel)
        .when(old, |button| button.compact())
        .on_click(cx.listener(move |root, _, window, cx| {
            root.app.sessions.gv_form_cancel();
            // The result of a discard, with its Undo, is on this page.
            if !discards {
                root.back_from_form(window, cx);
            }
            cx.notify();
        }));
    let word = if old {
        "Save session"
    } else {
        "Create session"
    };
    let commit = kit::Button::primary("session-create", word)
        .when(old, |button| button.compact())
        .key_when("Ctrl+S", owns_save)
        .on_click(kit::clicked(cx, submit));
    let reason = ready.as_ref().err().copied();
    let chosen = if old {
        None
    } else {
        sessions.listed_template(&form.template)
    };
    let buttons = if old {
        kit::button::inline_form_actions(cancel, commit.blocked(reason)).flex_none()
    } else {
        let no_folder = "Choose a session folder first.".to_owned();
        let place = ready.map_err(|why| sessions.folder_refusal().unwrap_or(why).to_owned());
        let place = place.and_then(|place| place.ok_or(no_folder));
        let retry = matches!(root.app.lookup.index_read(), IndexRead::Failed(_))
            && chosen.is_some_and(|t| t.purpose(index.as_deref()) == TemplateUse::NeedsTypes);
        let retry = retry.then(|| {
            kit::Button::quiet("session-retry-types", "Try again")
                .on_click(kit::clicked(cx, |root| root.app.lookup.read_again()))
        });
        kit::button::create_or(cancel, commit, place, retry).flex_none()
    };
    let error = form.error.clone();
    let error = error.map(|words| {
        div()
            .pt(S)
            .child(kit::Message::new(kit::Tone::Error, words))
    });
    if old {
        let title = title.placeholder("Title (optional)");
        let fields = kit::h_flex()
            .flex_1()
            .min_w(L * 18.)
            .min_h(Density::Scan.control())
            .gap(S)
            .child(kit::secondary_text("#"))
            .child(div().flex_none().w(L * 4.).child(number))
            .child(div().min_w_0().flex_1().child(title))
            .child(div().flex_none().w(L * 7.).child(date));
        let line = kit::wrapping_row().gap_x(S).gap_y(XS);
        return controls(true, cx)
            .w(FORM_WIDTH + L * 8.)
            .max_w_full()
            .child(line.child(fields).child(buttons))
            .children(error)
            .into_any_element();
    }
    let number = kit::field("Number", None, None, number).w(L * 6.0).pb(S);
    // The line under the date always has words, so nothing moves while the DM types.
    let day = sessions.form_day(form, &root.app.timeline).map(Date::words);
    let day = day.unwrap_or_else(|| "3 January or 2027-01-03".to_owned());
    let date = kit::field("Date", Some(day.into()), None, date)
        .w(L * 12.0)
        .pb(S);
    let templates = sessions.templates();
    let (preview, fault) = match chosen.map(|template| &template.body) {
        Some(Ok(text)) => (Some(text.preview.clone().into()), None),
        Some(Err(why)) => (None, Some(super::templates::read_fault(why.clone(), cx))),
        None => (
            None,
            sessions
                .template_error()
                .map(|why| super::templates::read_fault(why.to_owned(), cx)),
        ),
    };
    let template = (!templates.is_empty()).then(|| {
        let offered = templates.iter().filter(|template| {
            let kept = [&*form.template, form.opened_template()].contains(&&*template.name);
            kept || template.purpose(index.as_deref()).for_session().is_ok()
        });
        let names = offered.map(|t| (t.name.clone(), t.name.clone()));
        let chosen = Some(form.template.clone());
        let choice = kit::Dropdown::keyed("session-template", "Session template", names, chosen)
            .on_select(kit::on_edit(cx, |root, name: &String| {
                root.app.sessions.gv_form_set(FormField::Template, name);
            }));
        kit::field("Template", preview, None, choice).pb(S)
    });
    controls(false, cx)
        .w(FORM_WIDTH)
        .max_w_full()
        .child(kit::field("Title (optional)", None, None, title).pb(S))
        .child(
            kit::wrapping_row()
                .items_start()
                .gap_x(M)
                .child(number)
                .child(date),
        )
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
    let (act, end, confirm) = match ask.permanent {
        true => (
            "This disk has no Trash, so this deletes",
            "for good. You cannot undo this.",
            "Delete for good",
        ),
        false => (
            "These files share a session ID. This moves",
            "to the Trash. You can undo this.",
            "Delete all files",
        ),
    };
    let words = format!("{act} {files} {end}{}", ask.stays);
    let keep = |root: &mut SplatRoot| root.app.sessions.deleting = None;
    let mut dialog = kit::Dialog::new("delete-session", format!("Delete “{}”?", ask.label))
        .child(kit::body_text(words));
    for (path, _) in &ask.files {
        let name = root.app.sessions.relative_file(path);
        dialog = dialog.child(kit::secondary_text(name).pl(S));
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
