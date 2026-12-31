//! Make a tracker, or edit one in its house rule note.
use super::{State, name_id, warning};
use crate::design::memo::Revision;
use crate::gui::{SplatRoot, icons, kit, theme::S};
use crate::trackers::form::{AT, BUTTONS, Field, Form, GOAL, MESSAGE, NAME, START};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div};
use uuid::Uuid;

pub(super) const NEW: &str = "tracker-new";

/// A saved tracker, until Lookup reads its note: the control that got the keyboard, and the notes
/// before the read.
pub(super) struct Saved {
    key: String,
    from: ElementId,
    read: Revision,
}

/// The new note can move the menu or make it. It takes the keyboard only from its own Save.
pub(super) fn follow_saved(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    let trackers = &root.app.trackers;
    let read = |saved: &mut Saved| {
        saved.read != trackers.revision() && trackers.rules.def(&saved.key).is_some()
    };
    let Some(saved) = root.pages.trackers.saved.take_if(read) else {
        return;
    };
    let waits = root.pages.trackers.resume.get();
    if waits || kit::focus::own_stop(&saved.from, window, cx).is_focused(window) {
        focus(root, trigger(&saved.key));
    }
}

pub(super) fn focus(root: &SplatRoot, id: ElementId) {
    let state = &root.pages.trackers;
    state.last.replace(Some(id));
    state.resume.set(true);
}

fn opened(root: &mut SplatRoot) {
    root.app.tracker_forms.error = root.app.tracker_comment();
    root.pages.trackers.focus_name = true;
}

/// Open the form with these changes in the panel.
pub(super) fn resume(root: &mut SplatRoot, owner: &str) {
    let forms = &mut root.app.tracker_forms;
    if let Some(at) = forms.drafts.iter().position(|form| form.owner() == owner) {
        forms.resume(at);
        opened(root);
    }
}

pub(super) fn new(cx: &Context<SplatRoot>) -> kit::Button {
    kit::Button::secondary(NEW, "New tracker")
        .icon(icons::ADD)
        .on_click(kit::clicked(cx, |root| {
            root.app.tracker_forms.begin(Form::new());
            opened(root);
        }))
}

pub(super) fn drafts(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    root.app
        .tracker_forms
        .drafts
        .iter()
        .enumerate()
        .filter(|(at, _)| Some(*at) != root.app.tracker_forms.open)
        .map(|(at, form)| {
            let id = name_id(format!("tracker-draft-{}", form.owner()));
            let handle = root.pages.trackers.stop(&id, window, cx);
            let button = kit::Button::quiet(id, format!("Draft · {}", form.title()))
                .focus_handle(&handle)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.tracker_forms.resume(at);
                    opened(root);
                }));
            kit::button::line([button]).into_any_element()
        })
        .collect()
}

pub(super) fn trigger(key: &str) -> ElementId {
    name_id(format!("tracker-more-{key}"))
}

pub(super) fn menu(
    state: &State,
    note: Uuid,
    key: &str,
    name: &str,
    neighbour: Option<&String>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let id = trigger(key);
    let resume = state.resume.get();
    let handle = state.stop(&id, window, cx);
    let back = resume && !state.resume.get();
    let button = kit::IconButton::more(id, name)
        .hint_beside_pane()
        .track(&handle);
    let action = |delete| {
        let next = neighbour.map_or_else(|| NEW.into(), |next| trigger(next));
        let key = key.to_owned();
        kit::clicked(cx, move |root| {
            match root.app.edit_tracker(note, &key, delete) {
                Err(error) => {
                    let acts = &mut root.app.tracker_forms.acts;
                    acts.refuse(error);
                    acts.offer("Open note", move |app| app.lookup.open_id(note));
                }
                Ok(()) if delete => focus(root, next.clone()),
                Ok(()) => opened(root),
            }
        })
    };
    let menu = kit::MenuButton::new(name_id(format!("tracker-menu-{key}")), button)
        .item(kit::MenuItem::new("Edit tracker…").on_click(action(false)))
        .item(
            kit::MenuItem::new("Open note")
                .on_click(kit::clicked(cx, move |root| root.app.lookup.open_id(note))),
        )
        .item(
            kit::MenuItem::new("Delete tracker")
                .removal()
                .on_click(action(true)),
        );
    div()
        .flex_none()
        .child(menu)
        .children(back.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
}

fn close(root: &mut SplatRoot) {
    let forms = &mut root.app.tracker_forms;
    let Some(at) = forms.open else {
        return;
    };
    let form = &forms.drafts[at];
    let draft = name_id(format!("tracker-draft-{}", form.owner()));
    let id = if form.dirty() && root.pages.trackers.last.borrow().as_ref() == Some(&draft) {
        draft
    } else {
        form.original
            .as_ref()
            .map_or_else(|| NEW.into(), |_| trigger(&form.key))
    };
    forms.close(false);
    focus(root, id);
}

fn save(root: &mut SplatRoot) {
    if root.app.tracker_forms.blocked().is_some() {
        return;
    }
    let forms = &root.app.tracker_forms;
    let form = forms.open.map(|at| &forms.drafts[at]);
    let edited = form.filter(|form| form.original.is_some());
    let from = edited.map_or_else(|| NEW.into(), |form| trigger(&form.key));
    let read = root.app.trackers.revision();
    match root.app.save_tracker() {
        Err(error) => {
            root.app.tracker_forms.error = root.app.tracker_comment().or(Some((error, None)))
        }
        Ok(key) => {
            root.pages.trackers.find.clear();
            root.pages.trackers.more_folded = false;
            focus(root, from.clone());
            root.pages.trackers.saved = Some(Saved { key, from, read });
        }
    }
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let focus_name = std::mem::take(&mut root.pages.trackers.focus_name);
    let forms = &root.app.tracker_forms;
    let form = forms.drafts.get(forms.open?)?;
    let field = |field: Field, hint: &'static str| {
        let label = field.1;
        let input = kit::TextField::new(
            name_id(format!("tracker-field-{label}")),
            form.fields.get(field).unwrap_or_default().to_owned(),
        )
        .name(label)
        .placeholder(hint)
        .focus_selected(label == "Name" && focus_name)
        .on_change(kit::on_edit(cx, move |root, text: &str| {
            root.app.tracker_forms.type_in(field, text)
        }))
        .on_enter(kit::on_act(cx, save));
        div()
            .flex_1()
            .min_w_0()
            .child(kit::field(label, None, None, input))
    };
    let title = match form.saved_name() {
        Some(name) => format!("Edit tracker · {name}"),
        None => "New tracker".to_owned(),
    };
    let mut numbers = kit::h_flex().gap(S);
    if form.fields.get(START).is_some() {
        numbers = numbers.child(field(START, "0"));
    }
    let mut dialog = kit::Dialog::new("tracker-form", title)
        .child(kit::h_flex().child(field(NAME, "Suspicion")))
        .child(numbers.child(field(GOAL, "Optional")));
    if form.fields.get(BUTTONS[0].0).is_some() {
        for (label, amount) in BUTTONS {
            dialog = dialog.child(
                kit::h_flex()
                    .gap(S)
                    .child(field(label, "Use the number"))
                    .child(field(amount, "Optional")),
            );
        }
    }
    if form.fields.get(AT).is_some() {
        dialog = dialog.child(
            kit::h_flex()
                .gap(S)
                .child(field(AT, "Optional"))
                .child(field(MESSAGE, "Optional")),
        );
    }
    if [START, BUTTONS[0].0, AT]
        .iter()
        .any(|&f| form.fields.get(f).is_none())
    {
        dialog = dialog.child(kit::help("Edit the other settings in the house rule note."));
    }
    if let Some((message, note)) = &forms.error {
        dialog = dialog.child(warning(message.clone()));
        if let Some(note) = *note {
            let open = kit::Button::primary("tracker-open-note", "Open note").on_click(
                kit::clicked(cx, move |root| {
                    close(root);
                    root.app.lookup.open_id(note);
                }),
            );
            dialog = dialog.action(open);
        }
    }
    dialog = dialog
        .on_escape(kit::on_act(cx, close))
        .on_save(kit::on_act(cx, save))
        .action(kit::Button::quiet("tracker-close", "Close").on_click(kit::clicked(cx, close)))
        .action(
            kit::Button::primary_when(forms.blocked().is_none(), "tracker-save", "Save tracker")
                .blocked(forms.blocked().map(str::to_owned))
                .on_click(kit::clicked(cx, save)),
        );
    if form.dirty() {
        dialog = dialog.action(
            kit::Button::destructive("tracker-discard", "Discard draft").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.tracker_forms.discard();
                    focus(root, NEW.into());
                },
            )),
        );
    }
    Some(dialog.present(window, cx))
}
